// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks Java assignments and nullable receiver, callable reference and operator usage.

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{InferTy, Nullability};

use vlie_inference_context::context::InferenceContext;

/// The narrowings `condition` makes when it holds and when it doesn't, each
/// type test narrowing to the type the walk resolved for it where it is
/// written.
use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_conversion;
use vlie_inference_receiver_lookup::operand_types::Conversion;
use vlie_inference_receiver_lookup::operand_types::nullable_receiver_display;
use vlie_inference_receiver_lookup::operand_types::report_unsafe_receiver;

/// K12010: a destructuring declaration (`val (a, b) = p`) is applied to a
/// nullable value.
///
/// `p`'s `componentN()` calls are synthesized with no CST pointer (see
/// `vlie_inference_bodies::call_entry::infer_call_combine`'s call site); this is invoked with
/// each synthetic call's real-range receiver (`p`) directly. `p` must be a
/// local binding — a `for ((a, b) in pairs)` destructuring receiver is itself
/// a synthetic `iter.next()` call, not a local, so it is left to
/// [`check_iterator_on_nullable`] on the underlying iterable instead.
pub fn check_component_on_nullable<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    if nullable_receiver_display(ctx, recv_ty).is_none() {
        return;
    }
    let range = ctx.expr_diagnostic_range(receiver);
    let kind = vlie_diagnostics::DiagnosticKind::KComponentFunctionOnNullable;
    // Each component is selected independently, but the diagnostic belongs
    // to the declaration's shared receiver. Read the actual diagnostic list
    // so speculative inference that rolls back reports cannot suppress it.
    if ctx
        .in_progress
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.kind == kind && diagnostic.range == range)
    {
        return;
    }
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::new(kind, range));
}

/// K12009: a `for`-loop iterates a nullable expression.
///
/// `for (x in xs)` desugars to a synthetic `xs.iterator()` call carrying no
/// CST pointer (see `vlie_inference_bodies::call_entry::infer_call_combine`'s call site); this is
/// invoked with that synthetic call's real-range receiver (`xs`) directly,
/// rather than the synthetic call's own (absent) range, so the diagnostic
/// anchors on the user-written iterable expression.
pub fn check_iterator_on_nullable<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KIteratorOnNullable,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}

/// Assignment conversion (JLS 5.2) of `value`, typed `value_ty`, to
/// `target_ty`, in a Java assignment context: a local or field initializer,
/// an assignment, a `return` value or an array initializer's element. A value
/// no assignment conversion takes to the target is `J08002` when a primitive
/// narrowing would and `J08001` otherwise; the type variables in scope are
/// rigid (JLS 4.10.2), and a constant of type `byte`, `short`, `char` or `int`
/// narrows to a smaller of those when its value fits.
pub fn check_java_assignment<'db>(
    ctx: &mut InferenceContext<'db>,
    value: ExprId<'db>,
    value_ty: &InferTy<'db>,
    target_ty: &InferTy<'db>,
) {
    check_java_conversion(ctx, value, value_ty, target_ty, Conversion::Assignment);
}

/// K12011: a bound callable reference (`s::length`) is taken on a nullable
/// receiver.
pub fn check_unsafe_callable_reference<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if ctx
        .kotlin_callable_refs
        .get(&expr_id)
        .is_some_and(|meta| meta.accepts_nullable_receiver)
    {
        return;
    }
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KUnsafeCallableReference,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}

