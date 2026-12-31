// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin extension functions as what a call on a value means.
//!
//! [`super::call::extensions_in_scope`] finds an extension by its name, from
//! the innermost scope outward, among those whose declared receiver accepts
//! the value (Kotlin specification, "Call with an explicit receiver"). The
//! calls an operator, a delegate and a value's `invoke` stand for select one
//! of them here.

use std::cell::Cell;

use vlie_common::FileId;
use vlie_def::{FunctionItem, Item, KotlinValueParam, MemberItem};
use vlie_hir::{ExprId, FunctionLoc, MemberId};
use vlie_resolve::ResolvedName;
use vlie_salsa::{Db, DeclOrigin};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use super::call::ReceiverCall;
use super::candidate::{Candidate, Site};
use super::kotlin_call::{ArityFallback, KotlinSelection};
use super::overload::Applicability;
use super::receivers::Reached;
use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;

/// The function a source file declares as `name`, with that file.
pub(super) fn source_function<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<(FileId, &'a FunctionItem)> {
    match *name {
        ResolvedName::TopLevelFn { file, item_index } => {
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            match tree.items.get(item_index as usize)? {
                Item::Function(function) => Some((file, function)),
                _ => None,
            }
        }
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
                return None;
            };
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
                return match tree.items.get(member_index as usize)? {
                    Item::Function(function) => Some((file, function)),
                    _ => None,
                };
            }
            let class = vlie_def::class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
            match class.members.get(member_index as usize)? {
                MemberItem::Method(function) => Some((file, function)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The class the extension `name`, from source or a class file, declares as
/// its receiver; `None` for one that names no class.
pub(super) fn receiver_class<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    let library = match *name {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => ctx
            .type_decl(owner)
            .kotlin_receiver_type(member_index)
            .map(|written| (owner, member_index, written)),
        _ => None,
    };
    let class = match library {
        Some((owner, member_index, written)) => {
            if let Some(mut resolved) = crate::member_parameters::resolve_kotlin_member_type_ref(
                ctx.db,
                ctx.fim(),
                owner,
                member_index,
                &written,
            ) {
                while let TypeKind::Alias { expansion, .. } = resolved.kind(ctx.db) {
                    resolved = *expansion;
                }
                match resolved.kind(ctx.db) {
                    TypeKind::Applied { base, .. } => *base,
                    _ => return None,
                }
            } else {
                vlie_resolve::resolve_type_ref_to_id(ctx.db, ctx.fim(), &written)?
            }
        }
        None => {
            let (file, function) = source_function(ctx, name)?;
            let receiver = function.receiver_type.as_ref()?;
            let imports = vlie_resolve::file_import_map(ctx.db, ctx.db.lookup_file(file)?);
            match *name {
                ResolvedName::Member { owner, .. }
                | ResolvedName::Extension {
                    receiver: owner, ..
                } if !ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) => {
                    let fqn = owner.fqn(ctx.db);
                    vlie_resolve::resolve_type_ref_to_id_in_class_scope(
                        ctx.db,
                        &imports,
                        receiver,
                        &fqn.class_path,
                    )?
                }
                _ => vlie_resolve::resolve_type_ref_to_id(ctx.db, &imports, receiver)?,
            }
        }
    };
    Some(crate::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        class,
        Nullability::Unknown,
    ))
}

