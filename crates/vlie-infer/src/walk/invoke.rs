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
use super::kotlin_call::{ArityFallback, type_receiver_call};

/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.
pub(super) fn member_property_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    let is_type_name = matches!(
        &ctx.bwsm.body.exprs[call.expr_id],
        vlie_hir::Expr::Call {
            receiver: Some(qualifier),
            ..
        } if ctx.in_progress.is_type_name(*qualifier)
    );
    let field_scope = if is_type_name {
        super::resolve::FieldScope::Any
    } else {
        super::resolve::FieldScope::InstanceOnly
    };
    let field_scope = super::receivers::narrow_field_scope(ctx, receiver, field_scope);
    // The property of a Java getter, or else an extension in scope, answers
    // before a member the call can't reach.
    if !super::resolve::kotlin_property_hidden(ctx, receiver, call.method_name, field_scope)
        && let Some((property, ty)) =
            super::receivers::member_property(ctx, receiver, call.method_name, field_scope)
    {
        let result = match property {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => {
                let cast =
                    super::resolve::member_callee_cast(ctx, call.expr_id, owner, member_index, ty);
                invoke_member_callee(ctx, call, cast)?
            }
            _ => value_call(ctx, call, ty)?,
        };
        record_property(ctx, call, &property);
        return Some(result);
    }
    if super::receivers::call_class_qualifier(ctx, call.expr_id, receiver).is_some() {
        return None;
    }
    java_property_call(ctx, call, receiver)
}

/// The type of `call` as a call of the value of the property a Java getter
/// gives `receiver`: `r.callback(1)` calls what `getCallback()` returns.
/// `None` when no getter the call can access gives the name, or its value
/// doesn't take the arguments.
pub(super) fn java_property_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    let property = accessible_property(ctx, call, receiver)?;
    property_value_call(ctx, call, &property)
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
        super::bare_call::receivers_before(ctx, call.expr_id, &callees.names)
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

/// Whether a value of type `value` is a function or has an `invoke` of its
/// own that takes the arguments of `call`.
pub(super) fn invokes_itself<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    if let TypeKind::Function {
        receiver, params, ..
    } = value.kind(ctx.db)
    {
        let count = call.arg_tys.len();
        let mut checker = crate::subtype_checker::SubtypeChecker::new(ctx.db, ctx.view);
        let receiver_written = receiver.is_some() && count == params.len() + 1;
        if count != params.len() + usize::from(receiver_written) {
            return false;
        }
        if let Some(formal) = receiver {
            let fits = if receiver_written {
                call.arg_tys.first().is_some_and(|arg| {
                    checker.is_assignable(super::overload::arg_type(ctx, arg), *formal)
                })
            } else {
                super::receivers::implicit_receivers(ctx, call.expr_id)
                    .into_iter()
                    .any(|actual| checker.is_assignable(actual, *formal))
            };
            if !fits {
                return false;
            }
        }
        return call
            .arg_tys
            .iter()
            .skip(usize::from(receiver_written))
            .zip(params.iter())
            .all(|(arg, formal)| {
                checker.is_assignable(super::overload::arg_type(ctx, arg), *formal)
            });
    }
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
            .filter(move |member| {
                member.candidate.accessible
                    && !matches!(
                        &member.candidate.name,
                        ResolvedName::Member { owner, member_index }
                            if super::resolve::kotlin_member_hidden(ctx, lookup.tid, *owner, *member_index)
                    )
            })
        })
        .any(|invoke| {
            takes_callback_shapes(ctx, call, invoke.candidate.clone())
                && super::bare_call::takes_arguments(ctx, call, invoke.candidate)
        })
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

/// [`invoke_applicable`] for the call `expr_id` while it is scheduled, with
/// the types its arguments have so far. One not yet typed fits any parameter.
pub(super) fn applicable_so_far<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    value: Type<'db>,
) -> bool {
    applicable_with_known_args(ctx, expr_id, value, &[])
}

