// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin calls of a value: `f(x)` where `f` is a property or a local whose
//! type is a function type or has an `invoke` operator, its own or an
//! extension's (SPC-0600).

use vlie_hir::ExprId;
use vlie_resolve::{ConventionName, ResolvedName};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::refinements::NarrowTarget;

use super::call::{ReceiverCall, SelectionLookup};
use super::kotlin_call::{ArityFallback, type_receiver_call};

/// The type of `call` as a call of a property `receiver` has: a member
/// property's value invoked with the call's arguments. `None` when the
/// receiver has no such property that the call can access, or its value
/// doesn't take them.
pub(super) fn member_property_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    // An extension in scope answers before a member the call can't reach.
    if super::resolve::kotlin_property_hidden(ctx, receiver, call.method_name) {
        return None;
    }
    let (property, mut ty) = super::receivers::member_property(ctx, receiver, call.method_name)?;
    if let ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    } = property
    {
        ty = super::resolve::member_callee_cast(ctx, call.expr_id, owner, member_index, ty);
    }
    let result = value_call(ctx, call, ty)?;
    record_property(ctx, call, &property);
    Some(result)
}

/// The type of `call` as a call of an extension property of `receiver`, or
/// without one, of the innermost implicit receiver that has it.
pub(super) fn extension_property_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Option<Type<'db>>,
) -> Option<InferTy<'db>> {
    let (property, ty) = match receiver {
        Some(receiver) => {
            super::extension_property::on_receiver(ctx, call.expr_id, call.method_name, receiver)
        }
        None => {
            super::extension_property::on_implicit_receiver(ctx, call.expr_id, call.method_name)
        }
    }?;
    let result = value_call(ctx, call, ty)?;
    record_property(ctx, call, &property);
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
    let (property, ty) = super::receivers::implicit_receivers(ctx, call.expr_id)
        .into_iter()
        .filter_map(|holder| super::receivers::member_property(ctx, holder, call.method_name))
        .find(|(_, ty)| takes_receiver(ctx, &InferTy::Resolved(*ty), receiver))?;
    let result = value_call(ctx, call, ty)?;
    record_property(ctx, call, &property);
    Some(result)
}

/// Whether `value` can be called as `receiver.value(...)` on a receiver of
/// type `actual`: its type is a function type with a receiver that takes it,
/// which no class can have for a supertype, or isn't known.
pub(super) fn takes_receiver<'db>(
    ctx: &InferenceContext<'db>,
    value: &InferTy<'db>,
    actual: Type<'db>,
) -> bool {
    match value {
        InferTy::Resolved(ty) => match ty.kind(ctx.db) {
            TypeKind::Function { receiver, .. } => receiver
                .is_some_and(|receiver| super::extension::receiver_accepts(ctx, receiver, actual)),
            TypeKind::Applied { .. } => !super::resolve::member_closure_complete(ctx, *ty),
            _ => true,
        },
        InferTy::Var(_) => true,
        _ => false,
    }
}

/// The type of `it()`, a call of the implicit lambda parameter of type
/// `declared`, whose smart casts the lambda's first `it`, `first`, keys.
pub(super) fn implicit_it_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    first: ExprId<'db>,
    declared: Type<'db>,
) -> InferTy<'db> {
    let ty = ctx.callee_type(call.expr_id, &NarrowTarget::ImplicitIt(first), declared);
    super::resolve::note_smart_cast(ctx, call.expr_id, declared, ty);
    if let TypeKind::Function { ret, .. } = ty.kind(ctx.db) {
        if ty.nullability(ctx.db) == Nullability::Nullable {
            let display = ctx.type_printer().display_type(ty);
            let range = ctx.expr_diagnostic_range(call.expr_id);
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KUnsafeImplicitInvokeCall,
                    range,
                    [smol_str::SmolStr::new(&display)],
                ));
        }
        return InferTy::Resolved(*ret);
    }
    if let Some(result) = value_call(ctx, call, ty) {
        return result;
    }
    let callee = InferTy::Resolved(ty);
    if super::call::value_not_invokable(ctx, call.expr_id, &callee) {
        super::call::report_function_expected(ctx, call.expr_id, call.method_name, &callee);
    }
    ctx.error_ty()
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

/// The type of calling a value of type `value` with the arguments of `call`.
/// `None` when it takes no such arguments.
pub(super) fn value_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> Option<InferTy<'db>> {
    if let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = value.kind(ctx.db)
    {
        let count = call.args.len();
        return (count == params.len() || (receiver.is_some() && count == params.len() + 1))
            .then_some(InferTy::Resolved(*ret));
    }
    let invoke = ReceiverCall {
        method_name: ConventionName::Invoke.as_str(),
        ..*call
    };
    let named = ctx.in_progress.call_resolutions.get(call.expr_id).copied();
    let result = operator_call(ctx, &invoke, value);
    if result.is_some() {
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