/// Whether a function type's `receiver` takes a value of type `value`, type
/// arguments included and the nullability of the value itself left out,
/// which the call's own checks report. What can't be read is never ruled
/// out, and a type still being inferred is compared by class alone.
pub(super) fn receiver_accepts<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    value: Type<'db>,
) -> bool {
    let mut nominal = receiver;
    while let TypeKind::Alias { expansion, .. } = nominal.kind(ctx.db) {
        nominal = *expansion;
    }
    if let Some(class) = crate::subtype_checker::function_class(ctx.db, ctx.view, nominal) {
        nominal = class;
    }
    let TypeKind::Applied { base, .. } = nominal.kind(ctx.db) else {
        return true;
    };
    if base.is(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
        || base.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
    {
        return true;
    }
    let super::receiver_bounds::ReceiverBounds::Classes(classes) =
        super::receiver_bounds::receiver_bound_classes(ctx, value)
    else {
        return true;
    };
    let mut checker = SubtypeChecker::with_rigid(
        ctx.db,
        ctx.view,
        super::resolve::rigid_type_param_owners(ctx).clone(),
    );
    let unread = |ty: Type<'db>| ty.has_error(ctx.db) || ty.has_solver_state(ctx.db);
    let class = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Nullable,
    );
    classes.into_iter().any(|bound| {
        if unread(receiver) || unread(bound) {
            return checker.is_subtype(bound, class);
        }
        let bound = Type::new(ctx.db, bound.kind(ctx.db).clone(), Nullability::NotNull);
        checker.is_assignable(bound, receiver)
    })
}

/// Whether the extension function `name`, found for the class of `receiver`,
/// takes a value of that type: null where the value may be null, and a value
/// of no class type, which name lookup finds every extension for.
pub(super) fn takes_value<'db>(
    ctx: &InferenceContext<'db>,
    name: &Reached<'db>,
    receiver: Type<'db>,
) -> bool {
    if matches!(receiver.kind(ctx.db), TypeKind::Applied { .. })
        && receiver.nullability(ctx.db) != Nullability::Nullable
    {
        return true;
    }
    match Candidate::extension_function(ctx, name, name.site(ctx)) {
        Some(function) => super::delegate::receiver_solution(ctx, &function, receiver).is_some(),
        None => receiver_type_args(ctx, name, receiver).is_some(),
    }
}

/// The extension `name` as a candidate of a call on a value, its receiver
/// left out of its parameters: a file's facade class and a class file list it
/// first, as the method Java calls takes it.
pub(super) fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &Reached<'db>,
) -> Option<Candidate<'db>> {
    if matches!(
        name.name,
        ResolvedName::Local(_) | ResolvedName::Captured { .. }
    ) {
        return super::bare_call::candidate(ctx, expr, name);
    }
    declared_candidate(ctx, name, name.site(ctx))
}

/// The signature of a declared extension reached through `site`, excluding
/// its receiver parameter.
fn declared_candidate<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    site: Site<'db>,
) -> Option<Candidate<'db>> {
    let mut candidate = Candidate::of(ctx, name, site)?;
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return Some(candidate);
    };
    let decl = ctx.type_decl(owner);
    let declared = match decl.kotlin_member(member_index).and_then(|m| m.function()) {
        Some(function) => function.value_parameters.len(),
        // A class file without Kotlin metadata doesn't say which parameters
        // are the source's own.
        None if decl.is_kotlin_file_facade(ctx.db) => candidate.params.len().saturating_sub(1),
        None => return Some(candidate),
    };
    if candidate.params.len() > declared {
        candidate.params.remove(0);
    }
    Some(candidate)
}

/// Whether an extension in scope with ordinary priority takes the arguments
/// of `call` on a value of type `receiver`.
pub(super) fn has_ordinary_extension<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> bool {
    !call_names(ctx, call, receiver, ArityFallback::OrdinaryOnly).is_empty()
}

/// The source-level value parameters of a Kotlin extension read from a class file.
pub(super) fn library_value_parameters<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Vec<KotlinValueParam>> {
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return None;
    };
    let declaration = ctx.type_decl(owner);
    let (has_receiver, _) = declaration.member_kotlin_param_shape(ctx.db, member_index)?;
    if !has_receiver {
        return None;
    }
    declaration.member_kotlin_value_params(ctx.db, member_index)
}

/// The first extension level with a function that accepts the supplied arguments,
/// or, if recovery is allowed, the nearest level with a compatible receiver.
/// A search that encountered no receiver-compatible declaration needs no
/// recovery lookup.
pub(super) fn call_names<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    fallback: ArityFallback,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    call_names_with_applicability(ctx, call, receiver, fallback).0
}

