// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks callable values for nullability and missing invoke members.

use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;

/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.
use vlie_inference_receiver_lookup::callable_type::unwrap_callable_type;

/// Whether a value of type `value` may have an `invoke` of its own that isn't
/// known: the members of its class, or of one that extends, aren't all known, as
/// those of a compiled class other than a Kotlin builtin.
pub fn may_have_unknown_invoke<'db>(ctx: &InferenceContext<'db>, value: Type<'db>) -> bool {
    let value = unwrap_callable_type(ctx.db, value);
    if matches!(value.kind(ctx.db), TypeKind::Function { .. })
        || vlie_type_views::kotlin_view::primitive_of(ctx.db, value).is_some()
        || vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, value)
    {
        return false;
    }
    let classes = vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, value);
    classes.is_empty()
        || classes.into_iter().any(|class| {
            !vlie_inference_receiver_lookup::visible_type_closure::member_closure_complete(
                ctx, class,
            )
        })
}

/// The call names the property, not the `invoke` it reaches.
pub fn record_property<'db>(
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

/// K12006: `call` calls a value of the type `callee`, a function type that
/// may be null.
pub fn report_nullable_function<'db>(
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
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KUnsafeImplicitInvokeCall,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}
