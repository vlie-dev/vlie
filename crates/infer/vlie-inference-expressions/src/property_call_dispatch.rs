// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property call dispatch.

use vlie_inference_candidate_mapping_kotlin::java_property_lookup::JavaPropertyOps as _;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::JavaProperty;
use vlie_inference_functional::receiver_call_constraints::ReceiverCall;

use vlie_inference_call_completion_kotlin::function_value_dispatch::invoked_by_extension;
use vlie_inference_call_completion_kotlin::function_value_dispatch::invoked_by_scoped_extension;
use vlie_inference_call_completion_kotlin::function_value_dispatch::invokes_itself;
use vlie_inference_call_completion_kotlin::function_value_dispatch::value_call;
use vlie_inference_candidate_mapping_kotlin::property_invoke_candidates::accessible_property;
use vlie_inference_candidate_mapping_kotlin::property_invoke_candidates::competing_extension_property;
use vlie_inference_candidate_mapping_kotlin::property_invoke_candidates::member_value_before;
use vlie_inference_candidate_mapping_kotlin::property_invoke_candidates::own_property;
use vlie_inference_functional::function_value_checks::record_property;
use vlie_inference_functional::function_value_checks::report_nullable_function;
/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.
use vlie_inference_invocation_java::function_receiver_calls::receiver_function_params;
use vlie_inference_invocation_java::function_receiver_calls::takes_receiver;
use vlie_inference_receiver_lookup::callable_type::unwrap_callable_type;

/// The type of the bare `call` as a call of the value of the property a Java
/// getter gives an implicit receiver, where that comes before `callees`, the
/// functions of the name. A value that is a function, or whose class has an
/// `invoke` that takes the arguments, comes before a function declared
/// further out than the receiver.
/// One only an extension `invoke` calls comes after every function that takes
/// the arguments.
pub fn bare_java_property_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callees: &vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::Callees<'db>,
) -> Option<InferTy<'db>> {
    let taken = callees.applicable && !callees.names.is_empty();
    let receivers = if taken {
        vlie_inference_invocation_java::bare_call_receiver_scope::receivers_before(
            ctx,
            call.expr_id,
            &vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::declarations(
                &callees.names,
            ),
        )
    } else {
        vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, call.expr_id)
    };
    receivers.into_iter().find_map(|receiver| {
        let property = accessible_property(ctx, call, receiver)?;
        if taken && !invokes_itself::<Walk>(ctx, call, property.ty(ctx)) {
            return None;
        }
        property_value_call::<Walk>(ctx, call, &property)
    })
}

/// A member property's top-level extension invoke is selected after the
/// ordinary callable levels, just as a lexical value's extension invoke is.
pub fn deferred_member_property_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
) -> Option<InferTy<'db>> {
    for receiver in
        vlie_inference_receiver_lookup::lexical_receiver_tower::lexical_receivers(ctx, call.expr_id)
    {
        for class in
            vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver.ty)
        {
            if let Some(result) = member_property_call_matching::<Walk>(
                ctx,
                call,
                class,
                vlie_inference_candidate_mapping_kotlin::narrow_places::CalledOn::Implicit(
                    receiver.id,
                ),
                &|ctx, value| has_deferred_invoke::<Walk>(ctx, call, value),
            ) {
                return Some(result);
            }
        }
    }
    None
}

/// Type an applicable extension-property call. A function or member invoke
/// competes at the property's dispatch level; an extension invoke comes
/// after applicable functions. During the literal-receiver walk only the
/// first kind competes, leaving extension invokes to the final call search.
pub fn extension_property_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        vlie_hir_queries::Expr::Call {
            receiver: Some(_),
            ..
        }
    );
    if written_receiver && receiver.is_none() {
        return None;
    }
    let takes = |value: Type<'db>, unrestricted: bool| {
        if invokes_itself::<Walk>(ctx, call, value) {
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
        invoked_by_extension::<Walk>(ctx, call, value)
    };
    let receivers = receiver.map_or_else(
        || vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, call.expr_id),
        |receiver| vec![receiver],
    );
    let property = competing_extension_property::<Walk>(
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
        && let Some(result) = nearer_member_value_call::<Walk>(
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
    let result = value_call::<Walk>(ctx, call, property.ty)?;
    property.check_dispatch(ctx, call.expr_id);
    record_property(ctx, call, &property.name);
    Some(result)
}

/// Has deferred invoke.
pub fn has_deferred_invoke<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    !invokes_itself::<Walk>(ctx, call, value)
        && !invoked_by_scoped_extension::<Walk>(ctx, call, value)
        && invoked_by_extension::<Walk>(ctx, call, value)
}

