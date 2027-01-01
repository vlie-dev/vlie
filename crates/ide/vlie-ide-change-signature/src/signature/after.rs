// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The code as the change leaves it: the bodies that the new types reach,
//! inferred with them, and the calls that would mean another method.

use std::sync::Arc;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database as _;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::FileId;
use vlie_hir_queries::{DefKind, ExprId, FunctionLoc, InferenceResult};
use vlie_inference_bodies::{
    BodyWithChanges, ChangedCall, ChangedMethod, ChangedSignatures, NewOverload,
};
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_type_model::{Nullability, Type, TypeKind};

use super::clash::{ParamSource, ResolvedReturn, ResolvedSignature};
use super::compared::first_difference;
use super::family::FamilyMember;
use super::names::place;
use super::options::AccessModifier;
use crate::navigation::file_bodies;
use crate::refactor::change_signature::Refusal;
use crate::references::{aliased_references, find_references};

type Bodies<'db> = FxHashMap<FunctionLoc<'db>, BodyWithChanges<'db>>;

/// The bodies that read a changed type, inferred with the new signature.
#[derive(Clone, Default)]
pub(super) struct After<'db> {
    changes: Arc<ChangedSignatures<'db>>,
    /// The bodies that read a changed type and those of the classes that they
    /// declare, in source order.
    reached: Arc<[(SourceFile, FunctionLoc<'db>)]>,
    /// Each of `reached`, and each body around it, with the new types.
    bodies: Arc<Bodies<'db>>,
}

impl std::fmt::Debug for After<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("After")
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

/// The type a parameter has inside its method.
pub(super) fn inside<'db>(db: &'db dyn Db, element: Type<'db>, vararg: bool) -> Type<'db> {
    if vararg {
        Type::new(db, TypeKind::Array(element), Nullability::NotNull)
    } else {
        element
    }
}

impl<'db> After<'db> {
    /// The code that `sig` leaves of the methods of `family`.
    pub(super) fn of(
        db: &'db VlieDatabase,
        family: &[FamilyMember<'db>],
        sig: &ResolvedSignature<'db>,
    ) -> Self {
        let mut changes = ChangedSignatures::default();
        for entry in family {
            let body = changed_method(db, entry, sig, |_, ty, vararg| inside(db, ty, vararg));
            if let Some(func) = vlie_inference_bodies::member_function(db, entry.view, entry.member)
            {
                changes.bodies.insert(func.declared(db), body);
            }
            if sig.keep_delegating_overload {
                continue;
            }
            changes.followed.insert(entry.member);
            let last = sig.old_param_count.saturating_sub(1);
            let mut method = changed_method(db, entry, sig, |old, ty, vararg| {
                // A call gives a variable-arity parameter that isn't last yet
                // one argument, an element or the array that it had.
                let array = inside(db, ty, vararg);
                let was = sig.old_param_types.get(old).copied().flatten();
                if vararg && old != last && was.is_none_or(|was| !is_array(db, was)) {
                    ty
                } else {
                    array
                }
            });
            method.variadic = sig
                .params
                .iter()
                .find(|param| matches!(param.source, ParamSource::Existing(old) if old == last))
                .map(|param| param.is_vararg);
            changes.methods.insert(entry.member, method);
        }
        let adds_overload = sig.name_changed || sig.param_types_changed || sig.call_args_changed;
        if adds_overload {
            changes.overloads = new_overloads(db, family, sig);
        }
        let changes = Arc::new(changes);
        let reached = reached_bodies(db, family, &changes);
        let mut bodies = Bodies::default();
        for &(_, func) in &reached {
            vlie_inference_bodies::inference_with_changes(db, func, &changes, &mut bodies);
        }
        Self {
            changes,
            reached: reached.into(),
            bodies: Arc::new(bodies),
        }
    }

    /// The type of the smallest expression around `range` after the change,
    /// for a Kotlin constant the one that its place gives it.
    pub(super) fn type_at(
        &self,
        db: &'db dyn Db,
        file: SourceFile,
        range: TextRange,
    ) -> Option<Type<'db>> {
        crate::expression_types::smallest_expression(db, file, range, |func, expr| {
            let result = match self.bodies.get(&func) {
                Some(body) => Arc::clone(&body.result),
                None => vlie_inference_bodies::inference(db, func),
            };
            let given = result.contextual_integer_type(expr);
            given.or_else(|| result.expr_types.get(expr))
        })
        .filter(|ty| !ty.has_error(db))
    }

    /// Checks that each call of another method still means that method: the
    /// changed one neither takes it, nor makes it ambiguous, nor hides the
    /// method that it means (JLS 15.12, and Kotlin's overload resolution).
    ///
    /// # Errors
    /// Returns [`Refusal::OtherOverload`] for a call that doesn't.
    pub(super) fn check_other_calls(
        &self,
        db: &'db dyn Db,
        family: &[FamilyMember<'db>],
        sig: &ResolvedSignature<'db>,
    ) -> Result<(), Refusal> {
        let Some(overload) = self.changes.overloads.first() else {
            return Ok(());
        };
        let unchanged = Arc::default();
        let mut old_bodies = Bodies::default();
        let mut bodies = Bodies::clone(&self.bodies);
        for file in files_of_calls(db, family, sig, overload) {
            for func in file_bodies(db, file) {
                db.unwind_if_revision_cancelled();
                let uses = self.uses(db, file, func, overload, sig.shape_changed);
                if uses.is_empty() {
                    continue;
                }
                let Some(body) = vlie_inference_bodies::inference_with_changes(
                    db,
                    func,
                    &self.changes,
                    &mut bodies,
                ) else {
                    continue;
                };
                // A changed parameter list can take a call, or leave it
                // ambiguous, where the body is inferred with it.
                let keeps = |usage: &Use<'db>| {
                    target(&body.result, usage.expr)
                        .is_some_and(|now| self.is_other(now) == usage.of_other)
                };
                // A reference to one of several methods tells the choice of
                // the method around it less (JLS 15.12.2.2).
                let moves_other = uses.iter().any(|usage| usage.is_reference)
                    && vlie_inference_bodies::inference_with_changes(
                        db,
                        func,
                        &unchanged,
                        &mut old_bodies,
                    )
                    .is_some_and(|old| first_difference(db, file, func, &old, &body).is_some());
                if !body.lost.is_empty() || !uses.iter().all(keeps) || moves_other {
                    return Err(Refusal::OtherOverload(sig.new_name.clone()));
                }
            }
        }
        Ok(())
    }

    /// The uses in the body of `func` that the new overload can compete for:
    /// the calls and method references by its name, by one that an import
    /// gives, or of a constructor of its class, that mean a method the change
    /// doesn't rewrite, and the references to a method that it renames, unless
    /// the change `refuses_references` to that one.
    fn uses(
        &self,
        db: &'db dyn Db,
        file: SourceFile,
        func: FunctionLoc<'db>,
        overload: &NewOverload<'db>,
        refuses_references: bool,
    ) -> Vec<Use<'db>> {
        use vlie_hir_queries::Expr;
        let imports = vlie_name_resolution::file_import_map(db, file);
        let named = |receiver: &Option<ExprId<'db>>, written: &SmolStr| {
            overload.name.as_ref().is_none_or(|name| {
                name == written || receiver.is_none() && imports.explicit.contains_key(written)
            })
        };
        let body = vlie_hir_queries::function_body(db, func);
        let candidates: Vec<(ExprId<'db>, bool)> = body
            .body
            .exprs
            .iter()
            .filter_map(|(id, expr)| match expr {
                Expr::Call {
                    receiver,
                    method_name,
                    ..
                } => named(receiver, method_name).then_some((id, false)),
                Expr::MethodRef {
                    receiver,
                    method_name,
                    ..
                } => (named(receiver, method_name)
                    || overload.renamed_from.as_ref() == Some(method_name))
                .then_some((id, true)),
                Expr::New { .. } | Expr::NewAnonymous { .. } => {
                    overload.name.is_none().then_some((id, false))
                }
                _ => None,
            })
            .collect();
        if candidates.is_empty() {
            return Vec::new();
        }
        let result = vlie_inference_bodies::inference(db, func);
        candidates
            .into_iter()
            .filter_map(|(expr, is_reference)| {
                let def = target(&result, expr)?;
                let of_other = self.is_other(def);
                let competes = if of_other {
                    overload.name.is_some()
                        || matches!(def, DefKind::Constructor(member)
                            if member.owner == overload.member.owner)
                } else {
                    is_reference && overload.renamed_from.is_some() && !refuses_references
                };
                competes.then_some(Use {
                    expr,
                    is_reference,
                    of_other,
                })
            })
            .collect()
    }

    /// Whether each of `calls` in the body of `func`, which the change
    /// rewrites, still means the changed method.
    pub(super) fn keeps_calls(
        &self,
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        calls: &[ChangedCall<'db>],
    ) -> bool {
        let mut bodies = Bodies::clone(&self.bodies);
        vlie_inference_bodies::moved_calls(db, func, &self.changes, calls, &mut bodies)
            .is_some_and(|moved| moved.is_empty())
    }

    /// Whether `def` isn't a method that the change rewrites.
    fn is_other(&self, def: DefKind<'db>) -> bool {
        match def {
            DefKind::Function(member) | DefKind::Constructor(member) => {
                !self.changes.followed.contains(&member)
            }
            _ => true,
        }
    }

    /// Checks that the bodies which the new types reach still compile and
    /// call what they called.
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] naming the place that doesn't.
    pub(super) fn check_bodies(&self, db: &'db dyn Db) -> Result<(), Refusal> {
        let unchanged = Arc::default();
        let mut bodies = Bodies::default();
        for &(file, func) in &*self.reached {
            db.unwind_if_revision_cancelled();
            let before =
                vlie_inference_bodies::inference_with_changes(db, func, &unchanged, &mut bodies);
            let (Some(before), Some(after)) = (before, self.bodies.get(&func)) else {
                continue;
            };
            if let Some((range, what)) = first_difference(db, file, func, &before, after) {
                return Err(Refusal::InvalidOption(format_smolstr!(
                    "{what} at {} with the new type; change that code first",
                    place(db, file, range.start())
                )));
            }
        }
        Ok(())
    }
}