/// Whether the receiver's type has a sound source for the unsafe-call check.
pub fn known_unsafe_call_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) -> bool {
    if receiver_is_local(ctx, receiver) {
        return true;
    }
    // Explicit casts have a resolved target type. A fully attributed
    // branching expression has the common type of its reachable values.
    if matches!(
        ctx.bwsm.body.exprs[receiver],
        Expr::Cast { .. }
            | Expr::If { .. }
            | Expr::Match { .. }
            | Expr::Elvis { .. }
            | Expr::Try { .. }
    ) && matches!(recv_ty, InferTy::Resolved(ty)
        if !ty.has_error(ctx.db) && !ty.has_solver_state(ctx.db))
    {
        return true;
    }
    let resolved_property = ctx
        .in_progress
        .field_resolutions
        .get(receiver)
        .is_some_and(Option::is_some)
        || ctx
            .in_progress
            .path_resolutions
            .get(receiver)
            .is_some_and(|resolved| {
                matches!(
                    resolved,
                    vlie_name_resolution::ResolvedName::Member { .. }
                        | vlie_name_resolution::ResolvedName::Extension { .. }
                ) && vlie_inference_type_lookup::body_scope_type_lookup::is_read_candidate(
                    ctx, resolved,
                )
            });
    if resolved_property
        && matches!(recv_ty, InferTy::Resolved(ty) if !ty.has_error(ctx.db) && !ty.has_solver_state(ctx.db))
    {
        return true;
    }
    let completed_type_args =
        ctx.in_progress
            .method_type_args
            .get(&receiver)
            .is_some_and(|(_, args)| {
                args.iter()
                    .all(|ty| !ty.has_error(ctx.db) && !ty.has_solver_state(ctx.db))
            });
    if matches!(ctx.bwsm.body.exprs[receiver], Expr::Call { .. }) && completed_type_args {
        return true;
    }
    // Operator calls record a member only after unique selection, including
    // `get` with one or several indices. A declared result needs no method
    // type arguments when the declaration is non-generic.
    if vlie_inference_operand_attribution::operator_argument_shapes::operand(ctx, receiver)
        .is_none()
        || !matches!(recv_ty, InferTy::Resolved(ty)
            if ty.nullability(ctx.db) == Nullability::Nullable
                && !ty.has_error(ctx.db) && !ty.has_solver_state(ctx.db))
    {
        return false;
    }
    let Some((owner, member_index)) = ctx
        .in_progress
        .call_resolutions
        .get(receiver)
        .copied()
        .flatten()
    else {
        return false;
    };
    vlie_type_relations::member_parameters::declared_signature(
        ctx.db,
        ctx.view,
        owner,
        member_index,
    )
    .is_some_and(|signature| {
        signature.ret.is_some() && (completed_type_args || signature.type_params.is_empty())
    })
}

/// Whether `receiver` resolves to a parameter or local variable.
pub fn receiver_is_local<'db>(ctx: &InferenceContext<'db>, receiver: ExprId<'db>) -> bool {
    if ctx.resolve_local(receiver).is_some() {
        return true;
    }
    // A captured local and the implicit lambda parameter are local values
    // too. Their types come from the completed lexical environment or the
    // selected lambda target, provided that environment has grounded them.
    if !matches!(ctx.expr_ty(receiver), InferTy::Resolved(ty)
        if !ty.has_error(ctx.db) && !ty.has_solver_state(ctx.db))
    {
        return false;
    }
    matches!(
        ctx.in_progress.path_resolutions.get(receiver),
        Some(vlie_name_resolution::ResolvedName::Captured { .. })
    ) || vlie_inference_type_lookup::implicit_parameter_context::implicit_it(ctx, receiver)
        .is_some()
}

/// Emit K12004 once Kotlin call selection has determined that no applicable
/// nullable-receiver extension answered the call.
pub fn report_unsafe_call<'db>(
    ctx: &mut InferenceContext<'db>,
    access_expr: ExprId<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if ctx.safe_call_inner.contains_key(&access_expr)
        || ctx.expr_range(access_expr).is_empty()
        || !known_unsafe_call_receiver(ctx, receiver, recv_ty)
    {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(receiver);
    report_unsafe_receiver(ctx, range, &display);
}

/// Emit K12008 once Kotlin infix call selection has determined that no
/// applicable nullable-receiver extension answered the call.
pub fn report_unsafe_infix_call<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KUnsafeInfixCall,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}
