// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin calls of a value: `f(x)` where `f` is a property or a local whose
//! type is a function type or has an `invoke` operator, its own or an
//! extension's (SPC-0600).

use vlie_hir::{Expr, ExprId};
use vlie_resolve::{ConventionName, ResolvedName};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;

use super::call::{Pass, ReceiverCall, SelectionLookup};
use super::candidate::{Candidate, CandidateResult, TypeArgFit};
use super::implicit_it::ImplicitIt;
use super::java_property::{Getters, JavaProperty};
use super::kotlin_call::{ArityFallback, KotlinSelection, type_receiver_call};

/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.
pub(super) fn member_property_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    on: super::narrow_places::CalledOn<'db>,
) -> Option<InferTy<'db>> {
    member_property_call_matching(ctx, call, receiver, on, &|ctx, value| {
        matches!(on, super::narrow_places::CalledOn::Written)
            || !has_deferred_invoke(ctx, call, value)
    })
}

/// A member property's top-level extension invoke is selected after the
/// ordinary callable levels, just as a lexical value's extension invoke is.
pub(super) fn deferred_member_property_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
) -> Option<InferTy<'db>> {
    for receiver in super::receivers::lexical_receivers(ctx, call.expr_id) {
        for class in super::receivers::member_classes(ctx, receiver.ty) {
            if let Some(result) = member_property_call_matching(
                ctx,
                call,
                class,
                super::narrow_places::CalledOn::Implicit(receiver.id),
                &|ctx, value| has_deferred_invoke(ctx, call, value),
            ) {
                return Some(result);
            }
        }
    }
    None
}

fn has_deferred_invoke<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    !invokes_itself(ctx, call, value)
        && !invoked_by_scoped_extension(ctx, call, value)
        && invoked_by_extension(ctx, call, value)
}

fn member_property_call_matching<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    on: super::narrow_places::CalledOn<'db>,
    accepts: &dyn Fn(&InferenceContext<'db>, Type<'db>) -> bool,
) -> Option<InferTy<'db>> {
    let field_scope =
        if super::receivers::call_class_qualifier(ctx, call.expr_id, receiver).is_some() {
            super::resolve::FieldScope::StaticOnly
        } else {
            super::resolve::FieldScope::InstanceOnly
        };
    let field_scope = super::receivers::narrow_field_scope(ctx, receiver, field_scope);
    // The property of a Java getter, or else an extension in scope, answers
    // before a member the call can't reach, and before one whose value
    // doesn't take the call: reading that one's type makes nothing recursive.
    let mut declared = false;
    let member = ctx.typed_if_chosen(|ctx| {
        if super::resolve::kotlin_property_hidden(ctx, receiver, call.method_name, field_scope) {
            return None;
        }
        let (property, ty) =
            super::receivers::member_property(ctx, receiver, call.method_name, field_scope)?;
        declared = true;
        if super::property::is_recursive_property(ctx, &property) {
            return None;
        }
        let result = match property {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => {
                let cast = super::resolve::member_callee_cast(
                    ctx,
                    call.expr_id,
                    on,
                    (owner, member_index),
                    ty,
                );
                if accepts(ctx, cast.ty) {
                    invoke_member_callee(ctx, call, cast)
                } else {
                    None
                }
            }
            _ if accepts(ctx, ty) => value_call(ctx, call, ty),
            _ => None,
        };
        Some((property, result?))
    });
    if let Some((property, result)) = member {
        record_property(ctx, call, &property);
        return Some(result);
    }
    if declared {
        return None;
    }
    if super::receivers::call_class_qualifier(ctx, call.expr_id, receiver).is_some() {
        return None;
    }
    let property = accessible_property(ctx, call, receiver)?;
    if accepts(ctx, property.ty(ctx)) {
        property_value_call(ctx, call, &property)
    } else {
        None
    }
}

/// The property the callee of `call` names that a Java getter the call can
/// access gives `receiver`.
fn accessible_property<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<JavaProperty<'db>> {
    super::java_property::find(
        ctx,
        call.expr_id,
        receiver,
        call.method_name,
        Getters::Accessible,
    )
}

/// The type of `call` as a call of the value of `property`.
fn property_value_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    property: &JavaProperty<'db>,
) -> Option<InferTy<'db>> {
    let result = value_call(ctx, call, property.ty(ctx))?;
    super::java_property::call_value(ctx, call.expr_id, property);
    Some(result)
}

/// The type of the bare `call` as a call of the value of the property a Java
/// getter gives an implicit receiver, where that comes before `callees`, the
/// functions of the name. A value that is a function, or whose class has an
/// `invoke` that takes the arguments, comes before a function declared
/// further out than the receiver.
/// One only an extension `invoke` calls comes after every function that takes
/// the arguments.
pub(super) fn bare_java_property_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callees: &super::bare_call::Callees<'db>,
) -> Option<InferTy<'db>> {
    let taken = callees.applicable && !callees.names.is_empty();
    let receivers = if taken {
        super::bare_call::receivers_before(
            ctx,
            call.expr_id,
            &super::bare_call::declarations(&callees.names),
        )
    } else {
        super::receivers::implicit_receivers(ctx, call.expr_id)
    };
    receivers.into_iter().find_map(|receiver| {
        let property = accessible_property(ctx, call, receiver)?;
        if taken && !invokes_itself(ctx, call, property.ty(ctx)) {
            return None;
        }
        property_value_call(ctx, call, &property)
    })
}

/// Unwrap `TypeKind::Alias` (with cycle guard) and `TypeKind::Flexible`
/// layers while preserving outer nullability.
pub(super) fn unwrap_callable_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    mut ty: Type<'db>,
) -> Type<'db> {
    let mut nullable = ty.nullability(db) == Nullability::Nullable;
    let mut depth = 0;
    while depth < 16 {
        match ty.kind(db) {
            TypeKind::Alias { expansion, .. } => {
                ty = *expansion;
                nullable |= ty.nullability(db) == Nullability::Nullable;
                depth += 1;
            }
            TypeKind::Flexible { lower, .. } => {
                ty = *lower;
                depth += 1;
            }
            _ => break,
        }
    }
    if nullable && ty.nullability(db) != Nullability::Nullable {
        ty.with_top_nullability(db, Nullability::Nullable)
    } else {
        ty
    }
}