/// The selected extension level and whether it is applicable rather than a
/// recovery level.
///
/// Every function value has a built-in `invoke`, so an extension `invoke`
/// takes part in its call only when it takes the value: kotlinc ranks a wrong
/// receiver below wrong arguments of the built-in one.
pub(super) fn call_names_with_applicability<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    fallback: ArityFallback,
) -> (smallvec::SmallVec<[Reached<'db>; 1]>, bool) {
    let calls_function = call.method_name == vlie_resolve::ConventionName::Invoke.as_str()
        && matches!(receiver.kind(ctx.db), TypeKind::Function { .. });
    // The call itself reports a receiver that can be null.
    let function_value = calls_function
        .then(|| Type::new(ctx.db, receiver.kind(ctx.db).clone(), Nullability::NotNull));
    let competes = |name: &Reached<'db>| {
        function_value.is_none_or(|value| {
            matches!(
                name.name,
                ResolvedName::Local(_) | ResolvedName::Captured { .. }
            ) || takes_value(ctx, name, value)
        })
    };
    let receiver_matched = Cell::new(false);
    let applies = |name: &Reached<'db>| {
        competes(name) && {
            receiver_matched.set(true);
            name_applies(ctx, call, receiver, name)
        }
    };
    let in_scope = |takes: &dyn Fn(&Reached<'db>) -> bool| {
        super::call::extensions_in_scope_matching(
            ctx,
            call.expr_id,
            call.method_name,
            receiver,
            takes,
        )
    };
    let mut names = if fallback == ArityFallback::OrdinaryOnly {
        in_scope(&|name| applies(name) && !super::kotlin_call::has_low_priority(ctx, name))
    } else {
        super::kotlin_call::by_priority(ctx, &applies, &in_scope)
    };
    if names.is_empty() && fallback == ArityFallback::Allowed && receiver_matched.get() {
        if calls_function {
            // A mapped extension that fails argument typing outranks an
            // invoke with an argument mapping failure, even in an outer
            // scope. If none maps, the built-in invoke supplies recovery.
            let witnesses = super::overload::explicit_type_arg_types(
                ctx,
                call.type_args,
                ctx.expr_position(call.expr_id),
            );
            let maps_arguments = |name: &Reached<'db>| {
                competes(name)
                    && candidate(ctx, call.expr_id, name).is_some_and(|mut candidate| {
                        candidate.called_on = Some(receiver);
                        KotlinSelection::of_candidates(
                            ctx,
                            vec![candidate],
                            call.expr_id,
                            call.arg_tys,
                            call.args,
                            &witnesses,
                        )
                        .has_mapped_candidate()
                    })
            };
            return (in_scope(&maps_arguments), false);
        }
        return (in_scope(&competes), false);
    }
    let local_function =
        |name: &Reached<'db>| super::call::is_local_function_declaration(ctx, name);
    if names.iter().any(local_function) {
        names.retain(|name| local_function(name));
    }
    let applicable = !names.is_empty();
    (names, applicable)
}

/// Check the argument applicability of an extension candidate whose receiver
/// has already been checked by the lexical lookup.
pub(super) fn name_applies<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    name: &Reached<'db>,
) -> bool {
    if super::call::is_lexical_function_value(ctx, name) {
        return super::call::value_callee_type(ctx, call.expr_id, name).is_some_and(|value| {
            super::invoke::extension_value_applies(ctx, call, &value, receiver)
        });
    }
    if receiver.nullability(ctx.db) == Nullability::Nullable
        && !super::flow::extension_accepts_nullable_receiver(ctx, call.expr_id, name, receiver)
    {
        return false;
    }
    if let ResolvedName::Local(binding) = name.name {
        return super::call::local_extension(ctx, binding, call, Some(receiver)).is_some();
    }
    if let Some(mut candidate) = candidate(ctx, call.expr_id, name) {
        candidate.called_on = Some(receiver);
        return super::bare_call::takes_arguments(ctx, call, candidate);
    }
    super::call::value_callee_type(ctx, call.expr_id, name).is_some()
}

