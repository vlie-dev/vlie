// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `bare_call` in `vlie-infer-flow`.

use vlie_types::{InferTy, TypeKind};

use vlie_infer_ctx::context::InferenceContext;

use vlie_infer_java_call::receivers_tower::ScopedReceiver;
use vlie_infer_java_func::call::ReceiverCall;
use vlie_infer_kt_call::kotlin_call_priority::has_low_priority;
use vlie_infer_kt_call::narrow_places::CalledOn;
use vlie_infer_kt_lookup::receivers::Reached;
use vlie_infer_resolve::kotlin_call::ArityFallback;

/// Declarations of one name in one layer.
use vlie_infer_kt_call::bare_call::declarations;
use vlie_infer_kt_call::bare_call::in_call_scope;
use vlie_infer_kt_call::bare_call::literal_receivers;
use vlie_infer_kt_conventions::bare_call::any_takes_arguments;
use vlie_infer_kt_conventions::bare_call::is_applicable;
use vlie_infer_kt_dispatch::bare_call::has_low_priority_callee;

/// [`on_literal_receiver`] among `receivers`, the first that answers.
pub fn first_literal_receiver<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receivers: &[ScopedReceiver<'db>],
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    for receiver in receivers {
        if let Some(result) = on_receivers::<Walk>(ctx, call, vec![*receiver], fallback) {
            return Some(result);
        }
        if fallback != ArityFallback::Allowed {
            let names = vlie_infer_kt_conventions::extension::call_names::<Walk>(
                ctx,
                call,
                receiver.ty,
                fallback,
            );
            let competing = declarations(&names);
            if let Some(result) = crate::invoke::extension_property_call::<Walk>(
                ctx,
                call,
                Some(receiver.ty),
                &competing,
                false,
            ) {
                return Some(result);
            }
            if !names.is_empty()
                && let Some((name, result)) =
                    vlie_infer_kt_conventions::extension::type_extension_call::<Walk>(
                        ctx,
                        call,
                        receiver.ty,
                        true,
                    )
            {
                vlie_infer_solve::call::record_call_resolution(ctx, call.expr_id, &name);
                vlie_infer_java_func::call::record_dispatch_receiver(
                    ctx,
                    call.expr_id,
                    &name,
                    None,
                );
                return Some(result);
            }
        }
    }
    None
}

/// The type of `call` as a call of a member of a function literal's
/// receiver ([`literal_receivers`]). `fallback` says whether a member
/// that doesn't take the arguments answers.
pub fn on_literal_receiver<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    let takes = |name: &Reached<'db>| is_applicable::<Walk>(ctx, call, name);
    let receivers = literal_receivers(ctx, call.expr_id, call.method_name, &takes);
    if receivers.is_empty() {
        return None;
    }
    if fallback == ArityFallback::Refused {
        if let Some(result) =
            first_literal_receiver::<Walk>(ctx, call, &receivers, ArityFallback::OrdinaryOnly)
        {
            return Some(result);
        }
        if !has_low_priority_callee(ctx, call.expr_id, call.method_name, &receivers) {
            return None;
        }
        let ordinary = |name: &Reached<'db>| {
            is_applicable::<Walk>(ctx, call, name) && !has_low_priority(ctx, name)
        };
        if !in_call_scope(ctx, call, &ordinary).is_empty() {
            return None;
        }
    }
    first_literal_receiver::<Walk>(ctx, call, &receivers, fallback)
}

/// The type of `call` as a call of a member of the first of `receivers` that
/// has one.
pub fn on_receivers<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receivers: Vec<ScopedReceiver<'db>>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    for receiver in receivers {
        let classes = vlie_infer_java_func::receivers::member_classes(ctx, receiver.ty);
        if let Some((site, result)) = crate::call::kotlin_call_on_classes::<Walk, _>(
            ctx,
            call,
            classes.iter().copied(),
            fallback,
        ) {
            return Some(crate::call::finish_receiver_call::<Walk>(
                ctx, call, site, result,
            ));
        }
        for class in classes {
            if let Some(result) = crate::invoke::member_property_call::<Walk>(
                ctx,
                call,
                class,
                CalledOn::Implicit(receiver.id),
            ) {
                return Some(result);
            }
            if fallback != ArityFallback::Allowed
                && let TypeKind::Applied { base, .. } = class.kind(ctx.db)
                && let Some(nested) = vlie_ty_hierarchy::supertypes::nested_type_in(
                    ctx.db,
                    ctx.view,
                    *base,
                    call.method_name,
                )
                && vlie_infer_resolve::call::is_kotlin_inner_class(ctx, nested)
            {
                let outer = vlie_infer_ctx::context::enclosing_type_of(
                    ctx.db,
                    ctx.view,
                    nested,
                    Some(class),
                    None,
                );
                let ctors = vlie_infer_kt_call::call::kotlin_constructors(ctx, nested, outer);
                if any_takes_arguments::<Walk>(ctx, call, ctors) {
                    return Some(crate::call::infer_constructor_call::<Walk>(
                        ctx, call, nested, None,
                    ));
                }
            }
        }
    }
    None
}
