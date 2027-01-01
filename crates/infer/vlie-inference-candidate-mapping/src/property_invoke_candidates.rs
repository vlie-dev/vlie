// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collects callable property values competing at an invocation site.

use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_type_model::{Nullability, Type};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::Candidate;
use vlie_inference_context::state::JavaProperty;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;

/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.
use vlie_inference_type_attribution::function_value_shapes::is_receiver_function;

/// The property the callee of `call` names that a Java getter the call can
/// access gives `receiver`.
pub fn accessible_property<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<JavaProperty<'db>> {
    vlie_inference_candidate_preparation::java_property_lookup::find(
        ctx,
        call.expr_id,
        receiver,
        call.method_name,
        Getters::Accessible,
    )
}

/// The extension property that answers the call `expr` of `name`, of the
/// first of `receivers` that has one. Its value must pass `takes`, which
/// also learns whether no extension function competes, and its level must
/// come before `competing`. A local declaration comes before every
/// property. `non_null_dispatch` rejects a nullable dispatch receiver even
/// where nothing competes, as the walk of a function literal's receivers
/// does.
pub fn competing_extension_property<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    name: &str,
    receivers: Vec<Type<'db>>,
    competing: &[ResolvedName<'db>],
    non_null_dispatch: bool,
    takes: &dyn Fn(Type<'db>, bool) -> bool,
) -> Option<vlie_inference_overload_applicability::source_extension_property::Property<'db>> {
    if matches!(
        competing.first(),
        Some(ResolvedName::Local(_) | ResolvedName::Captured { .. })
    ) {
        return None;
    }
    let written_receiver = matches!(
        &ctx.bwsm.body.exprs[expr],
        vlie_hir_queries::Expr::Call {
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
                    if vlie_inference_type_attribution::member_type_projection::member_is_value(ctx, owner, member_index)
            )
        });
    let unrestricted = competing.is_empty() || explicit_value;
    let nearer = vlie_inference_member_attribution::bare_call_receiver_scope::receivers_before(
        ctx, expr, competing,
    );
    let accepts =
        |property: &vlie_inference_overload_applicability::source_extension_property::Property<
            'db,
        >| {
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
        crate::extension_property_receiver_fit::on_receiver_matching::<Walk>
    } else {
        crate::extension_property_receiver_fit::taking_receiver::<Walk>
    };
    receivers
        .into_iter()
        .find_map(|receiver| search(ctx, expr, name, receiver, &accepts))
}

/// The `invoke` operators the class of `value` has, each with whether the body
/// can access it.
pub fn member_invokes<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> Vec<(Candidate<'db>, bool)> {
    vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, value)
        .into_iter()
        .filter_map(|class| SelectionLookup::at_site(ctx, call, class))
        .flat_map(|lookup| {
            vlie_inference_candidate_preparation::kotlin_receiver_members::receiver_members(
                ctx,
                lookup.tid,
                &lookup.receiver_args,
                lookup.written,
                &lookup.supers,
                ConventionName::Invoke.as_str(),
            )
            .into_iter()
            .map(move |member| {
                let accessible = vlie_inference_member_attribution::member_access_and_type_resolution::reaches_candidate(
                    ctx,
                    lookup.tid,
                    &member.candidate,
                );
                (member.candidate, accessible)
            })
        })
        .collect()
}

/// The property `name`, with a value `applies` accepts, of an implicit
/// receiver asked before the one that has `competing` as a member, and before
/// the dispatch receiver `dispatch` of an extension property that applies. A
/// local declaration comes before every receiver, and a receiver's member
/// extensions before its property.
pub fn member_value_before<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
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
    vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
        .into_iter()
        .take_while(|&holder| {
            Some(holder) != dispatch
                && owner.is_none_or(|owner| {
                    vlie_inference_receiver_lookup::receiver_scope::class_with_members_of(
                        ctx, holder, owner,
                    )
                    .is_none()
                })
        })
        .find_map(|holder| own_property(ctx, name, holder, applies))
}

/// The instance property `name` of `holder` that the body can access and
/// whose type `applies` accepts. A hidden one is no candidate, and its type
/// isn't read. Nor is one whose implicit type depends on itself, and reading
/// a type that is rejected makes nothing recursive.
pub fn own_property<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    holder: Type<'db>,
    applies: &dyn Fn(Type<'db>) -> bool,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    let scope = vlie_declaration_types::FieldScope::InstanceOnly;
    if vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_property_hidden(
        ctx, holder, name, scope,
    ) {
        return None;
    }
    ctx.chosen(|| {
        let (property, ty) =
            crate::extension_member_lookup::member_property(ctx, holder, name, scope)?;
        if vlie_inference_member_attribution::property_cycles::is_recursive_property(ctx, &property)
        {
            return None;
        }
        applies(ty).then_some((property, ty))
    })
}

/// Receiver-function properties across the unsuccessful implicit-receiver
/// tower, in resolution order. K2 reduces the failed `invoke` declarations
/// after every level has been visited.
pub fn refused_receiver_function_properties<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    name: &str,
) -> Vec<(ResolvedName<'db>, Type<'db>)> {
    vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
        .into_iter()
        .filter_map(|holder| own_property(ctx, name, holder, &|ty| is_receiver_function(ctx, ty)))
        .collect()
}

/// Whether the parameters of `candidate` can take the lambdas and references
/// among the arguments of `call`, which hold before their types are known.
pub fn takes_callback_shapes<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    candidate: Candidate<'db>,
) -> bool {
    crate::lambda_candidate_mapping::map_kotlin_candidate(ctx, call.expr_id, call.args, candidate)
        .is_some_and(|candidate| {
            vlie_inference_callback_attribution::method_reference_attribution::potentially_applicable(ctx, &candidate, call.args)
        })
}