/// Whether a function takes `call` on a value of type `receiver` as it is: a
/// member of its type, or an extension in scope. Neither takes a value that
/// may be null unless it says so.
pub(super) fn takes_receiver<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> bool {
    let member = || {
        receiver.nullability(ctx.db) == Nullability::NotNull
            && super::func::receiver_member_candidates(
                ctx,
                call.expr_id,
                receiver,
                call.method_name,
                call.args,
            )
            .into_iter()
            .any(|member| super::bare_call::takes_arguments(ctx, call, member))
    };
    let function_takes = |mut ty: Type<'db>| {
        while let TypeKind::Alias { expansion, .. } = ty.kind(ctx.db) {
            ty = *expansion;
        }
        match ty.kind(ctx.db) {
            TypeKind::Function {
                receiver: Some(formal),
                ..
            } => SubtypeChecker::with_rigid(
                ctx.db,
                ctx.view,
                super::resolve::rigid_type_param_owners(ctx).clone(),
            )
            .is_subtype(receiver, *formal),
            _ => false,
        }
    };
    let extension = |name: &Reached<'db>| match &name.name {
        ResolvedName::Local(binding) => match ctx.binding_types.get(binding) {
            Some(InferTy::Resolved(function)) => function_takes(*function),
            _ => false,
        },
        ResolvedName::Captured { owner, binding } => {
            match super::class_facts::captured_local_type(ctx, *owner, *binding) {
                Some(InferTy::Resolved(function)) => function_takes(function),
                _ => false,
            }
        }
        _ => Candidate::extension_function(ctx, name, name.site(ctx)).is_some_and(|function| {
            super::delegate::extension_probe(ctx, &function, receiver).is_some()
        }),
    };
    member()
        || call_names(ctx, call, receiver, ArityFallback::Refused)
            .iter()
            .any(extension)
}

/// The function that the Kotlin call `call` on a value of type `receiver`
/// means, as an extension in scope, with the call's type. `None` when no
/// extension of the name takes the value and the arguments.
pub(super) fn type_extension_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    diagnose: bool,
) -> Option<(ResolvedName<'db>, InferTy<'db>)> {
    let names = call_names(ctx, call, receiver, ArityFallback::Refused);
    if let [name] = names.as_slice()
        && super::call::is_lexical_function_value(ctx, name)
        && let Some(value) = super::call::value_callee_type(ctx, call.expr_id, name)
    {
        let result = super::invoke::extension_value_call(
            ctx,
            call,
            Some(&value),
            receiver,
            ArityFallback::Refused,
        )?;
        return Some((name.name.clone(), result));
    }
    if let [name] = &names[..]
        && let ResolvedName::Local(binding) = name.name
    {
        let function = super::call::local_extension(ctx, binding, call, Some(receiver))?;
        return Some((
            name.name.clone(),
            super::call::type_value_call(ctx, call, &function),
        ));
    }
    let type_args = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    let candidates = names
        .iter()
        .filter_map(|name| {
            let mut c = candidate(ctx, call.expr_id, name)?;
            c.called_on = Some(receiver);
            Some(c)
        })
        .collect();
    let selection = KotlinSelection::of_candidates(
        ctx,
        candidates,
        call.expr_id,
        call.arg_tys,
        call.args,
        &type_args,
    );
    let selected = selection.applicable_candidate()?;
    let function = selected.name.clone();
    if diagnose {
        super::kotlin_call::kotlin_overload_ambiguity(
            ctx,
            call.expr_id,
            call.method_name,
            &selection,
            call.arg_tys,
            Some(receiver),
        );
        super::call::check_ambiguous_context_argument(
            ctx,
            call.expr_id,
            selection.context_parameters(&function),
        );
        super::call::check_self_recursion(ctx, call.expr_id, &function);
    }
    if let ResolvedName::Local(binding) = function {
        let selected = super::call::local_extension(ctx, binding, call, Some(receiver))?;
        return Some((function, super::call::type_value_call(ctx, call, &selected)));
    }

    if matches!(function, ResolvedName::Captured { .. }) {
        let result = super::call::type_value_call(ctx, call, selected);
        return Some((function, result));
    }

    let result = super::call::infer_call_result(
        ctx,
        call.expr_id,
        None,
        &Some(InferTy::Resolved(receiver)),
        Some(receiver),
        &function,
        Some(selected.clone()),
        call.arg_tys,
        call.args,
        call.type_args,
        Applicability::Applies,
    );
    Some((function, result))
}