/// The type of `call`, `receiver.f(...)`, as a call of a member property `f`
/// that an implicit receiver has and whose value takes `receiver`:
/// `"a".handler(1)` in `with(holder) { ... }` for `handler: String.(Int) -> R`.
pub fn implicit_member_value_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    if let Some(result) = this_value_call::<Walk>(ctx, call, receiver) {
        return Some(result);
    }
    let (property, ty) =
        vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, call.expr_id)
            .into_iter()
            .find_map(|holder| {
                own_property(ctx, call.method_name, holder, &|ty| {
                    takes_receiver(ctx, &InferTy::Resolved(ty), receiver)
                })
            })?;
    let result = value_call::<Walk>(ctx, call, ty)?;
    record_property(ctx, call, &property);
    Some(result)
}

/// Invoke a member property whose smart-cast stability was evaluated by
/// [`vlie_inference_flow_attribution_kotlin::smart_cast_application::member_callee_cast`]. When the property is unstable, the
/// deferred diagnostic is committed only if the invocation applies on the
/// narrowed type and not on the declared type (and no nullable-receiver
/// `invoke` extension answers the declared type).
pub fn invoke_member_callee<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    cast: vlie_inference_type_attribution::member_type_projection::CalleeCast<'db>,
) -> Option<InferTy<'db>> {
    let Some(report) = cast.unstable_report else {
        return value_call::<Walk>(ctx, call, cast.ty);
    };
    if cast.declared.nullability(ctx.db) != Nullability::Nullable
        && let Some(result) = value_call::<Walk>(ctx, call, cast.declared)
    {
        return Some(result);
    }
    if cast.declared.nullability(ctx.db) == Nullability::Nullable
        && invoked_by_extension::<Walk>(ctx, call, cast.declared)
    {
        let invoke = ReceiverCall {
            method_name: ConventionName::Invoke.as_str(),
            ..*call
        };
        if let Some((function, result)) =
            vlie_inference_call_completion_kotlin::extension_applicability::type_extension_call::<
                Walk,
            >(ctx, &invoke, cast.declared, false)
        {
            if !vlie_inference_context::utils::is_java(ctx) {
                let args: Vec<Type<'db>> = call
                    .arg_tys
                    .iter()
                    .map(|arg| vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, arg))
                    .collect();
                vlie_inference_call_completion_kotlin::invoke_modifier_checks::check_invoke_modifier::<Walk>(
                    ctx,
                    call.expr_id,
                    cast.declared,
                    &args,
                );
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
    let result = value_call::<Walk>(ctx, call, cast.ty)?;
    ctx.in_progress.diagnostics.push(report);
    Some(result)
}

/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.
pub fn member_property_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    on: vlie_inference_candidate_mapping_kotlin::narrow_places::CalledOn<'db>,
) -> Option<InferTy<'db>> {
    member_property_call_matching::<Walk>(ctx, call, receiver, on, &|ctx, value| {
        matches!(
            on,
            vlie_inference_candidate_mapping_kotlin::narrow_places::CalledOn::Written
        ) || !has_deferred_invoke::<Walk>(ctx, call, value)
    })
}

