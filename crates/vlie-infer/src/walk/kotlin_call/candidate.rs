// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One declaration of a Kotlin overload set as a call sees it: whether it
//! takes the arguments, and whether it is as specific as another one.

use vlie_def::{KotlinValueParam, Modifiers};
use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;
use crate::walk::candidate::{Candidate, OwnTypeParams};
use crate::walk::solve::{self, Problem};

use super::ConvertedParameters;
use super::mapping::{CandidateMapping, effective_kotlin_parameters, map_candidate_arguments};

/// The declaration and its call-site view in a Kotlin overload set. The
/// signature retains the chosen result's implicit-return dependency and the
/// type parameters needed for the eventual inference problem.
pub(in crate::walk) struct KotlinCandidate<'db> {
    pub(super) signature: Candidate<'db>,
    pub(super) dispatch_receiver: Option<Type<'db>>,
    pub(super) extension_receiver: Option<Type<'db>>,
    pub(super) extension_receiver_has_error: bool,
    pub(super) context_parameters: Vec<Type<'db>>,
    modifiers: Modifiers,
    pub(super) parameters: Option<Vec<KotlinValueParam>>,
    pub(super) vararg_index: Option<usize>,
    pub(super) mapping: CandidateMapping,
    pub(super) effective_params: Option<Vec<Type<'db>>>,
    pub(super) converted_params: Option<ConvertedParameters<'db>>,
    pub(super) adapted_callable_refs: bool,
    pub(super) violates_declared_bound: bool,
    pub(super) nullable_extension_receiver_mismatch: bool,
}

