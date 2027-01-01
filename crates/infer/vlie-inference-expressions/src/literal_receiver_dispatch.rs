// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Selects the receiver type for operator calls on integer literals.

use vlie_type_model::{InferTy, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_candidate_mapping::kotlin_call_priority::has_low_priority;
use vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_inference_receiver_lookup::lexical_receiver_tower::ScopedReceiver;

use vlie_inference_call_completion::bare_call_applicability::any_takes_arguments;
use vlie_inference_call_completion::bare_call_applicability::is_applicable;
use vlie_inference_candidate_mapping::bare_candidate_mapping::has_low_priority_callee;
/// Declarations of one name in one layer.
use vlie_inference_candidate_preparation::bare_call_receiver_selection::declarations;
use vlie_inference_candidate_preparation::bare_call_receiver_selection::in_call_scope;
use vlie_inference_candidate_preparation::bare_call_receiver_selection::literal_receivers;

/// [`on_literal_receiver`] among `receivers`, the first that answers.
pub fn first_literal_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
            let names = vlie_inference_call_completion::extension_applicability::call_names::<Walk>(
                ctx,
                call,
                receiver.ty,
                fallback,
            );
            let competing = declarations(&names);
            if let Some(result) = crate::property_call_dispatch::extension_property_call::<Walk>(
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
                    vlie_inference_call_completion::extension_applicability::type_extension_call::<
                        Walk,
                    >(ctx, call, receiver.ty, true)
            {
                vlie_inference_type_attribution::invocation_types::record_call_resolution(
                    ctx,
                    call.expr_id,
                    &name,
                );
                vlie_inference_receiver_constraints::receiver_call_constraints::record_dispatch_receiver(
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
pub fn on_literal_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
pub fn on_receivers<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receivers: Vec<ScopedReceiver<'db>>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    for receiver in receivers {
        let classes =
            vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver.ty);
        if let Some((site, result)) = crate::invocation_attribution::kotlin_call_on_classes::<Walk, _>(
            ctx,
            call,
            classes.iter().copied(),
            fallback,
        ) {
            return Some(crate::invocation_attribution::finish_receiver_call::<Walk>(
                ctx, call, site, result,
            ));
        }
        for class in classes {
            if let Some(result) = crate::property_call_dispatch::member_property_call::<Walk>(
                ctx,
                call,
                class,
                CalledOn::Implicit(receiver.id),
            ) {
                return Some(result);
            }
            if fallback != ArityFallback::Allowed
                && let TypeKind::Applied { base, .. } = class.kind(ctx.db)
                && let Some(nested) = vlie_type_hierarchy::supertypes::nested_type_in(
                    ctx.db,
                    ctx.view,
                    *base,
                    call.method_name,
                )
                && vlie_inference_receiver_lookup::call_site::is_kotlin_inner_class(ctx, nested)
            {
                let outer = vlie_inference_context::context::enclosing_type_of(
                    ctx.db,
                    ctx.view,
                    nested,
                    Some(class),
                    None,
                );
                let ctors = vlie_inference_candidate_preparation::candidate_preparation::kotlin_constructors(ctx, nested, outer);
                if any_takes_arguments::<Walk>(ctx, call, ctors) {
                    return Some(
                        crate::invocation_attribution::infer_constructor_call::<Walk>(
                            ctx, call, nested, None,
                        ),
                    );
                }
            }
        }
    }
    None
}