/// Member property call matching.
pub fn member_property_call_matching<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    on: vlie_inference_candidate_mapping_kotlin::narrow_places::CalledOn<'db>,
    accepts: &dyn Fn(&InferenceContext<'db>, Type<'db>) -> bool,
) -> Option<InferTy<'db>> {
    let field_scope = if vlie_inference_receiver_lookup::receiver_scope::call_class_qualifier(
        ctx,
        call.expr_id,
        receiver,
    )
    .is_some()
    {
        vlie_declaration_types::FieldScope::StaticOnly
    } else {
        vlie_declaration_types::FieldScope::InstanceOnly
    };
    let field_scope = vlie_inference_receiver_lookup::receiver_scope::narrow_field_scope(
        ctx,
        receiver,
        field_scope,
    );
    // The property of a Java getter, or else an extension in scope, answers
    // before a member the call can't reach, and before one whose value
    // doesn't take the call: reading that one's type makes nothing recursive.
    let mut declared = false;
    let member = ctx.typed_if_chosen(|ctx| {
        if vlie_inference_invocation_java::member_access_and_type_resolution::kotlin_property_hidden(
            ctx,
            receiver,
            call.method_name,
            field_scope,
        ) {
            return None;
        }
        let (property, ty) = vlie_inference_candidate_mapping_kotlin::extension_member_lookup::member_property(
            ctx,
            receiver,
            call.method_name,
            field_scope,
        )?;
        declared = true;
        if vlie_inference_invocation_java::property_cycles::is_recursive_property(ctx, &property) {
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
                let cast = vlie_inference_flow_attribution_kotlin::smart_cast_application::member_callee_cast::<Walk>(
                    ctx,
                    call.expr_id,
                    on,
                    (owner, member_index),
                    ty,
                );
                if accepts(ctx, cast.ty) {
                    invoke_member_callee::<Walk>(ctx, call, cast)
                } else {
                    None
                }
            }
            _ if accepts(ctx, ty) => value_call::<Walk>(ctx, call, ty),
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
    if vlie_inference_receiver_lookup::receiver_scope::call_class_qualifier(
        ctx,
        call.expr_id,
        receiver,
    )
    .is_some()
    {
        return None;
    }
    let property = accessible_property(ctx, call, receiver)?;
    if accepts(ctx, property.ty(ctx)) {
        property_value_call::<Walk>(ctx, call, &property)
    } else {
        None
    }
}

/// [`implicit_member_value_call`] where the call has other declarations to
/// choose: only a property whose function value applies, at its level in the
/// tower ([`member_value_before`]).
pub fn nearer_member_value_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    competing: &[ResolvedName<'db>],
    dispatch: Option<Type<'db>>,
) -> Option<InferTy<'db>> {
    let applies = |value: Type<'db>| {
        value.nullability(ctx.db) != Nullability::Nullable
            && receiver_function_params(ctx, value, receiver).is_some_and(|(params, ret)| {
                vlie_inference_call_completion_kotlin::bare_call_applicability::takes_arguments::<
                    Walk,
                >(
                    ctx,
                    call,
                    vlie_inference_receiver_lookup::call_site::function_invoke_candidate(
                        ctx,
                        value,
                        params.to_vec(),
                        ret,
                    ),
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
    let result = value_call::<Walk>(ctx, call, ty)?;
    record_property(ctx, call, &property);
    Some(result)
}

/// The type of `call` as a call of the value of `property`.
pub fn property_value_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    property: &JavaProperty<'db>,
) -> Option<InferTy<'db>> {
    let result = value_call::<Walk>(ctx, call, property.ty(ctx))?;
    vlie_inference_candidate_mapping_kotlin::java_property_value::call_value(
        ctx,
        call.expr_id,
        property,
    );
    Some(result)
}

/// The type of `call`, `receiver.this(...)`, as a call of the function value
/// `this`, which takes `receiver`.
pub fn this_value_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    if call.method_name != "this" {
        return None;
    }
    let value =
        vlie_inference_receiver_lookup::receiver_scope::kotlin_this(ctx, call.expr_id, None)?.1;
    if !takes_receiver(ctx, &InferTy::Resolved(value), receiver) {
        return None;
    }
    let result = value_call::<Walk>(ctx, call, value)?;
    report_nullable_function(ctx, call, value);
    Some(result)
}