impl<'db> KotlinCandidate<'db> {
    /// Build the mapped call-site view of a declaration and its pending atoms.
    pub(super) fn new(
        ctx: &InferenceContext<'db>,
        mut signature: Candidate<'db>,
        call: Option<ExprId<'db>>,
        args: &[ExprId<'db>],
        arity: usize,
        witnesses: &[Type<'db>],
    ) -> Self {
        let (parameters, vararg_is_element) = effective_kotlin_parameters(ctx, &signature.name)
            .map_or((None, false), |(params, is_elem)| (Some(params), is_elem));
        let (dispatch_receiver, context_parameters, modifiers) =
            declaration_metadata(ctx, &signature.name);
        let extension_receiver = extension_receiver(ctx, call, &signature).map(|receiver| {
            if let Some(own) = &signature.type_params
                && !witnesses.is_empty()
                && own.names.len() == witnesses.len()
            {
                let witnesses = call.map_or_else(
                    || witnesses.to_vec(),
                    |call| {
                        crate::walk::overload::kotlin_witness_substitution(
                            ctx, call, own, witnesses,
                        )
                    },
                );
                crate::walk::call::substitute_type_params(ctx, own.owner, receiver, &witnesses)
            } else {
                receiver
            }
        });
        let extension_receiver_has_error =
            extension_receiver.is_some_and(|ty| ty.has_error(ctx.db));
        let extension_receiver = extension_receiver.map(|ty| {
            if ty.has_error(ctx.db) {
                crate::walk::extension::receiver_class(ctx, &signature.name).unwrap_or(ty)
            } else {
                ty
            }
        });
        if let (Some(call), Some(actual), Some(formal), Some(own)) = (
            call,
            signature.called_on,
            extension_receiver,
            &signature.type_params,
        ) && formal.mentions_type_param_of(ctx.db, own.owner)
        {
            signature.called_on = Some(crate::walk::call::capture_extension_receiver(
                ctx, call, formal, actual,
            ));
        }
        let vararg_index = parameters
            .as_ref()
            .and_then(|p| p.iter().position(|p| p.is_vararg))
            .or_else(|| {
                signature
                    .varargs
                    .then(|| signature.params.len().checked_sub(1))
                    .flatten()
            });
        let (mapping, effective_params) = map_candidate_arguments(
            ctx,
            &mut signature,
            parameters.as_deref(),
            vararg_is_element,
            call,
            args,
            arity,
        );
        Self {
            signature,
            dispatch_receiver,
            extension_receiver,
            extension_receiver_has_error,
            context_parameters,
            modifiers,
            parameters,
            vararg_index,
            mapping,
            effective_params,
            converted_params: None,
            adapted_callable_refs: false,
            violates_declared_bound: false,
            nullable_extension_receiver_mismatch: false,
        }
    }

    pub(super) fn rank(&self) -> (bool, usize, bool, bool) {
        self.signature.kotlin_mapping.as_ref().map_or_else(
            || {
                (
                    self.vararg_index.is_some(),
                    0,
                    self.signature.type_params.is_some(),
                    self.modifiers.contains(Modifiers::EXPECT),
                )
            },
            |mapping| {
                (
                    mapping.varargs,
                    mapping.omitted_defaults,
                    self.signature.type_params.is_some(),
                    self.modifiers.contains(Modifiers::EXPECT),
                )
            },
        )
    }

    pub(super) fn uses_sam_conversion(&self) -> bool {
        self.converted_params
            .as_ref()
            .is_some_and(|params| params.sam)
    }

    /// K2's `shouldHaveLowPriorityDueToSAM` rule: Kotlin declarations
    /// requiring a Java SAM conversion have lower priority. Java declarations
    /// and actual Java overrides compete normally.
    pub(super) fn has_low_priority_sam_conversion(&self, ctx: &InferenceContext<'db>) -> bool {
        if !self
            .converted_params
            .as_ref()
            .is_some_and(|params| params.java_sam)
        {
            return false;
        }
        let Some((owner, _)) = crate::walk::call::called_member(ctx, &self.signature.name) else {
            return true;
        };
        if crate::walk::call::owner_is_java(ctx, owner) {
            return false;
        }
        self.dispatch_receiver.is_none()
            || self.extension_receiver.is_some()
            || self.signature.method_name == vlie_def::CONSTRUCTOR_NAME
            || !super::overrides_java_method(ctx, owner, &self.signature.name)
    }

    fn specificity_params(&self, compare_converted: bool) -> Option<&[Type<'db>]> {
        if compare_converted && let Some(converted) = &self.converted_params {
            return Some(&converted.types);
        }
        self.effective_params.as_deref()
    }

    /// Compare the effective signature and bounds after renaming one declaration's
    /// own type parameters. In particular, two independently owned `T : Comparable<T>`
    /// parameters are equivalent even though solving across their recursive bounds
    /// would try to relate distinct rigid variables.
    pub(super) fn equivalent_generic_parameters(
        &self,
        ctx: &InferenceContext<'db>,
        other: &Self,
        params: &[Type<'db>],
        other_params: &[Type<'db>],
    ) -> bool {
        let (Some(a), Some(b)) = (&self.signature.type_params, &other.signature.type_params) else {
            return false;
        };
        if a.names.len() != b.names.len() || a.bounds.len() != b.bounds.len() {
            return false;
        }
        equivalent_generic_signatures(
            ctx.db,
            &GenericSignature {
                owner: a.owner,
                bounds: &a.bounds,
                receiver: self.extension_receiver,
                params,
            },
            &GenericSignature {
                owner: b.owner,
                bounds: &b.bounds,
                receiver: other.extension_receiver,
                params: other_params,
            },
            a.names.len(),
        )
    }

    pub(super) fn at_least_as_specific(
        &self,
        ctx: &InferenceContext<'db>,
        other: &Self,
        compare_converted: bool,
    ) -> bool {
        let db = ctx.db;
        let mut rigid =
            rustc_hash::FxHashSet::clone(crate::walk::resolve::rigid_type_param_owners(ctx));
        if let Some(own) = &self.signature.type_params {
            rigid.insert(own.owner);
        }
        let mut checker = SubtypeChecker::with_rigid(db, ctx.view, rigid).with_flexible_platform();
        let (Some(a), Some(b)) = (
            self.specificity_params(compare_converted),
            other.specificity_params(compare_converted),
        ) else {
            return false;
        };
        if a.len() != b.len() {
            return false;
        }
        let equivalent_generics = self.equivalent_generic_parameters(ctx, other, a, b);
        if let (Some(recv_a), Some(recv_b)) = (self.dispatch_receiver, other.dispatch_receiver)
            && (self.effective_params == other.effective_params || equivalent_generics)
            && !checker.is_subtype(recv_a, recv_b)
        {
            return false;
        }
        if equivalent_generics {
            return true;
        }
        let receiver = match (self.extension_receiver, other.extension_receiver) {
            (Some(a), Some(b)) => Some((a, b)),
            (None, Some(_)) => return false,
            _ => None,
        };
        signature_types_at_least_as_specific(
            ctx,
            &mut checker,
            other.signature.type_params.as_ref(),
            receiver
                .into_iter()
                .chain(a.iter().copied().zip(b.iter().copied())),
        )
    }
}

/// The JVM specificity comparator treats a flexible primitive wrapper as
/// less specific than a rigid non-null primitive before comparing by subtyping.
/// For example, Java's `Integer` reads as `Int!`, which is less specific than
/// `Int` even though flexible platform subtyping relates both directions.
fn platform_primitive_is_less_specific<'db>(
    db: &'db dyn vlie_salsa::Db,
    specific: Type<'db>,
    general: Type<'db>,
) -> bool {
    if general.nullability(db) != Nullability::NotNull
        || crate::kotlin_view::primitive_of(db, general).is_none()
    {
        return false;
    }
    specific.nullability(db) == Nullability::Unknown && super::number_or_box(db, specific).is_some()
}

/// Compare Kotlin signature types, including declared extension receivers,
/// with the second declaration's own variables open for specificity solving.
pub(in crate::walk) fn signature_types_at_least_as_specific<'db>(
    ctx: &InferenceContext<'db>,
    checker: &mut SubtypeChecker<'db>,
    other: Option<&OwnTypeParams<'db>>,
    pairs: impl IntoIterator<Item = (Type<'db>, Type<'db>)>,
) -> bool {
    let db = ctx.db;
    let mut open = Vec::new();
    for (a, b) in pairs {
        if ctx.view.target_platform(db).uses_jvm() && platform_primitive_is_less_specific(db, a, b)
        {
            return false;
        }
        if other.is_some_and(|own| b.mentions_type_param_of(db, own.owner)) {
            open.push((b, a));
        } else if !checker.is_subtype(a, b) && !crate::kotlin_view::is_preferred_number(db, a, b) {
            return false;
        }
    }
    match other {
        Some(own) if !open.is_empty() => {
            !solve::solve_as_subtyping(
                ctx,
                &Problem {
                    call: None,
                    owner: own.owner,
                    declared_bounds: own.bounds.clone(),
                    pairs: open,
                    return_target: None,
                    recorded: Vec::new(),
                    exact: Vec::new(),
                    mode: crate::infer::CompletionMode::Kotlin(
                        crate::infer::KotlinCompletionMode::Full,
                    ),
                    exceptions: Default::default(),
                },
            )
            .inconsistent
        }
        _ => true,
    }
}

/// The extension receiver of a call or a callable reference.
/// Local and captured functions supply their receiver through their type.
pub(in crate::walk) fn extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    call: Option<ExprId<'db>>,
    signature: &Candidate<'db>,
) -> Option<Type<'db>> {
    let ty = if matches!(
        signature.name,
        ResolvedName::Local(_) | ResolvedName::Captured { .. }
    ) && let Some(InferTy::Resolved(ty)) = match call {
        Some(call) => crate::walk::call::value_callee_type(ctx, call, &signature.name),
        None => crate::walk::call::declared_value_callee_type(ctx, &signature.name),
    } && let TypeKind::Function { receiver, .. } = ty.kind(ctx.db)
    {
        (*receiver)?
    } else {
        signature.extended?
    };
    Some(crate::context::canonicalize_type_in_view(
        ctx.db, ctx.view, ty,
    ))
}