/// An extension a call through a receiver can select, with what the receiver
/// says about its type parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionOverload<'db> {
    /// The extension, a member of a file's facade or of a class.
    pub member: MemberId<'db>,
    /// The argument the receiver decides for each of its type parameters.
    pub receiver_type_args: Box<[Option<Type<'db>>]>,
}

/// The extensions named `name` that the Kotlin call `expr` of the body of
/// `func` can select through a receiver of type `receiver`, whatever the
/// call's arguments: those a class in scope declares, as inference finds
/// them, and then those of `top_level`, extension functions of file facades,
/// in their order. Each takes the receiver, by its declared receiver type,
/// its type parameters and their bounds. One whose receiver type can't be
/// told takes any.
pub fn extension_overloads<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    top_level: Vec<MemberId<'db>>,
) -> Vec<ExtensionOverload<'db>> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return Vec::new();
    };
    let body = vlie_hir::function_body(db, func);
    let ctx = InferenceContext::new(db, func, body, vlie_resolve::file_import_map(db, file));
    let of_classes = super::call::extensions_in_scope(&ctx, expr, name, receiver)
        .into_iter()
        .filter_map(|found| match found.name {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => Some(MemberId::new(owner, member_index)),
            _ => None,
        })
        .filter(|member| !ctx.type_decl(member.owner).is_kotlin_file_facade(db));
    of_classes
        .chain(top_level)
        .filter_map(|member| overload(&ctx, member, receiver))
        .collect()
}

/// Which of the top-level `extensions` a value of type `receiver` can call
/// from the body of `func`, one answer for each, in their order: each by its
/// declared receiver type, type parameters, bounds and nullability, as a call
/// solves them. A receiver that can be null fits only an extension whose
/// receiver admits `null`.
pub fn extensions_accepting<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    receiver: Type<'db>,
    extensions: &[(MemberId<'db>, ExtensionKind)],
) -> Vec<bool> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return vec![false; extensions.len()];
    };
    let body = vlie_hir::function_body(db, func);
    let ctx = InferenceContext::new(db, func, body, vlie_resolve::file_import_map(db, file));
    extensions
        .iter()
        .map(|&(member, kind)| {
            let name = ResolvedName::Member {
                owner: member.owner,
                member_index: member.index,
            };
            let candidate = match kind {
                ExtensionKind::Function => {
                    Candidate::extension_function(&ctx, &name, Site::Declared)
                }
                ExtensionKind::Property => Candidate::extension_property(&ctx, &name, None),
            };
            candidate.is_some_and(|candidate| {
                super::delegate::receiver_solution(&ctx, &candidate, receiver).is_some()
            })
        })
        .collect()
}

/// The implicit receivers of one body. Those the body as a whole has are read
/// once, so a check can ask for the receivers at each expression.
pub struct ImplicitReceivers<'db> {
    /// The receivers around the body's lambdas, innermost first: the enclosing
    /// extension declaration's receiver, enclosing classes that have an
    /// instance (`inner` classes, not plain nested classes) with their
    /// identity type arguments and companions, and receivers around local or
    /// anonymous classes.
    around: Vec<Type<'db>>,
}

impl<'db> ImplicitReceivers<'db> {
    /// The receivers of the body `func`.
    pub fn of_body(db: &'db dyn Db, func: FunctionLoc<'db>) -> Self {
        let mut around: Vec<Type<'db>> = Vec::new();
        if let Some(file) = db.lookup_file(func.file(db)) {
            let ctx = InferenceContext::new(
                db,
                func,
                vlie_hir::function_body(db, func),
                vlie_resolve::file_import_map(db, file),
            );
            around.extend(super::receivers::extension_type(&ctx, None));
            around.extend(super::receivers::kotlin_enclosing_class_and_companion_receivers(&ctx));
            around.extend(
                super::receivers::receivers_around_class(&ctx)
                    .into_iter()
                    .map(|around| around.ty),
            );
            around.retain(|ty| !ty.has_error(db));
        }
        Self { around }
    }