/// A call or method reference that a new overload can compete for.
struct Use<'db> {
    expr: ExprId<'db>,
    is_reference: bool,
    /// Whether it means a method that the change doesn't rewrite.
    of_other: bool,
}

/// The files that can hold a use which `overload`, that of `sig`, competes
/// for: those of `family`, and those that spell its name, the one that it had
/// or, for a constructor, a name that Kotlin code gives its class.
fn files_of_calls<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
    overload: &NewOverload<'db>,
) -> Vec<SourceFile> {
    let mut names: Vec<SmolStr> = match &overload.name {
        Some(name) => vec![name.clone()],
        None => crate::references::constructed_names(db, sig.primary_owner),
    };
    names.extend(overload.renamed_from.clone());
    let own: FxHashSet<FileId> = family.iter().map(|entry| entry.file.file_id(db)).collect();
    let workspace = db.workspace().map(|workspace| workspace.files(db));
    let others = workspace
        .into_iter()
        .flat_map(|files| files.iter().copied());
    let mut seen = FxHashSet::default();
    own.iter()
        .copied()
        .chain(others)
        .filter(|&file| seen.insert(file))
        .filter_map(|id| Some((id, db.lookup_file(id)?)))
        .filter(|&(id, file)| own.contains(&id) || crate::may_spell(db, file, &names))
        .map(|(_, file)| file)
        .collect()
}