/// The dispatch receiver, context parameters and modifiers of a declaration.
fn declaration_metadata<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> (Option<Type<'db>>, Vec<Type<'db>>, Modifiers) {
    let (owner, member_index) = match *name {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (Some(owner), Some(member_index)),
        _ => (None, None),
    };
    let local = owner
        .zip(member_index)
        .filter(|(owner, _)| vlie_hir::is_local_or_anonymous(ctx.db, *owner))
        .and_then(|(owner, index)| vlie_hir::local_or_anon_member_method(ctx.db, owner, index));
    let source = crate::walk::extension::source_function(ctx, name)
        .or_else(|| local.as_ref().map(|function| (ctx.file, function)));
    let modifiers = if let Some((_, function)) = source {
        function.modifiers
    } else {
        owner
            .zip(member_index)
            .and_then(|(owner, index)| ctx.type_decl(owner).member(ctx.db, index))
            .map(|member| member.modifiers)
            .unwrap_or_default()
    };
    let dispatch_receiver = owner
        .filter(|&owner| {
            !ctx.type_decl(owner).is_kotlin_file_facade(ctx.db)
                && !modifiers.contains(Modifiers::STATIC)
        })
        .map(|owner| {
            crate::supertypes::erased_class_type(ctx.db, ctx.view, owner, Nullability::NotNull)
        });
    let context_parameters = if let Some((file, function)) = source {
        if function.context_params.is_empty() {
            Vec::new()
        } else {
            let imports = (file != ctx.file)
                .then(|| ctx.db.lookup_file(file))
                .flatten()
                .map(|file| vlie_resolve::file_import_map(ctx.db, file));
            let fim = imports.as_deref().unwrap_or(ctx.fim());
            function
                .context_params
                .iter()
                .map(|param| crate::context::resolve_type_ref_impl(ctx.db, fim, &param.type_ref))
                .collect()
        }
    } else if let Some((owner, index)) = owner.zip(member_index) {
        ctx.type_decl(owner)
            .kotlin_context_parameter_types(index)
            .iter()
            .map(|param| {
                crate::context::resolve_classfile_type_ref(
                    ctx.db,
                    ctx.view,
                    param,
                    &[],
                    owner,
                    None,
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    (dispatch_receiver, context_parameters, modifiers)
}

struct GenericSignature<'a, 'db> {
    owner: vlie_salsa::TypeId<'db>,
    bounds: &'a [Vec<Type<'db>>],
    receiver: Option<Type<'db>>,
    params: &'a [Type<'db>],
}

fn equivalent_generic_signatures<'db>(
    db: &'db dyn vlie_salsa::Db,
    left: &GenericSignature<'_, 'db>,
    right: &GenericSignature<'_, 'db>,
    count: usize,
) -> bool {
    let rename = |ty| {
        crate::context::rename_owner_type_params(
            db,
            right.owner,
            left.owner,
            count,
            ty,
            Some(Type::new_error(db)),
        )
    };
    let equal = |a: &[Type<'db>], b: &[Type<'db>]| {
        a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| a == rename(b))
    };
    equal(left.params, right.params)
        && left.receiver == right.receiver.map(rename)
        && left
            .bounds
            .iter()
            .zip(right.bounds)
            .all(|(a, b)| equal(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::TypeArg;

    #[test]
    fn equivalent_generic_signatures_matches_platform_recursive_bounds() {
        let tdb = TestDb::default();
        let db = tdb.db();
        let a_owner = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("p".into(), Box::new(["A".into()])),
        );
        let b_owner = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("p".into(), Box::new(["B".into()])),
        );
        let comparable = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("java.lang".into(), Box::new(["Comparable".into()])),
        );
        let a_plat = Type::new(
            db,
            TypeKind::TypeParam {
                owner: a_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let b_plat = Type::new(
            db,
            TypeKind::TypeParam {
                owner: b_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let b_non_null = Type::new(
            db,
            TypeKind::TypeParam {
                owner: b_owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        let bound = |param| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: comparable,
                    args: Box::new([TypeArg::Invariant(param)]),
                    outer: None,
                },
                Nullability::Unknown,
            )
        };
        let a_bounds = [vec![bound(a_plat)]];
        let b_plat_bounds = [vec![bound(b_plat)]];
        let b_non_null_bounds = [vec![bound(b_non_null)]];
        assert!(equivalent_generic_signatures(
            db,
            &GenericSignature {
                owner: a_owner,
                bounds: &a_bounds,
                receiver: None,
                params: &[a_plat],
            },
            &GenericSignature {
                owner: b_owner,
                bounds: &b_plat_bounds,
                receiver: None,
                params: &[b_plat],
            },
            1,
        ));
        assert!(!equivalent_generic_signatures(
            db,
            &GenericSignature {
                owner: a_owner,
                bounds: &a_bounds,
                receiver: None,
                params: &[a_plat],
            },
            &GenericSignature {
                owner: b_owner,
                bounds: &b_non_null_bounds,
                receiver: None,
                params: &[b_non_null],
            },
            1,
        ));
    }
}