/// Test the value against the argument types offered by a scope-tower search.
pub(super) fn applicable_with_known_args<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    value: Type<'db>,
    known_arg_tys: &[Option<Type<'db>>],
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
    invoke_applicable(ctx, &call, value)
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
    let explicit_value = written_receiver
        && competing.iter().all(|candidate| {
            super::call::value_callee_type(ctx, call.expr_id, candidate).is_some()
        });
    let unrestricted = competing.is_empty() || explicit_value;
    let nearer = super::bare_call::receivers_before(ctx, call.expr_id, competing);
    let accepts = |property: &super::extension_property::Property<'db>| {
        if (!competing.is_empty() || !allow_extension_invoke)
            && property
                .dispatch
                .is_some_and(|ty| ty.nullability(ctx.db) == Nullability::Nullable)
        {
            return false;
        }
        if !unrestricted
            && !property
                .dispatch
                .is_some_and(|dispatch| nearer.contains(&dispatch))
        {
            return false;
        }
        if invokes_itself(ctx, call, property.ty) {
            return true;
        }
        if !allow_extension_invoke
            || !unrestricted
            || matches!(property.ty.kind(ctx.db), TypeKind::Function { .. })
        {
            return false;
        }
        let invoke = ReceiverCall {
            method_name: ConventionName::Invoke.as_str(),
            ..*call
        };
        !super::extension::call_names(ctx, &invoke, property.ty, ArityFallback::Refused).is_empty()
    };
    let receivers = receiver.map_or_else(
        || super::receivers::implicit_receivers(ctx, call.expr_id),
        |receiver| vec![receiver],
    );
    let property = receivers.into_iter().find_map(|receiver| {
        super::extension_property::on_receiver_matching(
            ctx,
            call.expr_id,
            call.method_name,
            receiver,
            &accepts,
        )
    })?;
    let result = value_call(ctx, call, property.ty)?;
    property.check_dispatch(ctx, call.expr_id);
    record_property(ctx, call, &property.name);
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
        .filter_map(|holder| {
            super::receivers::member_property(
                ctx,
                holder,
                call.method_name,
                super::resolve::FieldScope::InstanceOnly,
            )
        })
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
    let InferTy::Resolved(ty) = value else {
        return matches!(value, InferTy::Var(_));
    };
    let mut pending: smallvec::SmallVec<[Type<'db>; 1]> = smallvec::smallvec![*ty];
    while let Some(ty) = pending.pop() {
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

/// The type of `call`, `it(..)`, as a call of the implicit lambda parameter
/// `it`. `None` when the parameter's type isn't known or doesn't take the
/// arguments, so the call may still mean a function of the name.
pub(super) fn implicit_it_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    it: ImplicitIt<'db>,
) -> Option<InferTy<'db>> {
    let callee = super::implicit_it::callee_type(ctx, call.expr_id, it)?;
    let result = value_call(ctx, call, callee)?;
    super::implicit_it::note_smart_cast(ctx, call.expr_id, it, callee);
    report_nullable_function(ctx, call, callee);
    Some(result)
}

/// The type of `call`, `it(..)`, which neither the implicit lambda parameter
/// `it` nor a function of the name takes. A function still gives its result.
pub(super) fn refused_implicit_it_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    it: ImplicitIt<'db>,
) -> InferTy<'db> {
    let Some(ty) = super::implicit_it::callee_type(ctx, call.expr_id, it) else {
        return ctx.error_ty();
    };
    super::implicit_it::note_smart_cast(ctx, call.expr_id, it, ty);
    if let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = ty.kind(ctx.db)
    {
        report_nullable_function(ctx, call, ty);
        settle_function_value_args(ctx, call.args, *receiver, params);
        return InferTy::Resolved(*ret);
    }
    let callee = InferTy::Resolved(ty);
    if super::call::value_not_invokable(ctx, call.expr_id, &callee) {
        super::call::report_function_expected(ctx, call.expr_id, call.method_name, &callee);
    }
    ctx.error_ty()
}

/// K12006: `call` calls a value of the type `callee`, a function type that
/// may be null.
fn report_nullable_function<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee: Type<'db>,
) {
    if !matches!(callee.kind(ctx.db), TypeKind::Function { .. })
        || callee.nullability(ctx.db) != Nullability::Nullable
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
    if cast.ty.nullability(ctx.db) == Nullability::Nullable {
        return None;
    }
    let result = value_call(ctx, call, cast.ty)?;
    if cast.declared.nullability(ctx.db) == Nullability::Nullable {
        let invoke = ReceiverCall {
            method_name: ConventionName::Invoke.as_str(),
            ..*call
        };
        if super::extension::type_extension_call(ctx, &invoke, cast.declared, false).is_some() {
            return Some(result);
        }
    }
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
    if super::receivers::implicit_receivers(ctx, call)
        .into_iter()
        .any(|actual| super::extension::receiver_accepts(ctx, *receiver, actual))
    {
        invocations.push(invoke(params.to_vec()));
    }
    invocations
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
        let taken = function_invocations(ctx, call.expr_id, value)
            .into_iter()
            .find(|invoke| super::bare_call::takes_arguments(ctx, call, invoke.clone()));
        if let Some(invoke) = taken {
            return Some(super::call::type_value_call(ctx, call, &invoke));
        }
        // The only function of the value still gives its result where the
        // number of arguments is right.
        let count = call.args.len();
        if call.pass == Pass::Final
            && (count == params.len() || (receiver.is_some() && count == params.len() + 1))
        {
            settle_function_value_args(ctx, call.args, *receiver, params);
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
    args: &[vlie_hir::ExprId<'db>],
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
) {
    let receiver_written = receiver.is_some() && args.len() == params.len() + 1;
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