/// The bodies that read a type which `changes` gives, and those of the classes
/// that they declare.
fn reached_bodies<'db>(
    db: &'db VlieDatabase,
    family: &[FamilyMember<'db>],
    changes: &ChangedSignatures<'db>,
) -> Vec<(SourceFile, FunctionLoc<'db>)> {
    let changed = |method: &ChangedMethod<'db>| {
        method.result.is_some() || method.parameters.iter().any(Option::is_some)
    };
    let mut files: Vec<SourceFile> = Vec::new();
    let mut readers = FxHashSet::default();
    let mut add = |file: SourceFile, func: FunctionLoc<'db>| {
        readers.insert(func);
        if !files.contains(&file) {
            files.push(file);
        }
    };
    for entry in family {
        if let Some(func) = vlie_inference_bodies::member_function(db, entry.view, entry.member)
            && changes.bodies.get(&func.declared(db)).is_some_and(changed)
        {
            add(entry.file, func);
        }
        if !changes.methods.get(&entry.member).is_some_and(changed) {
            continue;
        }
        let spelled = find_references(db, &entry.symbol, false)
            .into_iter()
            .map(|reference| (reference.file, reference.range));
        for (file, range) in spelled.chain(aliased_references(db, &entry.symbol)) {
            let Some(file) = db.lookup_file(file) else {
                continue;
            };
            let root = vlie_parse_queries::queries::full_cst(db, file).cst();
            let element = root.covering_element(range);
            let Some(node) = element.as_node().cloned().or_else(|| element.parent()) else {
                continue;
            };
            for func in crate::cursor_scope::bodies_around(db, file, &node) {
                add(file, func);
            }
        }
    }
    let mut found = Vec::new();
    for file in files {
        db.unwind_if_revision_cancelled();
        found.extend(file_bodies(db, file).into_iter().filter_map(|func| {
            std::iter::successors(Some(func), |&inner| {
                inner.inner_class(db).map(|_| inner.parent(db))
            })
            .any(|around| readers.contains(&around))
            .then_some((file, func))
        }));
    }
    found
}