/// Whether a value of type `value` is a function or has an `invoke` of its
/// own that takes the arguments of `call`.
pub(super) fn invokes_itself<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    let unwrapped = unwrap_callable_type(ctx.db, value);
    if matches!(unwrapped.kind(ctx.db), TypeKind::Function { .. }) {
        return function_value_params(ctx, call.expr_id, unwrapped, call.arg_tys.len())
            .is_some_and(|(params, ret)| {
                super::bare_call::takes_arguments(
                    ctx,
                    call,
                    super::call::function_invoke_candidate(ctx, unwrapped, params, ret),
                )
            });
    }
    let invokes = member_invokes(ctx, call, unwrapped);
    if invokes.is_empty() {
        return false;
    }
    let witnesses = if call.type_args.is_empty() {
        Vec::new()
    } else {
        super::overload::explicit_type_arg_types(
            ctx,
            call.type_args,
            ctx.expr_position(call.expr_id),
        )
    };
    invokes.into_iter().any(|(invoke, accessible)| {
        accessible
            && takes_callback_shapes(ctx, call, invoke.clone())
            && super::bare_call::takes_arguments_with_witnesses(ctx, call, invoke, &witnesses)
    })
}

/// The `invoke` operators the class of `value` has, each with whether the body
/// can access it.
fn member_invokes<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> Vec<(Candidate<'db>, bool)> {
    super::receivers::member_classes(ctx, value)
        .into_iter()
        .filter_map(|class| SelectionLookup::at_site(ctx, call, class))
        .flat_map(|lookup| {
            super::kotlin_call::receiver_members(
                ctx,
                lookup.tid,
                &lookup.receiver_args,
                lookup.written,
                &lookup.supers,
                ConventionName::Invoke.as_str(),
            )
            .into_iter()
            .map(move |member| {
                let accessible =
                    super::resolve::reaches_candidate(ctx, lookup.tid, &member.candidate);
                (member.candidate, accessible)
            })
        })
        .collect()
}

/// Whether an `invoke` of a value of type `value`, its own or an extension,
/// takes the arguments of `call`.
pub(super) fn invoke_applicable<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    let invoke = ReceiverCall {
        method_name: ConventionName::Invoke.as_str(),
        ..*call
    };
    invokes_itself(ctx, &invoke, value)
        || super::extension::call_names(ctx, &invoke, value, ArityFallback::Refused)
            .iter()
            .any(|name| {
                super::extension::candidate(ctx, call.expr_id, name)
                    .is_none_or(|candidate| takes_callback_shapes(ctx, call, candidate))
            })
}

/// Whether an extension `invoke` that an implicit receiver or a local scope
/// declares takes a value of type `value` and the arguments of `call`. It is
/// asked with the value, before a function declared further out.
pub(super) fn invoked_by_scoped_extension<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    let invoke = ReceiverCall {
        method_name: ConventionName::Invoke.as_str(),
        ..*call
    };
    let names = super::extension::call_names(ctx, &invoke, value, ArityFallback::Refused);
    let given =
        super::receivers::member_extensions(ctx, call.expr_id, invoke.method_name, &|name| {
            names.contains(name)
        });
    names.iter().any(|name| {
        let scoped = given.contains(name)
            || match name.name {
                ResolvedName::Local(_) => true,
                ResolvedName::Member { owner, .. } => {
                    super::narrow_places::dispatch_receiver(ctx, owner).is_some()
                }
                _ => false,
            };
        scoped
            && super::extension::candidate(ctx, call.expr_id, name)
                .is_none_or(|candidate| takes_callback_shapes(ctx, call, candidate))
    })
}

/// [`invoke_applicable`] for the call `expr_id` while it is scheduled, with
/// the types its arguments have so far. One not yet typed fits any parameter.
pub(super) fn applicable_so_far<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    value: Type<'db>,
) -> bool {
    holds_so_far(ctx, expr_id, &[], |call| {
        invoke_applicable(ctx, call, value)
    })
}

/// [`invoked_by_scoped_extension`] for the call `expr_id` while it is
/// scheduled, with the argument types `known_arg_tys` that a scope-tower
/// search offers, and for the others the types they have so far.
pub(super) fn scoped_extension_so_far<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    value: Type<'db>,
    known_arg_tys: &[Option<Type<'db>>],
) -> bool {
    holds_so_far(ctx, expr_id, known_arg_tys, |call| {
        invoked_by_scoped_extension(ctx, call, value)
    })
}

/// Whether `test` holds for the call `expr_id` as far as its arguments are
/// typed, those `known_arg_tys` gives at that type.
fn holds_so_far<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    known_arg_tys: &[Option<Type<'db>>],
    test: impl FnOnce(&ReceiverCall<'_, 'db>) -> bool,
) -> bool {
    let Expr::Call {
        method_name,
        args,
        type_args,
        ..
    } = &ctx.bwsm.body.exprs[expr_id]
    else {
        return false;
    };
    let arg_tys: Vec<_> = args
        .iter()
        .enumerate()
        .map(|(index, &arg)| {
            known_arg_tys
                .get(index)
                .copied()
                .flatten()
                .map(InferTy::Resolved)
                .unwrap_or_else(|| super::integer_literal::given_type(ctx, arg))
        })
        .collect();
    let call = ReceiverCall {
        expr_id,
        method_name,
        args,
        arg_tys: &arg_tys,
        type_args,
        pass: Pass::Declared,
    };
    test(&call)
}

/// Whether the parameters of `candidate` can take the lambdas and references
/// among the arguments of `call`, which hold before their types are known.
fn takes_callback_shapes<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    candidate: Candidate<'db>,
) -> bool {
    super::func::map_kotlin_candidate(ctx, call.expr_id, call.args, candidate)
        .is_some_and(|candidate| super::func::potentially_applicable(ctx, &candidate, call.args))
}