    /// The receivers in scope at `scope`, innermost first: those of the
    /// lambdas around it, then those around the body. `scopes` and `inferred`
    /// are the scopes and the inference result of the same body.
    pub fn at(
        &self,
        db: &'db dyn Db,
        scopes: &vlie_hir::BodyScopes<'db>,
        scope: vlie_hir::ScopeIdx<'db>,
        inferred: &crate::InferenceResult<'db>,
    ) -> Vec<Type<'db>> {
        scopes
            .lambda_scopes(scope)
            .filter_map(|lambda| inferred.lambda_receiver(lambda))
            .filter(|ty| !ty.has_error(db))
            .chain(self.around.iter().copied())
            .collect()
    }
}

/// The implicit receivers in scope at `scope` of `func`, innermost first, as
/// [`ImplicitReceivers::at`] gives them. `inferred` is the inference result
/// of `func` that the caller holds: a read of another inference query here
/// would infer the body a second time.
pub fn implicit_receivers_at<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    scope: vlie_hir::ScopeIdx<'db>,
    inferred: &crate::InferenceResult<'db>,
) -> Vec<Type<'db>> {
    let body = vlie_hir::function_body(db, func);
    ImplicitReceivers::of_body(db, func).at(db, &body.scopes, scope, inferred)
}

/// Which top-level `candidates` can resolve the call expression `call` in
/// `func`, one answer for each in their order.
///
/// When `receiver` is `Some`, each candidate is checked as an extension on
/// that receiver (receiver compatibility plus call-argument applicability for
/// functions, or invokability for properties). When `receiver` is `None`, each
/// candidate is checked as a non-extension top-level function (argument
/// applicability) or top-level property (invokability).
pub fn callables_applicable_to_call<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    call: ExprId<'db>,
    receiver: Option<Type<'db>>,
    candidates: &[(MemberId<'db>, ExtensionKind)],
) -> Vec<bool> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return vec![false; candidates.len()];
    };
    let body = vlie_hir::function_body(db, func);
    if (call.into_raw().into_u32() as usize) >= body.body.exprs.len() {
        return vec![false; candidates.len()];
    }
    let call = match &body.body.exprs[call] {
        vlie_hir::Expr::SafeCall { call, .. } => *call,
        _ => call,
    };
    if (call.into_raw().into_u32() as usize) >= body.body.exprs.len() {
        return vec![false; candidates.len()];
    }
    let vlie_hir::Expr::Call {
        args, type_args, ..
    } = &body.body.exprs[call]
    else {
        return match receiver {
            Some(ty) => extensions_accepting(db, func, ty, candidates),
            None => vec![true; candidates.len()],
        };
    };
    let inferred = crate::inference_cyclic(db, func);
    let arg_tys: Vec<InferTy<'db>> = args
        .iter()
        .map(|&arg| {
            InferTy::Resolved(
                inferred
                    .expr_types
                    .get(arg)
                    .unwrap_or_else(|| Type::new_error(db)),
            )
        })
        .collect();
    let ctx = InferenceContext::new(
        db,
        func,
        body.clone(),
        vlie_resolve::file_import_map(db, file),
    );
    let explicit_type_args =
        super::overload::explicit_type_arg_types(&ctx, type_args, ctx.expr_position(call));
    candidates
        .iter()
        .map(|&(member, kind)| {
            callable_applicable(
                &ctx,
                call,
                args,
                &arg_tys,
                &explicit_type_args,
                receiver,
                member,
                kind,
            )
        })
        .collect()
}