/// What the call or method reference `call` means.
fn target<'db>(result: &InferenceResult<'db>, call: ExprId<'db>) -> Option<DefKind<'db>> {
    result
        .constructor_resolution(call)
        .or_else(|| result.delegated_constructor(call))
        .or_else(|| result.method_ref_resolution(call))
        .or_else(|| result.call_resolutions.get(call))
        .map(|def| def.kind)
}

fn is_array<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    matches!(ty.kind(db), TypeKind::Array(_))
}

/// The types `sig` gives the declaration of `entry`, a parameter's at its old
/// position as `given` makes it from that position, the type and whether it is
/// of variable arity.
fn changed_method<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    given: impl Fn(usize, Type<'db>, bool) -> Type<'db>,
) -> ChangedMethod<'db> {
    let mut parameters = vec![None; sig.old_param_count];
    for param in &sig.params {
        if let ParamSource::Existing(old) = param.source
            && (param.type_changed || param.vararg_changed)
        {
            parameters[old] = sig
                .element_type(param)
                .and_then(|ty| sig.adapt(db, entry, ty))
                .map(|ty| given(old, ty, param.is_vararg));
        }
    }
    ChangedMethod {
        parameters,
        variadic: None,
        result: sig.return_type.as_ref().and_then(|result| match result {
            ResolvedReturn::Void => Some(Type::new_unit(db)),
            ResolvedReturn::Type(ty) => sig.adapt(db, entry, *ty),
        }),
    }
}

/// The overloads that the change adds, one for each declaration that no other
/// of the family is above.
fn new_overloads<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Vec<NewOverload<'db>> {
    family
        .iter()
        .filter(|entry| entry.is_root || entry.is_constructor)
        .map(|entry| NewOverload {
            member: entry.member,
            name: (!entry.is_constructor).then(|| sig.new_name.clone()),
            renamed_from: (sig.name_changed && !sig.keep_delegating_overload)
                .then(|| sig.old_name.clone()),
            parameters: sig
                .params
                .iter()
                .map(|param| {
                    sig.element_type(param)
                        .and_then(|ty| sig.adapt(db, entry, ty))
                        .map_or_else(|| Type::new_error(db), |ty| inside(db, ty, param.is_vararg))
                })
                .collect(),
            variadic: sig.params.last().is_some_and(|param| param.is_vararg),
            inherited: sig.access.unwrap_or(sig.old_access) != AccessModifier::Private,
            access_changes: sig.access.is_some(),
        })
        .collect()
}