/// The parameters and result of the function type `value` as a call at
/// `expr` with `count` arguments gives them: its receiver is the first
/// parameter when the call writes it as an argument, and otherwise an
/// implicit receiver has to supply it. `None` when `value` is no function
/// type, or neither holds.
pub(super) fn function_value_params<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir::ExprId<'db>,
    value: Type<'db>,
    count: usize,
) -> Option<(Vec<Type<'db>>, Type<'db>)> {
    let value = unwrap_callable_type(ctx.db, value);
    let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = value.kind(ctx.db)
    else {
        return None;
    };
    let receiver_written = receiver.is_some() && count == params.len() + 1;
    if count != params.len() + usize::from(receiver_written) {
        return None;
    }
    let mut params = params.to_vec();
    if let Some(formal) = receiver {
        if receiver_written {
            params.insert(0, *formal);
        } else if !super::receivers::implicit_receivers(ctx, expr)
            .into_iter()
            .any(|actual| {
                crate::subtype_checker::SubtypeChecker::new(ctx.db, ctx.view)
                    .is_assignable(actual, *formal)
            })
        {
            return None;
        }
    }
    Some((params, *ret))
}

/// The extension property that answers the call `expr` of `name`, of the
/// first of `receivers` that has one. Its value must pass `takes`, which
/// also learns whether no extension function competes, and its level must
/// come before `competing`. A local declaration comes before every
/// property. `non_null_dispatch` rejects a nullable dispatch receiver even
/// where nothing competes, as the walk of a function literal's receivers
/// does.
pub(super) fn competing_extension_property<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir::ExprId<'db>,
    name: &str,
    receivers: Vec<Type<'db>>,
    competing: &[ResolvedName<'db>],
    non_null_dispatch: bool,
    takes: &dyn Fn(Type<'db>, bool) -> bool,
) -> Option<super::extension_property::Property<'db>> {
    if matches!(
        competing.first(),
        Some(ResolvedName::Local(_) | ResolvedName::Captured { .. })
    ) {
        return None;
    }
    let written_receiver = matches!(
        &ctx.bwsm.body.exprs[expr],
        vlie_hir::Expr::Call {
            receiver: Some(_),
            ..
        }
    );
    // Whether a competing member is a value doesn't take its type.
    let explicit_value = written_receiver
        && competing.iter().all(|candidate| {
            matches!(
                *candidate,
                ResolvedName::Member { owner, member_index }
                    if super::resolve::member_is_value(ctx, owner, member_index)
            )
        });
    let unrestricted = competing.is_empty() || explicit_value;
    let nearer = super::bare_call::receivers_before(ctx, expr, competing);
    let accepts = |property: &super::extension_property::Property<'db>| {
        // A nullable dispatch receiver or value only recovers a call that
        // nothing else takes.
        if (!competing.is_empty() || non_null_dispatch)
            && property
                .dispatch
                .is_some_and(|ty| ty.nullability(ctx.db) == Nullability::Nullable)
        {
            return false;
        }
        if !competing.is_empty() && property.ty.nullability(ctx.db) == Nullability::Nullable {
            return false;
        }
        if !unrestricted
            && !property
                .dispatch
                .is_some_and(|dispatch| nearer.contains(&dispatch))
        {
            return false;
        }
        takes(property.ty, unrestricted)
    };
    // A nullable written receiver recovers only where nothing competes.
    let search = if competing.is_empty() {
        super::extension_property::on_receiver_matching
    } else {
        super::extension_property::taking_receiver
    };
    receivers
        .into_iter()
        .find_map(|receiver| search(ctx, expr, name, receiver, &accepts))
}

/// The `invoke` of the class of `value` that takes the arguments of `call` and
/// that the body can't access.
pub(super) fn inaccessible_invoke<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> Option<(vlie_salsa::TypeId<'db>, u32)> {
    let value = unwrap_callable_type(ctx.db, value);
    if matches!(value.kind(ctx.db), TypeKind::Function { .. }) {
        return None;
    }
    let invokes = member_invokes(ctx, call, value);
    if invokes.is_empty() {
        return None;
    }
    let witnesses = if call.type_args.is_empty() {
        Vec::new()
    } else {
        super::overload::explicit_type_arg_types(
            ctx,
            call.type_args,
            ctx.expr_position(call.expr_id),
        )
    };
    invokes.into_iter().find_map(|(invoke, accessible)| {
        let ResolvedName::Member {
            owner,
            member_index,
        } = invoke.name
        else {
            return None;
        };
        (!accessible
            && takes_callback_shapes(ctx, call, invoke.clone())
            && super::bare_call::takes_arguments_with_witnesses(ctx, call, invoke, &witnesses))
        .then_some((owner, member_index))
    })
}

/// Whether a value of type `value` may have an `invoke` of its own that isn't
/// known: the members of its class, or of one that extends, aren't all known, as
/// those of a compiled class other than a Kotlin builtin.
pub(super) fn may_have_unknown_invoke<'db>(ctx: &InferenceContext<'db>, value: Type<'db>) -> bool {
    let value = unwrap_callable_type(ctx.db, value);
    if matches!(value.kind(ctx.db), TypeKind::Function { .. })
        || crate::kotlin_view::primitive_of(ctx.db, value).is_some()
        || crate::kotlin_view::is_unit(ctx.db, ctx.view, value)
    {
        return false;
    }
    let classes = super::receivers::member_classes(ctx, value);
    classes.is_empty()
        || classes
            .into_iter()
            .any(|class| !super::resolve::member_closure_complete(ctx, class))
}

/// Whether an extension `invoke` in scope takes a value of type `value` and
/// the arguments of `call`.
pub(super) fn invoked_by_extension<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    let invoke = ReceiverCall {
        method_name: ConventionName::Invoke.as_str(),
        ..*call
    };
    !super::extension::call_names(ctx, &invoke, value, ArityFallback::Refused).is_empty()
}