#[expect(
    clippy::too_many_arguments,
    reason = "shares precomputed call arguments, types, and explicit type args across candidates"
)]
fn callable_applicable<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
    explicit_type_args: &[Type<'db>],
    receiver: Option<Type<'db>>,
    member: MemberId<'db>,
    kind: ExtensionKind,
) -> bool {
    match kind {
        ExtensionKind::Function => {
            let fn_name = match member.owner.origin(ctx.db) {
                DeclOrigin::Source(file)
                    if ctx.type_decl(member.owner).is_kotlin_file_facade(ctx.db) =>
                {
                    ResolvedName::TopLevelFn {
                        file,
                        item_index: member.index,
                    }
                }
                _ => ResolvedName::Member {
                    owner: member.owner,
                    member_index: member.index,
                },
            };
            let cand = if let Some(recv_ty) = receiver {
                let Some(ext) = Candidate::extension_function(ctx, &fn_name, Site::Declared) else {
                    return false;
                };
                if super::delegate::receiver_solution(ctx, &ext, recv_ty).is_none() {
                    return false;
                }
                let Some(mut cand) = candidate(ctx, call, &Reached::declared(fn_name)) else {
                    return false;
                };
                cand.called_on = Some(recv_ty);
                cand
            } else {
                let Some(cand) = Candidate::of(ctx, &fn_name, Site::Declared) else {
                    return false;
                };
                cand
            };
            let selection = KotlinSelection::of_candidates(
                ctx,
                vec![cand],
                call,
                arg_tys,
                args,
                explicit_type_args,
            );
            selection.applicable_candidate().is_some()
        }
        ExtensionKind::Property => {
            let prop_ty = if let Some(recv_ty) = receiver {
                let name = ResolvedName::Member {
                    owner: member.owner,
                    member_index: member.index,
                };
                let Some(ext) = Candidate::extension_property(ctx, &name, None) else {
                    return false;
                };
                let Some(probed) = super::delegate::extension_probe(ctx, &ext, recv_ty) else {
                    return false;
                };
                probed.probe()
            } else {
                let Some(ty) = top_level_property_type(ctx, member) else {
                    return false;
                };
                ty
            };
            !super::call::value_not_invokable(ctx, call, &InferTy::Resolved(prop_ty))
        }
    }
}

/// The declared type of a non-extension top-level Kotlin property, or `None`
/// when it cannot be read.
fn top_level_property_type<'db>(
    ctx: &InferenceContext<'db>,
    member: MemberId<'db>,
) -> Option<Type<'db>> {
    let db = ctx.db;
    match member.owner.origin(db) {
        DeclOrigin::Source(file) => {
            let src = db.lookup_file(file)?;
            let tree = ctx.declarations(src);
            let Item::Property(prop) = tree.items.get(member.index as usize)? else {
                return None;
            };
            if let Some(type_ref) = &prop.type_ref {
                let imports = vlie_resolve::file_import_map(db, src);
                return Some(crate::context::resolve_type_ref_impl(
                    db, &imports, type_ref,
                ));
            }
            let loc =
                FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(member.index), 0);
            crate::property_type_from_body(db, loc)
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(member.owner);
            let type_ref = decl
                .kotlin_return_type(member.index)
                .or_else(|| decl.member_type_ref(db, member.index))?;
            crate::member_parameters::resolve_kotlin_member_type_ref(
                db,
                ctx.fim(),
                member.owner,
                member.index,
                &type_ref,
            )
            .or_else(|| {
                Some(crate::context::resolve_type_ref_impl(
                    db,
                    ctx.fim(),
                    &type_ref,
                ))
            })
        }
        _ => None,
    }
}

/// What a top-level extension declares.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExtensionKind {
    /// `fun T.name()`.
    Function,
    /// `val T.name`.
    Property,
}

/// `member` as an overload of a call on `receiver`, `None` when it is no
/// extension that takes the receiver.
fn overload<'db>(
    ctx: &InferenceContext<'db>,
    member: MemberId<'db>,
    receiver: Type<'db>,
) -> Option<ExtensionOverload<'db>> {
    let name = match member.owner.origin(ctx.db) {
        // A source file's facade numbers its members as the file's items.
        DeclOrigin::Source(file) if ctx.type_decl(member.owner).is_kotlin_file_facade(ctx.db) => {
            ResolvedName::TopLevelFn {
                file,
                item_index: member.index,
            }
        }
        _ => ResolvedName::Member {
            owner: member.owner,
            member_index: member.index,
        },
    };
    Some(ExtensionOverload {
        member,
        receiver_type_args: receiver_type_args(ctx, &name, receiver)?,
    })
}