/// Type an applicable extension-property call. A function or member invoke
/// competes at the property's dispatch level; an extension invoke comes
/// after applicable functions. During the literal-receiver walk only the
/// first kind competes, leaving extension invokes to the final call search.
pub(super) fn extension_property_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Option<Type<'db>>,
    competing: &[ResolvedName<'db>],
    allow_extension_invoke: bool,
) -> Option<InferTy<'db>> {
    if matches!(
        competing.first(),
        Some(ResolvedName::Local(_) | ResolvedName::Captured { .. })
    ) {
        return None;
    }
    let written_receiver = matches!(
        &ctx.bwsm.body.exprs[call.expr_id],
        vlie_hir::Expr::Call {
            receiver: Some(_),
            ..
        }
    );
    if written_receiver && receiver.is_none() {
        return None;
    }
    let takes = |value: Type<'db>, unrestricted: bool| {
        if invokes_itself(ctx, call, value) {
            return true;
        }
        if !allow_extension_invoke
            || !unrestricted
            || matches!(
                unwrap_callable_type(ctx.db, value).kind(ctx.db),
                TypeKind::Function { .. }
            )
        {
            return false;
        }
        invoked_by_extension(ctx, call, value)
    };
    let receivers = receiver.map_or_else(
        || super::receivers::implicit_receivers(ctx, call.expr_id),
        |receiver| vec![receiver],
    );
    let property = competing_extension_property(
        ctx,
        call.expr_id,
        call.method_name,
        receivers,
        competing,
        !allow_extension_invoke,
        &takes,
    );
    // An implicit receiver's own property whose value takes the written
    // receiver is a candidate at that receiver's level, before every level
    // farther out.
    if written_receiver
        && let Some(actual) = receiver
        && let Some(result) = nearer_member_value_call(
            ctx,
            call,
            actual,
            competing,
            property.as_ref().and_then(|property| property.dispatch),
        )
    {
        return Some(result);
    }
    let property = property?;
    let result = value_call(ctx, call, property.ty)?;
    property.check_dispatch(ctx, call.expr_id);
    record_property(ctx, call, &property.name);
    Some(result)
}

/// The type of `call`, `receiver.this(...)`, as a call of the function value
/// `this`, which takes `receiver`.
fn this_value_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    if call.method_name != "this" {
        return None;
    }
    let value = super::receivers::kotlin_this(ctx, call.expr_id, None)?.1;
    if !takes_receiver(ctx, &InferTy::Resolved(value), receiver) {
        return None;
    }
    let result = value_call(ctx, call, value)?;
    report_nullable_function(ctx, call, value);
    Some(result)
}

/// The type of `call`, `receiver.f(...)`, as a call of a member property `f`
/// that an implicit receiver has and whose value takes `receiver`:
/// `"a".handler(1)` in `with(holder) { ... }` for `handler: String.(Int) -> R`.
pub(super) fn implicit_member_value_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    if let Some(result) = this_value_call(ctx, call, receiver) {
        return Some(result);
    }
    let (property, ty) = super::receivers::implicit_receivers(ctx, call.expr_id)
        .into_iter()
        .find_map(|holder| {
            own_property(ctx, call.method_name, holder, &|ty| {
                takes_receiver(ctx, &InferTy::Resolved(ty), receiver)
            })
        })?;
    let result = value_call(ctx, call, ty)?;
    record_property(ctx, call, &property);
    Some(result)
}

/// [`implicit_member_value_call`] where the call has other declarations to
/// choose: only a property whose function value applies, at its level in the
/// tower ([`member_value_before`]).
fn nearer_member_value_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    competing: &[ResolvedName<'db>],
    dispatch: Option<Type<'db>>,
) -> Option<InferTy<'db>> {
    let applies = |value: Type<'db>| {
        value.nullability(ctx.db) != Nullability::Nullable
            && receiver_function_params(ctx, value, receiver).is_some_and(|(params, ret)| {
                super::bare_call::takes_arguments(
                    ctx,
                    call,
                    super::call::function_invoke_candidate(ctx, value, params.to_vec(), ret),
                )
            })
    };
    let (property, ty) = member_value_before(
        ctx,
        call.expr_id,
        call.method_name,
        competing,
        dispatch,
        &applies,
    )?;
    let result = value_call(ctx, call, ty)?;
    record_property(ctx, call, &property);
    Some(result)
}

/// The property `name`, with a value `applies` accepts, of an implicit
/// receiver asked before the one that has `competing` as a member, and before
/// the dispatch receiver `dispatch` of an extension property that applies. A
/// local declaration comes before every receiver, and a receiver's member
/// extensions before its property.
pub(super) fn member_value_before<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir::ExprId<'db>,
    name: &str,
    competing: &[ResolvedName<'db>],
    dispatch: Option<Type<'db>>,
    applies: &dyn Fn(Type<'db>) -> bool,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    let owner = match competing.first() {
        Some(ResolvedName::Local(_) | ResolvedName::Captured { .. }) => return None,
        Some(
            ResolvedName::Member { owner, .. }
            | ResolvedName::Extension {
                receiver: owner, ..
            },
        ) => Some(*owner),
        _ => None,
    };
    super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .take_while(|&holder| {
            Some(holder) != dispatch
                && owner.is_none_or(|owner| {
                    super::receivers::class_with_members_of(ctx, holder, owner).is_none()
                })
        })
        .find_map(|holder| own_property(ctx, name, holder, applies))
}

/// Receiver-function properties across the unsuccessful implicit-receiver
/// tower, in resolution order. K2 reduces the failed `invoke` declarations
/// after every level has been visited.
pub(super) fn refused_receiver_function_properties<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir::ExprId<'db>,
    name: &str,
) -> Vec<(ResolvedName<'db>, Type<'db>)> {
    super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .filter_map(|holder| own_property(ctx, name, holder, &|ty| is_receiver_function(ctx, ty)))
        .collect()
}

/// Whether `ty` is a function type with a receiver.
pub(super) fn is_receiver_function<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    matches!(
        unwrap_callable_type(ctx.db, ty).kind(ctx.db),
        TypeKind::Function {
            receiver: Some(_),
            ..
        }
    )
}

/// The instance property `name` of `holder` that the body can access and
/// whose type `applies` accepts. A hidden one is no candidate, and its type
/// isn't read. Nor is one whose implicit type depends on itself, and reading
/// a type that is rejected makes nothing recursive.
fn own_property<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    holder: Type<'db>,
    applies: &dyn Fn(Type<'db>) -> bool,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    let scope = super::resolve::FieldScope::InstanceOnly;
    if super::resolve::kotlin_property_hidden(ctx, holder, name, scope) {
        return None;
    }
    ctx.chosen(|| {
        let (property, ty) = super::receivers::member_property(ctx, holder, name, scope)?;
        if super::property::is_recursive_property(ctx, &property) {
            return None;
        }
        applies(ty).then_some((property, ty))
    })
}

/// The parameters and result of a receiver-function value when its receiver
/// slot accepts `receiver`. The value's own nullability is checked by the
/// invocation path.
pub(super) fn receiver_function_params<'db>(
    ctx: &InferenceContext<'db>,
    value: Type<'db>,
    receiver: Type<'db>,
) -> Option<(&'db [Type<'db>], Type<'db>)> {
    let value = unwrap_callable_type(ctx.db, value);
    let TypeKind::Function {
        receiver: Some(formal),
        params,
        ret,
        ..
    } = value.kind(ctx.db)
    else {
        return None;
    };
    let may_be_null = |ty: Type<'db>| {
        ty.nullability(ctx.db) == Nullability::Nullable
            || crate::kotlin_view::holds_null(ctx.db, ctx.view, ty)
    };
    if may_be_null(receiver) && !may_be_null(*formal) {
        return None;
    }
    let unread = |ty: Type<'db>| ty.has_error(ctx.db) || ty.has_solver_state(ctx.db);
    // The classes of the receiver's bounds, and then its type arguments.
    let accepts = super::extension::receiver_accepts(ctx, *formal, receiver)
        && (unread(receiver)
            || unread(*formal)
            || crate::subtype_checker::SubtypeChecker::with_rigid(
                ctx.db,
                ctx.view,
                super::resolve::rigid_type_param_owners(ctx).clone(),
            )
            .is_assignable(receiver, *formal));
    accepts.then_some((&params[..], *ret))
}

/// Whether `value` can be called as `receiver.value(...)` on a receiver of
/// type `actual`: its type is a function type with a receiver that takes it,
/// which no class can have for a supertype, or isn't known.
pub(super) fn takes_receiver<'db>(
    ctx: &InferenceContext<'db>,
    value: &InferTy<'db>,
    actual: Type<'db>,
) -> bool {
    let InferTy::Resolved(ty) = value else {
        return matches!(value, InferTy::Var(_));
    };
    let mut pending: smallvec::SmallVec<[Type<'db>; 4]> = smallvec::smallvec![*ty];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if visited.len() >= 64 || !visited.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Function {
                receiver: Some(receiver),
                ..
            } if super::extension::receiver_accepts(ctx, *receiver, actual) => return true,
            TypeKind::Alias { expansion, .. } => pending.push(*expansion),
            TypeKind::Flexible { lower, upper } => pending.extend([*lower, *upper]),
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::Error | TypeKind::InferVar { .. } => return true,
            _ => {}
        }
    }
    false
}

/// Invoke the implicit lambda parameter at its lexical level. For a dotted
/// call, the Kotlin specification's "Call with an explicit receiver" rule
/// supplies the written receiver to the function value's receiver slot
/// before mapping the remaining arguments.
/// When no applicable declaration is found, diagnose a refused invocation
/// in the same way as other function values.
pub(super) fn implicit_it_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    it: ImplicitIt<'db>,
    receiver: Option<Type<'db>>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    let Some(actual) = receiver else {
        if fallback == ArityFallback::Allowed {
            return Some(refused_implicit_it_call(ctx, call, it));
        }
        let callee = super::implicit_it::callee_type(ctx, call.expr_id, it)?;
        let result = value_call(ctx, call, callee)?;
        super::implicit_it::note_smart_cast(ctx, call.expr_id, it, callee);
        report_nullable_function(ctx, call, callee);
        return Some(result);
    };
    let callee = super::implicit_it::callee_type(ctx, call.expr_id, it);
    let result = extension_value_call(
        ctx,
        call,
        callee.map(InferTy::Resolved).as_ref(),
        actual,
        fallback,
    )?;
    if let Some(callee) = callee {
        super::implicit_it::note_smart_cast(ctx, call.expr_id, it, callee);
    }
    Some(result)
}

/// The argument selection for a receiver-function value. Its written
/// receiver fits the receiver slot before arguments are mapped.
fn extension_value_selection<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee: Type<'db>,
    receiver: Type<'db>,
) -> Option<KotlinSelection<'db>> {
    let callee = unwrap_callable_type(ctx.db, callee);
    let (params, ret) = receiver_function_params(ctx, callee, receiver)?;
    let mut candidate = super::call::function_invoke_candidate(ctx, callee, params.to_vec(), ret);
    if let TypeKind::Function {
        receiver: formal, ..
    } = callee.kind(ctx.db)
    {
        candidate.extended = *formal;
        candidate.called_on = Some(receiver);
    }
    let witnesses = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    Some(KotlinSelection::of_candidates(
        ctx,
        vec![candidate],
        call.expr_id,
        call.arg_tys,
        call.args,
        &witnesses,
    ))
}

/// The function type as which a value of the type `value` is called on a
/// receiver: for a reference to an extension function, the one it is besides
/// its reflection class, and `value` itself (unwrapped through aliases and
/// flexible bounds) for any other.
pub(super) fn extension_function_of<'db>(
    ctx: &InferenceContext<'db>,
    value: Type<'db>,
) -> Type<'db> {
    let unwrapped = unwrap_callable_type(ctx.db, value);
    let TypeKind::Intersection(parts) = unwrapped.kind(ctx.db) else {
        return unwrapped;
    };
    let nullable = unwrapped.nullability(ctx.db) == Nullability::Nullable;
    parts
        .iter()
        .copied()
        .map(|part| unwrap_callable_type(ctx.db, part))
        .find(|part| {
            matches!(
                part.kind(ctx.db),
                TypeKind::Function {
                    receiver: Some(_),
                    ..
                }
            )
        })
        .map(|part| {
            if nullable && part.nullability(ctx.db) != Nullability::Nullable {
                part.with_top_nullability(ctx.db, Nullability::Nullable)
            } else {
                part
            }
        })
        .unwrap_or(unwrapped)
}