/// The argument a receiver of type `receiver` decides for each type parameter
/// of the extension `name`, `None` when it is no extension that takes the
/// receiver. One whose receiver type can't be told takes any.
fn receiver_type_args<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    receiver: Type<'db>,
) -> Option<Box<[Option<Type<'db>>]>> {
    let candidate = declared_candidate(ctx, name, Site::Declared)?;
    let (formal, own) = (candidate.extended?, candidate.type_params);
    let type_args = if formal.has_error(ctx.db) {
        own.iter()
            .flat_map(|own| own.names.iter())
            .map(|_| None)
            .collect()
    } else {
        super::delegate::solve_receiver(ctx, formal, own.as_ref(), receiver)?
            .into_iter()
            .map(|(ty, informed)| informed.then_some(ty))
            .collect()
    };
    Some(type_args)
}

#[cfg(test)]
mod tests {
    use vlie_hir::{Expr, ExprId, FunctionLoc, MemberId};
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use super::{ExtensionKind, callables_applicable_to_call};

    #[test]
    fn callables_applicable_to_call_with_out_of_bounds_expr_id_does_not_panic() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin("fun f() {}");
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 0);
        let invalid = ExprId::from_raw(la_arena::RawIdx::from_u32(999));
        let owner = TypeId::new(db, DeclOrigin::Source(file_id), FqName::empty());
        let out = callables_applicable_to_call(
            db,
            func,
            invalid,
            None,
            &[(MemberId::new(owner, 0), ExtensionKind::Function)],
        );
        assert_eq!(out, vec![false]);
    }

    #[test]
    fn callables_applicable_to_call_checks_generic_extension_receiver_against_argument() {
        let mut db = TestDb::new();
        let (_, ext_file) = db.add_file_at(
            "/w/ext/Ext.kt",
            "package ext
             class Box<T>
             class A
             class B
             fun <T> Box<T>.foo(x: T) {}",
            vlie_salsa::Language::Kotlin,
        );
        let (_, use_file) = db.add_file_at(
            "/w/use/Use.kt",
            "package use
             import ext.Box
             import ext.A
             import ext.B
             fun mismatch(box: Box<A>, b: B) { box.foo(b) }
             fun matches(box: Box<A>, a: A) { box.foo(a) }",
            vlie_salsa::Language::Kotlin,
        );
        db.seal_workspace();
        let db = db.db();
        let facade = TypeId::new(
            db,
            DeclOrigin::Source(ext_file),
            FqName::new(
                smol_str::SmolStr::new_static("ext"),
                vec![smol_str::SmolStr::new_static("ExtKt")].into_boxed_slice(),
            ),
        );
        let ext_candidate = [(MemberId::new(facade, 3), ExtensionKind::Function)];

        let check = |item_index: u32| {
            let func =
                FunctionLoc::of_member(db, use_file, vlie_def::ItemLoc::top_level(item_index), 0);
            let body = vlie_hir::function_body(db, func);
            let inferred = crate::inference_cyclic(db, func);
            let (call_id, recv_id) = body
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::Call {
                        receiver: Some(recv),
                        method_name,
                        ..
                    } if method_name == "foo" => Some((id, *recv)),
                    _ => None,
                })
                .expect("foo call");
            let recv_ty = inferred.expr_types.get(recv_id).expect("receiver type");
            callables_applicable_to_call(db, func, call_id, Some(recv_ty), &ext_candidate)
        };

        assert_eq!(
            check(0),
            vec![false],
            "generic extension `fun <T> Box<T>.foo(x: T)` must reject `Box<A>().foo(B())`"
        );
        assert_eq!(
            check(1),
            vec![true],
            "generic extension `fun <T> Box<T>.foo(x: T)` must accept `Box<A>().foo(A())`"
        );
    }
}