/// Whether a lexical function value is applicable at this extension level.
pub(super) fn extension_value_applies<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee: &InferTy<'db>,
    receiver: Type<'db>,
) -> bool {
    let InferTy::Resolved(callee) = *callee else {
        return false;
    };
    let callee = extension_function_of(ctx, callee);
    callee.nullability(ctx.db) != Nullability::Nullable
        && !super::call::is_infix_call_expr(ctx, call.expr_id)
        && extension_value_selection(ctx, call, callee, receiver)
            .is_some_and(|selection| selection.applicable_candidate().is_some())
}

/// Select or recover through a lexical receiver-function value, whether
/// introduced by a named binding or an implicit lambda parameter. An infix
/// call takes no value, because an `invoke` of a function type isn't `infix`,
/// so it reaches one only in recovery.
pub(super) fn extension_value_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee: Option<&InferTy<'db>>,
    actual: Type<'db>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    let recover = fallback == ArityFallback::Allowed;
    let infix = super::call::is_infix_call_expr(ctx, call.expr_id);
    if infix && !recover {
        return None;
    }
    let callee = match callee {
        Some(InferTy::Resolved(callee)) => extension_function_of(ctx, *callee),
        None | Some(InferTy::Var(_)) => return recover.then(|| ctx.error_ty()),
        _ => return None,
    };
    if matches!(
        callee.kind(ctx.db),
        TypeKind::Error | TypeKind::InferVar { .. }
    ) {
        return recover.then(|| ctx.error_ty());
    }
    let TypeKind::Function {
        receiver: Some(formal),
        params,
        ret,
        ..
    } = callee.kind(ctx.db)
    else {
        return None;
    };
    if callee.nullability(ctx.db) == Nullability::Nullable && !recover {
        return None;
    }
    let Some(selection) = extension_value_selection(ctx, call, callee, actual) else {
        if !recover {
            return None;
        }
        // A selected receiver-function value proves the receiver mismatch
        // even when the ordinary callable tower has no candidate.
        if (actual.nullability(ctx.db) == Nullability::Nullable
            || crate::kotlin_view::holds_null(ctx.db, ctx.view, actual))
            && receiver_function_params(
                ctx,
                callee,
                crate::kotlin_view::non_null(ctx.db, ctx.view, actual),
            )
            .is_some()
        {
            if let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[call.expr_id]
            {
                let ty = InferTy::Resolved(actual);
                if actual.nullability(ctx.db) == Nullability::Nullable {
                    if infix {
                        super::flow::report_unsafe_infix_call(ctx, receiver, &ty);
                    } else {
                        super::flow::report_unsafe_call(ctx, call.expr_id, receiver, &ty);
                    }
                } else if !super::flow::is_java(ctx)
                    && !ctx.safe_call_inner.contains_key(&call.expr_id)
                    && !ctx.expr_range(call.expr_id).is_empty()
                    && !matches!(actual.kind(ctx.db), TypeKind::Never | TypeKind::Error)
                {
                    let display = ctx.type_printer().display_type(actual);
                    let range = ctx.expr_diagnostic_range(receiver);
                    let kind = if infix {
                        vlie_common::DiagnosticKind::KUnsafeInfixCall
                    } else {
                        vlie_common::DiagnosticKind::KUnsafeCall
                    };
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            kind,
                            range,
                            [smol_str::SmolStr::new(&display)],
                        ));
                }
            }
            return Some(InferTy::Resolved(*ret));
        }
        let miss = super::call::receiver_miss(
            ctx,
            call.expr_id,
            call.method_name,
            actual,
            super::call::ReceiverAccess::Call,
        );
        let kind = match &miss {
            super::call::ReceiverMiss::Unresolved => {
                vlie_common::DiagnosticKind::KUnresolvedReferenceWrongReceiver
            }
            other => other.diagnostic(),
        };
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                kind,
                ctx.expr_diagnostic_range(call.expr_id),
                [smol_str::SmolStr::new(call.method_name)],
            ));
        return Some(miss.recovered_result(ctx, call).unwrap_or_else(|| {
            if matches!(miss, super::call::ReceiverMiss::Unresolved) {
                InferTy::Resolved(*ret)
            } else {
                ctx.error_ty()
            }
        }));
    };
    let applicable = selection.applicable_candidate();
    if applicable.is_none() {
        if !recover {
            return None;
        }
        super::kotlin_call::diagnose_kt_call_application(
            ctx,
            call.expr_id,
            call.method_name,
            &selection,
            call.args,
            call.arg_tys,
        );
    } else if infix && callee.nullability(ctx.db) != Nullability::Nullable {
        // The value takes the call in every way but its infix form.
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KUnresolvedReference,
                ctx.expr_diagnostic_range(call.expr_id),
                [smol_str::SmolStr::new(call.method_name)],
            ));
    }
    report_nullable_function(ctx, call, callee);
    if formal.nullability(ctx.db) != Nullability::Nullable {
        super::overload::maybe_emit_platform_coercion(
            ctx,
            call.expr_id,
            &InferTy::Resolved(actual),
        );
    }
    Some(match applicable {
        Some(function) => super::call::type_value_call(ctx, call, function),
        None => {
            settle_function_value_args(ctx, call.expr_id, call.args, None, params);
            InferTy::Resolved(*ret)
        }
    })
}

/// The type of `call`, `it(..)`, which neither the implicit lambda parameter
/// `it` nor a function of the name takes. A function still gives its result.
fn refused_implicit_it_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    it: ImplicitIt<'db>,
) -> InferTy<'db> {
    let Some(ty) = super::implicit_it::callee_type(ctx, call.expr_id, it) else {
        return ctx.error_ty();
    };
    super::implicit_it::note_smart_cast(ctx, call.expr_id, it, ty);
    let unwrapped = unwrap_callable_type(ctx.db, ty);
    if let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = unwrapped.kind(ctx.db)
    {
        report_nullable_function(ctx, call, ty);
        diagnose_function_value_arity(ctx, call, unwrapped);
        settle_function_value_args(ctx, call.expr_id, call.args, *receiver, params);
        return InferTy::Resolved(*ret);
    }
    let callee = InferTy::Resolved(ty);
    super::call::report_refused_value(ctx, call, &callee);
    ctx.error_ty()
}

/// K12006: `call` calls a value of the type `callee`, a function type that
/// may be null.
pub(super) fn report_nullable_function<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee: Type<'db>,
) {
    if callee.has_error(ctx.db) {
        return;
    }
    let unwrapped = unwrap_callable_type(ctx.db, callee);
    if !matches!(unwrapped.kind(ctx.db), TypeKind::Function { .. })
        || unwrapped.nullability(ctx.db) != Nullability::Nullable
    {
        return;
    }
    let display = ctx.type_printer().display_type(callee);
    let range = ctx.expr_diagnostic_range(call.expr_id);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KUnsafeImplicitInvokeCall,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}

/// The call names the property, not the `invoke` it reaches.
fn record_property<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    property: &ResolvedName<'db>,
) {
    if let ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    } = *property
    {
        ctx.in_progress
            .call_resolutions
            .insert(call.expr_id, Some((owner, member_index)));
    }
}

/// Invoke a member property whose smart-cast stability was evaluated by
/// [`super::resolve::member_callee_cast`]. When the property is unstable, the
/// deferred diagnostic is committed only if the invocation applies on the
/// narrowed type and not on the declared type (and no nullable-receiver
/// `invoke` extension answers the declared type).
pub(super) fn invoke_member_callee<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    cast: super::resolve::CalleeCast<'db>,
) -> Option<InferTy<'db>> {
    let Some(report) = cast.unstable_report else {
        return value_call(ctx, call, cast.ty);
    };
    if cast.declared.nullability(ctx.db) != Nullability::Nullable
        && let Some(result) = value_call(ctx, call, cast.declared)
    {
        return Some(result);
    }
    if cast.declared.nullability(ctx.db) == Nullability::Nullable
        && invoked_by_extension(ctx, call, cast.declared)
    {
        let invoke = ReceiverCall {
            method_name: ConventionName::Invoke.as_str(),
            ..*call
        };
        if let Some((function, result)) =
            super::extension::type_extension_call(ctx, &invoke, cast.declared, false)
        {
            if !super::flow::is_java(ctx) {
                let args: Vec<Type<'db>> = call
                    .arg_tys
                    .iter()
                    .map(|arg| super::overload::arg_type(ctx, arg))
                    .collect();
                super::convention::check_invoke_modifier(ctx, call.expr_id, cast.declared, &args);
            }
            if let ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } = function
            {
                ctx.invoked_operators
                    .insert(call.expr_id, (owner, member_index));
            }
            return Some(result);
        }
    }
    if cast.ty.nullability(ctx.db) == Nullability::Nullable {
        return None;
    }
    let result = value_call(ctx, call, cast.ty)?;
    ctx.in_progress.diagnostics.push(report);
    Some(result)
}

/// The ways the call `call` can call a value of the function type `value`,
/// each as a candidate: `T.(P) -> R` takes its receiver as the first argument
/// and, where an implicit receiver is a `T`, from there. A call that writes
/// `invoke` calls the member of that name every function type has.
pub(super) fn function_invocations<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    value: Type<'db>,
) -> Vec<Candidate<'db>> {
    let value = unwrap_callable_type(ctx.db, value);
    let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = value.kind(ctx.db)
    else {
        return Vec::new();
    };
    let class = vlie_def::kotlin_builtin_type_id_in_view(ctx.db, ctx.view, "Function").map_or_else(
        || ResolvedName::Package(vlie_def::PackageName(Box::default())),
        ResolvedName::Type,
    );
    let invoke = |params: Vec<Type<'db>>| Candidate {
        dispatch: None,
        extended: None,
        name: class.clone(),
        method_name: smol_str::SmolStr::new_static(ConventionName::Invoke.as_str()),
        type_params: None,
        params,
        kotlin_mapping: None,
        result: CandidateResult::declared(*ret),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: TypeArgFit::Fits,
        called_on: Some(value),
    };
    let Some(receiver) = receiver else {
        return vec![invoke(params.to_vec())];
    };
    let written = std::iter::once(*receiver).chain(params.iter().copied());
    let mut invocations = vec![invoke(written.collect())];
    if let Some(actual) = super::receivers::implicit_receivers(ctx, call)
        .into_iter()
        .find(|&actual| super::extension::receiver_accepts(ctx, *receiver, actual))
    {
        let mut implicit = invoke(params.to_vec());
        implicit.extended = Some(*receiver);
        implicit.called_on = Some(actual);
        invocations.push(implicit);
    }
    invocations
}

/// Diagnose a function value's rejected arity once applicable callable and
/// extension candidates have been exhausted. Its receiver may be supplied by
/// the written arguments or an implicit receiver, as for successful calls.
pub(super) fn diagnose_function_value_arity<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    if ctx.in_progress.reported_calls.contains(&call.expr_id) {
        return false;
    }
    let invocations = function_invocations(ctx, call.expr_id, value);
    if invocations.is_empty()
        || invocations
            .iter()
            .any(|candidate| candidate.takes_arity(call.args.len()))
    {
        return false;
    }
    let selection = KotlinSelection::of_candidates(
        ctx,
        invocations,
        call.expr_id,
        call.arg_tys,
        call.args,
        &[],
    );
    super::kotlin_call::diagnose_kt_call_application(
        ctx,
        call.expr_id,
        call.method_name,
        &selection,
        call.args,
        call.arg_tys,
    )
}

/// The type of calling a value of type `value` with the arguments of `call`.
/// `None` when it takes no such arguments.
pub(super) fn value_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> Option<InferTy<'db>> {
    // With the receiver among its arguments, the call is one of the
    // reflection class.
    let extension = extension_function_of(ctx, value);
    let value = match extension.kind(ctx.db) {
        TypeKind::Function { params, .. } if params.len() == call.args.len() => extension,
        _ => unwrap_callable_type(ctx.db, value),
    };
    if let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = value.kind(ctx.db)
    {
        let invocations = function_invocations(ctx, call.expr_id, value);
        let witnesses = if call.type_args.is_empty() {
            Vec::new()
        } else {
            super::overload::explicit_type_arg_types(
                ctx,
                call.type_args,
                ctx.expr_position(call.expr_id),
            )
        };
        let taken = invocations.into_iter().find(|invoke| {
            super::bare_call::takes_arguments_with_witnesses(ctx, call, invoke.clone(), &witnesses)
        });
        if let Some(invoke) = taken {
            return Some(super::call::type_value_call(ctx, call, &invoke));
        }
        // The only function of the value still gives its result where the
        // number of arguments is right.
        let count = call.args.len();
        if call.pass == Pass::Final
            && (count == params.len() || (receiver.is_some() && count == params.len() + 1))
        {
            settle_function_value_args(ctx, call.expr_id, call.args, *receiver, params);
            return Some(InferTy::Resolved(*ret));
        }
        return None;
    }
    let invoke = ReceiverCall {
        method_name: ConventionName::Invoke.as_str(),
        ..*call
    };
    let named = ctx.in_progress.call_resolutions.get(call.expr_id).copied();
    let result = operator_call(ctx, &invoke, value);
    if result.is_some() {
        if !super::flow::is_java(ctx) {
            let args: Vec<Type<'db>> = call
                .arg_tys
                .iter()
                .map(|arg| super::overload::arg_type(ctx, arg))
                .collect();
            super::convention::check_invoke_modifier(ctx, call.expr_id, value, &args);
        }
        // The callee's name is the value's, whose declaration it keeps.
        let invoked = ctx.in_progress.call_resolutions.get(call.expr_id).copied();
        ctx.in_progress
            .call_resolutions
            .insert(call.expr_id, named.flatten());
        if let Some(operator) = invoked.flatten() {
            ctx.invoked_operators.insert(call.expr_id, operator);
        }
    }
    result
}

/// Settle pending unstable smart-cast arguments passed to a Kotlin function
/// value (`f(x)` where `f: (T) -> R` or `R.(T) -> U`) against each parameter's
/// resolved type. The value doesn't take the arguments as a whole, so no
/// selected function settles them.
pub(super) fn settle_function_value_args<'db>(
    ctx: &mut InferenceContext<'db>,
    call_expr: vlie_hir::ExprId<'db>,
    args: &[vlie_hir::ExprId<'db>],
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
) {
    if super::flow::is_java(ctx) {
        return;
    }
    let receiver_written = receiver.is_some() && args.len() == params.len() + 1;
    if ctx.record_lowering_facts {
        let mut pairs = Vec::with_capacity(args.len());
        if receiver_written && let (Some(&arg), Some(recv_ty)) = (args.first(), receiver) {
            pairs.push((arg, recv_ty));
        }
        for (&arg, &param_ty) in args
            .iter()
            .skip(usize::from(receiver_written))
            .zip(params.iter())
        {
            pairs.push((arg, param_ty));
        }
        ctx.call_arg_targets.insert(call_expr, pairs);
    }
    if ctx.in_progress.unstable_smartcasts.is_empty()
        && ctx.in_progress.pending_local_smartcasts.is_empty()
    {
        return;
    }
    if receiver_written && let (Some(&arg), Some(recv_ty)) = (args.first(), receiver) {
        super::unstable_smartcast::settle_for_target(ctx, arg, recv_ty);
    }
    for (&arg, &param_ty) in args
        .iter()
        .skip(usize::from(receiver_written))
        .zip(params.iter())
    {
        super::unstable_smartcast::settle_for_target(ctx, arg, param_ty);
    }
}

/// The type of the Kotlin call `call` on a value of type `receiver`, which
/// it is resolved to: the member that takes the arguments, or else the
/// extension in scope that does. `None` when no function takes them.
pub(super) fn operator_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    for class in super::receivers::member_classes(ctx, receiver) {
        if let Some(lookup) = SelectionLookup::at_site(ctx, call, class)
            && let Some(result) = type_receiver_call(ctx, &lookup, ArityFallback::Refused)
        {
            return Some(result);
        }
    }
    let (function, result) = super::extension::type_extension_call(ctx, call, receiver, false)?;
    super::call::record_call_resolution(ctx, call.expr_id, &function);
    Some(result)
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    #[test]
    fn nullable_function_type_with_error_never_prints_error_in_unsafe_invoke() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "fun caller(f: ((Missing) -> Unit)?) {
                 f()
             }",
        );
        db.seal_workspace();
        let diags = crate::type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KUnsafeImplicitInvokeCall),
            "nullable function type containing unresolved type must not emit K12006 with <error>: {diags:?}"
        );
    }

    #[test]
    fn typealias_receiver_function_value_works_on_receiver_and_bare_call() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "class A
             typealias Action = A.() -> A
             fun receiverCall(a: A, action: Action): A = a.action()
             fun bareCall(a: A, action: Action): A = action(a)
             fun A.implicitReceiver(action: Action): A = action()",
        );
        db.seal_workspace();
        let diags = crate::type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "typealias receiver-function value should resolve on receiver and bare calls: {diags:?}"
        );
    }

    #[test]
    fn nullable_bounded_type_param_receiver_function_value_reports_unsafe_call() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "class A
             fun <T : A?> bounded(x: T, f: A.() -> Unit) {
                 x.f()
             }
             fun <T> unbounded(x: T, f: Any.() -> Unit) {
                 x.f()
             }",
        );
        db.seal_workspace();
        let diags = crate::type_diagnostics(db.db(), sf);
        let unsafe_calls: Vec<_> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KUnsafeCall)
            .collect();
        assert_eq!(
            unsafe_calls.len(),
            2,
            "expected K12004 for both nullable-bounded <T : A?> and unbounded <T> receiver-function values: {diags:?}"
        );
    }
}
