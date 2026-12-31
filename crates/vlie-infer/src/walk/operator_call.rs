// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin operator conventions typed as the calls they stand for.
//!
//! Kotlin resolves `a + b` as the call `a.plus(b)`, `-a` as `a.unaryMinus()`,
//! `a in b` as `b.contains(a)` and `a[i]` as `a.get(i)`, a member or an
//! extension alike (Kotlin specification, "Operator overloading"). Each is
//! typed here through the same call resolution a named call takes, so the
//! selected function's result, an omitted return type included, types the
//! operator and records its implicit-return edge, and the resolution is
//! recorded at the operator expression as at a named call. An operator a
//! built-in class declares for its operands takes the result that
//! declaration states without a lookup.
//!
//! An operator whose expression doesn't take its type from the function is
//! resolved without being typed as its call: a comparison is `Boolean`,
//! `a++` keeps the type of `a`, and an assignment has no value.
//! [`record_function`] records the function each selects.
//!
//! [`super::operator_selection`] selects the function. An operator that
//! selects no one function is reported where kotlinc reports it and has an
//! error type.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_hir::{BinaryOp, Expr, ExprId, UnaryOp};
use vlie_resolve::ConventionName;
use vlie_types::{InferTy, PrimitiveType, Type, TypeKind};

use crate::context::{Expected, InferenceContext};

use super::drive::{PostStep, Step, push_post, sched_child_with_expected, sched_operand};

use super::call::ReceiverCall;
use super::operator_report::{self, Reported};
use super::operator_selection::{self, Selected, Selection, is_unknown};

/// The convention the Kotlin binary operator `op` calls, and whether its
/// left operand receives the call: `a + b` calls `a.plus(b)`, `a in b`
/// calls `b.contains(a)`. `None` for an operator with no convention call
/// whose result reaches the expression's type; a comparison reads only the
/// sign of `compareTo`, which kotlinc types without reading its return type.
pub(super) fn binary_convention(op: BinaryOp) -> Option<(ConventionName, Receives)> {
    Some(match op {
        BinaryOp::Add => (ConventionName::Plus, Receives::Left),
        BinaryOp::Sub => (ConventionName::Minus, Receives::Left),
        BinaryOp::Mul => (ConventionName::Times, Receives::Left),
        BinaryOp::Div => (ConventionName::Div, Receives::Left),
        BinaryOp::Mod => (ConventionName::Rem, Receives::Left),
        BinaryOp::In | BinaryOp::NotIn => (ConventionName::Contains, Receives::Right),
        _ => return None,
    })
}

/// The convention the Kotlin binary operator `op` calls on its left operand,
/// a comparison's `compareTo` included, which is unsafe on a nullable one.
pub(super) fn left_receiver_convention(op: BinaryOp) -> Option<ConventionName> {
    match binary_convention(op) {
        Some((convention, Receives::Left)) => Some(convention),
        Some((_, Receives::Right)) => None,
        None => matches!(
            op,
            BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Ge
        )
        .then_some(ConventionName::CompareTo),
    }
}

/// Which operand of a binary operator receives its convention call.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Receives {
    /// `a + b` is `a.plus(b)`.
    Left,
    /// `a in b` is `b.contains(a)`.
    Right,
}

/// The convention the Kotlin prefix operator `op` calls on its operand.
pub(super) fn unary_convention(op: UnaryOp) -> Option<ConventionName> {
    match op {
        UnaryOp::Plus => Some(ConventionName::UnaryPlus),
        UnaryOp::Neg => Some(ConventionName::UnaryMinus),
        UnaryOp::Not => Some(ConventionName::Not),
        UnaryOp::BitNot => None,
    }
}

/// The argument operand of a Kotlin operator expression that desugars to a
/// convention call (`a[i]` -> `a.get(i)`, `a + b` -> `a.plus(b)`,
/// `a in b` -> `b.contains(a)`), so it participates in partial completion
/// and nested-call refresh like an `Expr::Call` argument.
pub(crate) fn convention_argument<'db>(expr: &Expr<'db>) -> Option<ExprId<'db>> {
    match expr {
        Expr::Index { index, .. } => Some(*index),
        Expr::BinaryOp { lhs, rhs, op } => match binary_convention(*op)? {
            (_, Receives::Left) => Some(*rhs),
            (_, Receives::Right) => Some(*lhs),
        },
        _ => None,
    }
}

/// Schedule `operand`, the argument of the call that the operator
/// `operator` stands for, to run after the operand scheduled next, which
/// receives the call. A callback waits for the receiver's type, which says
/// what the callback takes. `standalone` is as in [`sched_operand`].
pub(super) fn schedule_argument<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    operator: ExprId<'db>,
    operand: ExprId<'db>,
    standalone: bool,
) {
    let needs_target = super::call::is_callback_argument(ctx, operand)
        || matches!(
            ctx.bwsm.body.exprs[operand],
            Expr::Call { .. } | Expr::SafeCall { .. }
        ) && matches!(ctx.bwsm.body.exprs[operator], Expr::CompoundAssign { .. });
    if super::flow::is_java(ctx) || !needs_target {
        sched_operand(stack, operand, standalone);
    } else {
        push_post(stack, PostStep::OperatorCallback(operator));
    }
}

/// A Kotlin indexed write is a `set` call. Its receiver and indices have
/// already been attributed, and the selected parameter supplies the value
/// target, including function inputs of a lambda stored in a collection.
pub(super) fn schedule_indexed_value<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    target: ExprId<'db>,
    value: ExprId<'db>,
) {
    let Some((base, mut args)) = index_target(ctx, target) else {
        sched_child_with_expected(stack, value, Expected::Unknown);
        return;
    };
    let receiver = ctx.access_receiver_ty(target, base);
    if let InferTy::Resolved(ty) = receiver
        && let Some(element) = crate::kotlin_view::array_element(ctx.db, ctx.view, ty)
    {
        sched_child_with_expected(stack, value, Expected::Type(InferTy::Resolved(element)));
        return;
    }
    let mut known = args
        .iter()
        .map(|&arg| Some(super::overload::arg_type(ctx, &ctx.expr_ty(arg))))
        .collect::<Vec<_>>();
    known.push(None);
    args.push(value);
    let expected = super::func::resolve_call_signature(
        ctx,
        target,
        Some(&receiver),
        ConventionName::Set.as_str(),
        &args,
        &known,
    )
    .and_then(|mut signature| signature.pop())
    .unwrap_or(Expected::Unknown);
    sched_child_with_expected(stack, value, expected);
}

/// The step of the Kotlin operator `operator` once the operand that receives
/// its call is typed: schedule the callback operand with the type the called
/// function's parameter gives it, as a named call schedules an argument.
pub(super) fn post_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    operator: ExprId<'db>,
) {
    let (receiver, callback, conventions) = match ctx.bwsm.body.exprs[operator] {
        Expr::Index { base, index } => (base, index, [Some(ConventionName::Get.as_str()), None]),
        Expr::BinaryOp { lhs, rhs, op } => {
            let convention = left_receiver_convention(op).map(ConventionName::as_str);
            (lhs, rhs, [convention, None])
        }
        Expr::CompoundAssign { target, value, op } => {
            let (assign, plain) = super::assign_operator::operator_names(op).unzip();
            let names = [assign, plain].map(|name| name.map(ConventionName::as_str));
            (target, value, names)
        }
        _ => return,
    };
    // An operator the language defines itself, `a == { it }`, calls no
    // function that expects anything.
    if conventions.iter().all(Option::is_none) {
        sched_child_with_expected(stack, callback, Expected::Nothing);
        return;
    }
    super::pcla::semi_fix_receiver(ctx, receiver);
    let receiver_ty = ctx.expr_ty(receiver);
    let args = [callback];
    let expected = conventions.into_iter().flatten().find_map(|name| {
        let signature = super::func::resolve_call_signature(
            ctx,
            operator,
            Some(&receiver_ty),
            name,
            &args,
            &[None],
        );
        let disagree = super::func::positions_candidates_disagree_on(
            ctx,
            operator,
            Some(&receiver_ty),
            name,
            &args,
            &[None],
        );
        let disagrees = disagree.first() == Some(&true);
        signature
            .and_then(|signature| signature.into_iter().next())
            .filter(|expected| !matches!(expected, Expected::Unknown))
            .filter(|_| !disagrees)
            .or_else(|| {
                if !disagrees || !super::func::takes_inputs_from_target(ctx, callback) {
                    return None;
                }
                super::func::chosen_expected_types(
                    ctx,
                    operator,
                    Some(&receiver_ty),
                    name,
                    &args,
                    &[None],
                )?
                .into_iter()
                .next()
            })
    });
    let expected = expected.unwrap_or(Expected::Unknown);
    sched_child_with_expected(stack, callback, expected);
}

/// The operand that receives the call of the Kotlin operator `expr_id`,
/// `None` for an expression that is no operator's call.
pub(super) fn operand<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<ExprId<'db>> {
    match ctx.bwsm.body.exprs[expr_id] {
        Expr::Index { base, .. } => Some(base),
        Expr::BinaryOp { lhs, rhs, op } => match op {
            BinaryOp::In | BinaryOp::NotIn => Some(rhs),
            _ if left_receiver_convention(op).is_some() => Some(lhs),
            _ => None,
        },
        Expr::CompoundAssign { target, .. } => Some(target),
        Expr::Call { receiver, .. } => lowered_convention(ctx, expr_id).and(receiver),
        _ => None,
    }
}

/// The convention that `expr_id`, a call as lowering writes a range and an
/// index expression with several indices, calls as an operator. `None` for a
/// call the source writes as one.
pub(super) fn lowered_convention<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<ConventionName> {
    let Expr::Call { method_name, .. } = &ctx.bwsm.body.exprs[expr_id] else {
        return None;
    };
    let syntax = (*ctx.bwsm.source_map.expr_source(expr_id)?).as_ref()?;
    matches!(
        syntax.kind(),
        SyntaxKind::KT_RANGE_EXPR | SyntaxKind::KT_INDEX_EXPR
    )
    .then(|| ConventionName::from_name(method_name))
    .flatten()
}

/// The type of the Kotlin operator expression `expr_id` as the call
/// `receiver.convention(args)` it stands for, its resolution recorded at
/// `expr_id`: an error type when the call selects no one function, which is
/// reported at the operator. `None`, leaving the operator to its own typing,
/// when the receiver's type is unknown or when the walk types the operator
/// itself ([`is_built_in`]).
pub(super) fn infer_operator_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    convention: ConventionName,
    args: &[ExprId<'db>],
) -> Option<InferTy<'db>> {
    let arg_tys = operator_selection::argument_types(ctx, args);
    infer_with_types(ctx, expr_id, receiver, convention, args, &arg_tys)
}

/// Type the condition `in container` or `!in container` of a `when` as the
/// call of `contains` with `subject`, which the entries before this one can
/// have smart cast: past `null ->` the subject isn't null.
pub(super) fn infer_when_in<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    subject: ExprId<'db>,
    container: ExprId<'db>,
) {
    let mut subject_ty = operator_selection::argument_types(ctx, &[subject]);
    if let [InferTy::Resolved(ty)] = &mut subject_ty[..]
        && let Some(target) = super::resolve_narrow_target(ctx, subject)
    {
        *ty = ctx.refinements.narrowed_type_target(&target, *ty, ctx.db);
    }
    let contains = ConventionName::Contains;
    infer_with_types(ctx, expr_id, container, contains, &[subject], &subject_ty);
}

/// [`infer_operator_call`] with arguments of the types `arg_tys`.
fn infer_with_types<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    convention: ConventionName,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> Option<InferTy<'db>> {
    // A body typed again, as a lambda's is once its target is known, keeps
    // only its last selection.
    ctx.in_progress.call_resolutions.remove(expr_id);
    if ctx.record_lowering_facts {
        ctx.intrinsic_signatures.remove(&expr_id);
        ctx.call_arg_targets.remove(&expr_id);
    }
    settle_receiver(ctx, expr_id, receiver, convention, args, arg_tys);
    let receiver_ty = ctx.access_receiver_ty(expr_id, receiver);
    if is_unknown(ctx.db, &receiver_ty) {
        return None;
    }
    if is_built_in(ctx, convention, &receiver_ty, args) {
        crate::java_nullability::check_enhanced_builtin_operator_receiver(
            ctx,
            receiver,
            &receiver_ty,
        );
        if convention == ConventionName::Plus
            && let InferTy::Resolved(text) = receiver_ty
            && is_string(ctx.db, text)
        {
            let any_nullable = crate::kotlin_view::top_class(ctx.db, ctx.view)
                .with_top_nullability(ctx.db, vlie_types::Nullability::Nullable);
            super::call::finalize_nested_kotlin_args_against_params(
                ctx,
                &[any_nullable],
                false,
                args,
            );
            if ctx.record_lowering_facts {
                // String.plus(Any?): String is the intrinsic the argument
                // finalization above applies; it needs no member search.
                record_intrinsic_binary(
                    ctx,
                    expr_id,
                    args,
                    any_nullable,
                    text.with_top_nullability(ctx.db, vlie_types::Nullability::NotNull),
                );
            }
        }
        settle_built_in_operands(ctx, convention, &receiver_ty, args);
        if ctx.record_lowering_facts
            && let Some((parameter, result)) =
                arithmetic_signature(ctx, convention, &receiver_ty, args)
        {
            record_intrinsic_binary(ctx, expr_id, args, parameter, result);
        }
        if ctx.record_lowering_facts && args.is_empty() {
            let result = match convention {
                ConventionName::Not => Some(ctx.value_type(PrimitiveType::Boolean)),
                ConventionName::UnaryPlus | ConventionName::UnaryMinus
                    if !folded_integer_sign(ctx, receiver) =>
                {
                    number(ctx.db, &built_in_sign(ctx, receiver_ty.clone()))
                        .map(|primitive| ctx.value_type(primitive))
                }
                _ => None,
            };
            if let Some(result) = result {
                record_intrinsic_signature(ctx, expr_id, Box::new([]), result);
            }
        }
        return None;
    }
    let call = ReceiverCall {
        expr_id,
        method_name: convention.as_str(),
        args,
        arg_tys,
        type_args: &[],
        pass: super::call::Pass::Final,
    };
    match operator_selection::select(ctx, &call, receiver, &receiver_ty) {
        Selection::Unique(function) => {
            if let Some(range) = super::pcla::unfixed_explicit_receiver(ctx, receiver) {
                super::pcla::report_stub_receiver(ctx, range);
            }
            if let Some(resolved) = function.resolved_name() {
                crate::java_nullability::check_enhanced_dispatch_receiver(
                    ctx,
                    expr_id,
                    receiver,
                    &receiver_ty,
                    &crate::java_nullability::SelectedReceiverTarget {
                        resolved,
                        member_name: convention.as_str(),
                        arity: args.len(),
                        is_property: false,
                    },
                );
            }
            Some(function.type_call(ctx, &call, &receiver_ty))
        }
        selection => {
            report_at_operator(ctx, &call, &receiver_ty, &selection);
            Some(ctx.error_ty())
        }
    }
}

/// Record the function the Kotlin operator `expr_id` calls as
/// `receiver.convention(args)`, for an operator whose expression doesn't take
/// its type from it. Nothing is recorded when an operand's type is unknown,
/// when the operator is one a built-in class declares ([`is_built_in`]), or
/// when the call selects no one function, which is reported at the operator.
pub(super) fn record_function<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    convention: ConventionName,
    args: &[ExprId<'db>],
) {
    ctx.operator_resolutions.remove(&expr_id);
    super::pcla::semi_fix_receiver(ctx, receiver);
    let receiver_ty = ctx.access_receiver_ty(expr_id, receiver);
    if is_unknown(ctx.db, &receiver_ty) {
        return;
    }
    if is_built_in(ctx, convention, &receiver_ty, args) {
        crate::java_nullability::check_enhanced_builtin_operator_receiver(
            ctx,
            receiver,
            &receiver_ty,
        );
        settle_built_in_operands(ctx, convention, &receiver_ty, args);
        return;
    }
    let arg_tys = operator_selection::argument_types(ctx, args);
    let call = ReceiverCall {
        expr_id,
        method_name: convention.as_str(),
        args,
        arg_tys: &arg_tys,
        type_args: &[],
        pass: super::call::Pass::Final,
    };
    match operator_selection::select(ctx, &call, receiver, &receiver_ty) {
        Selection::Unique(function) => {
            if let Some(range) = super::pcla::unfixed_explicit_receiver(ctx, receiver) {
                super::pcla::report_stub_receiver(ctx, range);
            }
            if let Some(resolved) = function.resolved_name() {
                crate::java_nullability::check_enhanced_dispatch_receiver(
                    ctx,
                    expr_id,
                    receiver,
                    &receiver_ty,
                    &crate::java_nullability::SelectedReceiverTarget {
                        resolved,
                        member_name: convention.as_str(),
                        arity: args.len(),
                        is_property: false,
                    },
                );
            }
            function.settle_arguments(ctx, &call);
            record(ctx, expr_id, &function);
            if convention == ConventionName::CompareTo {
                let java = operator_selection::is_java_method(ctx, &function);
                let result = result_type(ctx, &call, &receiver_ty, *function);
                check_comparison_result(ctx, expr_id, &result, java);
            }
        }
        selection => report_at_operator(ctx, &call, &receiver_ty, &selection),
    }
}

/// K18003 at the comparison `expr_id` whose `compareTo` returns `result`,
/// a known type other than `Int`. kotlinc reads the sign of the result, so
/// any other type, `Int?` included, is an error at the comparison.
fn check_comparison_result<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    result: &InferTy<'db>,
    java: bool,
) {
    if is_unknown(ctx.db, result) {
        return;
    }
    let result = super::overload::arg_type(ctx, result);
    if result.has_error(ctx.db) || result.has_solver_state(ctx.db) {
        return;
    }
    let range = operator_range(ctx, expr_id);
    if range.is_empty()
        || crate::kotlin_view::primitive_of(ctx.db, result) == Some(PrimitiveType::Int)
    {
        return;
    }
    let found = ctx.type_printer().display_type(result);
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::KCompareToOperatorReturnsInt,
        range,
        [SmolStr::new(found)],
    ));
    if java {
        super::kotlin_call::report_kotlin_overload(
            ctx,
            DiagnosticKind::KOperatorModifierRequired,
            range,
            ConventionName::CompareTo.as_str(),
        );
    }
}

/// Record `function` as the one the Kotlin operator `expr_id` calls.
pub(super) fn record<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    function: &Selected<'db>,
) {
    if let Some(member) = function.member(ctx) {
        ctx.operator_resolutions.insert(expr_id, member);
    }
}

/// Type `call` as a call of `function` on `receiver` under `return_target`
/// (or `Expected::Nothing` when `None`) without overwriting the target
/// expression's recorded `call_resolutions` or `method_type_args`. When
/// `keep_diagnostics` is `false`, any diagnostics emitted during the call are
/// truncated so write-backs and probes do not repeat reports already emitted
/// for the read.
fn type_selected_preserving_target<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: &InferTy<'db>,
    function: Selected<'db>,
    return_target: Option<Type<'db>>,
    keep_diagnostics: bool,
    recorded_as: Option<ExprId<'db>>,
) -> InferTy<'db> {
    let resolved = ctx.in_progress.call_resolutions.remove(call.expr_id);
    let type_args = ctx.in_progress.method_type_args.remove(&call.expr_id);
    let reported = ctx.in_progress.diagnostics.len();
    ctx.push_expected(return_target.map_or(Expected::Nothing, |ty| {
        Expected::Type(InferTy::Resolved(ty))
    }));
    let ty = function.type_call(ctx, call, receiver);
    ctx.pop_expected();
    if let Some(fact) = ctx.kotlin_invocations.get_mut(&call.expr_id)
        && let InferTy::Resolved(result) = ty
    {
        fact.signature_result = Some(result);
    }
    if ctx.record_lowering_facts
        && let Some(expr) = recorded_as
    {
        if let Some(fact) = ctx.kotlin_invocations.remove(&call.expr_id) {
            ctx.kotlin_invocations.insert(expr, fact);
        }
        if let Some(args) = ctx.in_progress.method_type_args.get(&call.expr_id).cloned() {
            ctx.in_progress.method_type_args.insert(expr, args);
        }
    }
    if !keep_diagnostics {
        ctx.in_progress.diagnostics.truncate(reported);
    }
    ctx.in_progress.call_resolutions.remove(call.expr_id);
    if let Some(resolved) = resolved {
        ctx.in_progress
            .call_resolutions
            .insert(call.expr_id, resolved);
    }
    ctx.in_progress.method_type_args.remove(&call.expr_id);
    if let Some(type_args) = type_args {
        ctx.in_progress
            .method_type_args
            .insert(call.expr_id, type_args);
    }
    ty
}

/// The type `function` gives `call` on a value of type `receiver`, for an
/// operator that stores its result: nothing is recorded or reported for it.
pub(super) fn result_type<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: &InferTy<'db>,
    function: Selected<'db>,
) -> InferTy<'db> {
    type_selected_preserving_target(ctx, call, receiver, function, None, false, None)
}

/// Like [`result_type`], with an expected `return_target` so result-dependent
/// generic value operators (`a += b` desugared to `a = a.plus(b)`) infer
/// against the same target type they were probed with.
pub(super) fn result_type_with_target<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: &InferTy<'db>,
    function: Selected<'db>,
    return_target: Option<Type<'db>>,
) -> InferTy<'db> {
    type_selected_preserving_target(ctx, call, receiver, function, return_target, false, None)
}

/// Resolve the `inc` or `dec`, `convention`, that the Kotlin operator
/// `expr_id` calls on `target`, and the `set` that stores its result when
/// `target` is an index expression. Returns the type of that result, `None`
/// when no function gives it one.
pub(super) fn record_increment<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    convention: ConventionName,
) -> Option<InferTy<'db>> {
    ctx.operator_resolutions.remove(&expr_id);
    ctx.operator_resolutions.remove(&target);
    if ctx.record_lowering_facts {
        ctx.intrinsic_signatures.remove(&expr_id);
    }
    let target_ty = ctx.expr_ty(target);
    if is_unknown(ctx.db, &target_ty) {
        return None;
    }
    let stored = if is_built_in(ctx, convention, &target_ty, &[]) {
        super::flow::check_unsafe_operator(ctx, expr_id, convention, target, &target_ty);
        if ctx.record_lowering_facts {
            let result = super::overload::arg_type(ctx, &target_ty)
                .with_top_nullability(ctx.db, vlie_types::Nullability::NotNull);
            record_intrinsic_signature(ctx, expr_id, Box::new([]), result);
        }
        target_ty
    } else {
        let call = ReceiverCall {
            expr_id,
            method_name: convention.as_str(),
            args: &[],
            arg_tys: &[],
            type_args: &[],
            pass: super::call::Pass::Final,
        };
        match operator_selection::select(ctx, &call, target, &target_ty) {
            Selection::Unique(function) => {
                if let Some(range) = super::pcla::unfixed_explicit_receiver(ctx, target) {
                    super::pcla::report_stub_receiver(ctx, range);
                }
                let function = function
                    .settle_update_receiver(ctx, &call, target)
                    .unwrap_or(function);
                let target_ty = ctx.expr_ty(target);
                super::flow::check_unsafe_operator(ctx, expr_id, convention, target, &target_ty);
                if let Some(resolved) = function.resolved_name() {
                    crate::java_nullability::check_enhanced_dispatch_receiver(
                        ctx,
                        expr_id,
                        target,
                        &target_ty,
                        &crate::java_nullability::SelectedReceiverTarget {
                            resolved,
                            member_name: convention.as_str(),
                            arity: 0,
                            is_property: false,
                        },
                    );
                }
                record(ctx, expr_id, &function);
                result_type(ctx, &call, &target_ty, *function)
            }
            selection => {
                report_at_operator(ctx, &call, &target_ty, &selection);
                return None;
            }
        }
    };
    if let Some(write) = IndexedWrite::of(ctx, target, expr_id, stored.clone()) {
        let at = Reported::at(ctx.expr_diagnostic_range(expr_id));
        let selection = write.select(ctx);
        write.settle(ctx, selection, at, WriteKind::WriteBack, None);
    }
    Some(stored)
}

/// Resolve the `set` that a Kotlin assignment `target = value` calls when
/// `target` is an index expression. Returns whether it calls one, whose
/// parameter then takes `value` in place of the target.
pub(super) fn record_indexed_assignment<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
) -> bool {
    ctx.operator_resolutions.remove(&target);
    if let Some((base, _)) = index_target(ctx, target) {
        super::pcla::semi_fix_receiver(ctx, base);
    }
    let stored = super::integer_literal::given_type(ctx, value);
    let Some(write) = IndexedWrite::of(ctx, target, value, stored) else {
        if let Some((base, indices)) = index_target(ctx, target)
            && let InferTy::Resolved(ty) = ctx.access_receiver_ty(target, base)
            && crate::kotlin_view::array_element(ctx.db, ctx.view, ty).is_some()
        {
            let int_ty = ctx.value_type(PrimitiveType::Int);
            super::call::finalize_nested_kotlin_args_against_params(
                ctx,
                &[int_ty],
                false,
                &indices,
            );
        }
        return false;
    };
    let at = reported(ctx, target);
    let selection = write.select(ctx);
    write.settle(ctx, selection, at, WriteKind::Plain, Some(expr));
    true
}

/// The base and the indices of the Kotlin index expression `target`, `a[i]`
/// or `a[i, j]`; `None` for any other expression.
pub(super) fn index_target<'db>(
    ctx: &InferenceContext<'db>,
    target: ExprId<'db>,
) -> Option<(ExprId<'db>, Vec<ExprId<'db>>)> {
    match &ctx.bwsm.body.exprs[target] {
        Expr::Index { base, index } => Some((*base, vec![*index])),
        Expr::Call {
            receiver: Some(base),
            args,
            ..
        } if super::call::is_index_call(ctx, target) => Some((*base, args.to_vec())),
        _ => None,
    }
}

/// Whether an indexed write is a plain assignment (`a[i] = v`) or a
/// write-back (`a[i] += v`, `a[i]++`) whose target was already typed as `get`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum WriteKind {
    /// A plain `a[i] = v` assignment whose `set` owns the target's reports.
    Plain,
    /// A compound assignment or increment whose `get` already reported on the
    /// target, so `set` completes nested arguments without repeating reports.
    WriteBack,
}

/// The `set` call a write through the index expression `target` stands for.
/// The write stores `value`: for `a[i] += v` and `a[i]++`, which store the
/// result of the operator they call, that is the write itself.
pub(super) struct IndexedWrite<'db> {
    target: ExprId<'db>,
    base: ExprId<'db>,
    receiver: InferTy<'db>,
    args: Vec<ExprId<'db>>,
    arg_tys: Vec<InferTy<'db>>,
}

impl<'db> IndexedWrite<'db> {
    /// The write of `value`, of type `stored`, through `target`. `None` when
    /// that is no index expression or stores an array's element, which calls
    /// no function.
    pub(super) fn of(
        ctx: &InferenceContext<'db>,
        target: ExprId<'db>,
        value: ExprId<'db>,
        stored: InferTy<'db>,
    ) -> Option<Self> {
        let (base, indices) = index_target(ctx, target)?;
        let receiver = ctx.access_receiver_ty(target, base);
        if let InferTy::Resolved(ty) = receiver
            && crate::kotlin_view::array_element(ctx.db, ctx.view, ty).is_some()
        {
            return None;
        }
        let mut arg_tys = operator_selection::argument_types(ctx, &indices);
        arg_tys.push(stored);
        let mut args = indices;
        args.push(value);
        Some(Self {
            target,
            base,
            receiver,
            args,
            arg_tys,
        })
    }

    fn call(&self) -> ReceiverCall<'_, 'db> {
        ReceiverCall {
            expr_id: self.target,
            method_name: ConventionName::Set.as_str(),
            args: &self.args,
            arg_tys: &self.arg_tys,
            type_args: &[],
            pass: super::call::Pass::Final,
        }
    }

    /// The function the write calls.
    pub(super) fn select(&self, ctx: &InferenceContext<'db>) -> Selection<'db> {
        operator_selection::select(ctx, &self.call(), self.base, &self.receiver)
    }

    /// Record the function that `selection`, the write's own, selects at the
    /// write's target and complete its constraint system against its
    /// arguments, or report that it selects none.
    pub(super) fn settle(
        &self,
        ctx: &mut InferenceContext<'db>,
        selection: Selection<'db>,
        at: Reported,
        kind: WriteKind,
        recorded_as: Option<ExprId<'db>>,
    ) {
        match selection {
            Selection::Unique(function) => {
                if let Some(range) = super::pcla::unfixed_explicit_receiver(ctx, self.base) {
                    super::pcla::report_stub_receiver(ctx, range);
                }
                if let Some(resolved) = function.resolved_name() {
                    crate::java_nullability::check_enhanced_dispatch_receiver(
                        ctx,
                        self.target,
                        self.base,
                        &self.receiver,
                        &crate::java_nullability::SelectedReceiverTarget {
                            resolved,
                            member_name: ConventionName::Set.as_str(),
                            arity: self.args.len(),
                            is_property: false,
                        },
                    );
                }
                function.settle_arguments(ctx, &self.call());
                record(ctx, self.target, &function);
                let call = self.call();
                let _ = type_selected_preserving_target(
                    ctx,
                    &call,
                    &self.receiver,
                    *function,
                    None,
                    matches!(kind, WriteKind::Plain),
                    recorded_as,
                );
            }
            selection => {
                operator_report::report(ctx, &self.call(), &self.receiver, &selection, at);
            }
        }
    }
}

/// Report that the operator `call` stands for selects no one function, where
/// kotlinc does.
pub(super) fn report_at_operator<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: &InferTy<'db>,
    selection: &Selection<'db>,
) {
    let at = reported(ctx, call.expr_id);
    operator_report::report(ctx, call, receiver, selection, at);
}

/// Where kotlinc reports what the operator `expr` calls: a missing `get` or
/// `set` at the brackets of the index expression, an assignment operator
/// without its modifier at the whole assignment, and anything else at
/// [`operator_range`].
fn reported<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Reported {
    let mut at = Reported::at(operator_range(ctx, expr));
    let whole = ctx.expr_diagnostic_range(expr);
    if matches!(ctx.bwsm.body.exprs[expr], Expr::CompoundAssign { .. }) {
        at.modifier = whole;
    }
    if let Some((base, _)) = index_target(ctx, expr)
        && let Some(open) = token_range(ctx, expr, Some(base), "[")
    {
        at.unresolved = TextRange::new(open.start(), whole.end());
    }
    at
}

/// Where kotlinc reports the operator of the Kotlin expression `expr`: its
/// token when it follows an operand, and otherwise the whole expression,
/// which a prefix operator starts and an index expression is.
pub(super) fn operator_range<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> TextRange {
    let (before, symbol) = match &ctx.bwsm.body.exprs[expr] {
        Expr::BinaryOp { lhs, op, .. } => (
            Some(*lhs),
            match op {
                BinaryOp::In => "in",
                BinaryOp::NotIn => "!in",
                op => super::flow::binary_symbol(*op),
            },
        ),
        Expr::WhenIn { negated, .. } => (None, if *negated { "!in" } else { "in" }),
        // An assignment a compiler plugin turns into a call.
        Expr::Assign { target, .. } => (Some(*target), "="),
        Expr::CompoundAssign { target, op, .. } => (
            Some(*target),
            match op {
                BinaryOp::Add => "+=",
                BinaryOp::Sub => "-=",
                BinaryOp::Mul => "*=",
                BinaryOp::Div => "/=",
                BinaryOp::Mod => "%=",
                _ => return ctx.expr_diagnostic_range(expr),
            },
        ),
        Expr::PostIncrement { target } => (Some(*target), "++"),
        Expr::PostDecrement { target } => (Some(*target), "--"),
        Expr::Call {
            receiver,
            method_name,
            ..
        } if !super::call::is_index_call(ctx, expr) => (
            *receiver,
            if ConventionName::from_name(method_name) == Some(ConventionName::RangeUntil) {
                "..<"
            } else {
                ".."
            },
        ),
        _ => return ctx.expr_diagnostic_range(expr),
    };
    token_range(ctx, expr, before, symbol).unwrap_or_else(|| ctx.expr_diagnostic_range(expr))
}

/// The range of `symbol` in the Kotlin expression `outer`, after its operand
/// `before` or at its start: what follows blanks, comments and the
/// parentheses that close around the operand. `None` when another token does.
fn token_range<'db>(
    ctx: &InferenceContext<'db>,
    outer: ExprId<'db>,
    before: Option<ExprId<'db>>,
    symbol: &str,
) -> Option<TextRange> {
    let whole = ctx.expr_diagnostic_range(outer);
    let start = before.map_or(whole.start(), |operand| ctx.expr_range(operand).end());
    let green = vlie_hir::body_syntax(ctx.db, ctx.func)?;
    let root = vlie_parser::SyntaxNode::new_root(green);
    if start >= whole.end() {
        return None;
    }
    let span = TextRange::new(start, whole.end());
    if !root.text_range().contains_range(span) {
        return None;
    }
    let mut tok = vlie_parser::positioning::token_at_offset(&root, start).right_biased()?;
    while tok.text_range().start() < whole.end() {
        if tok.kind().is_trivia() || tok.kind() == SyntaxKind::R_PAREN {
            tok = tok.next_token()?;
            continue;
        }
        let at = tok.text_range().start().max(start);
        let mut rest = symbol;
        let mut cur = Some(tok);
        while !rest.is_empty() {
            let t = cur.take()?;
            let text = if t.text_range().start() < start {
                let offset = usize::from(start - t.text_range().start());
                t.text().get(offset..)?
            } else {
                t.text()
            };
            if let Some(after) = rest.strip_prefix(text) {
                rest = after;
                cur = t.next_token();
            } else if text.starts_with(rest) {
                rest = "";
            } else {
                return None;
            }
        }
        let end = at + TextSize::of(symbol);
        return (end <= whole.end()).then_some(TextRange::new(at, end));
    }
    None
}

/// Whether the call of `convention` on `receiver` with the arguments `args`
/// is one the walk types itself ([`super::flow::binary_op_combine`],
/// [`built_in_sign`]):
/// a concatenation, arithmetic on two numbers of the same signedness, or on
/// a `Char`, the sign and the increment of a number, the negation of a
/// `Boolean`, and a comparison of two operands of one such kind. A member
/// wins over an extension, so no declaration in scope changes its meaning.
pub(super) fn is_built_in<'db>(
    ctx: &InferenceContext<'db>,
    convention: ConventionName,
    receiver: &InferTy<'db>,
    args: &[ExprId<'db>],
) -> bool {
    use ConventionName as C;
    use PrimitiveType as P;
    let db = ctx.db;
    let is_nullable = |ty: &InferTy<'db>| {
        matches!(
            ty,
            InferTy::Resolved(ty) if ty.nullability(db) == vlie_types::Nullability::Nullable
        )
    };
    if is_nullable(receiver) {
        return false;
    }
    let arg = args.first().map(|&arg| ctx.expr_ty(arg));
    let left = number(db, receiver);
    let is_arithmetic = |ty: Option<P>| ty.is_some_and(|ty| !matches!(ty, P::Boolean | P::Char));
    match (convention, arg.as_ref()) {
        (C::Plus, _) if matches!(receiver, InferTy::Resolved(ty) if is_string(db, *ty)) => true,
        (C::Plus | C::Minus | C::Times | C::Div | C::Rem, Some(arg)) if !is_nullable(arg) => {
            let right = number(db, arg);
            match left {
                Some(P::Char) => match convention {
                    C::Plus => right == Some(P::Int),
                    C::Minus => matches!(right, Some(P::Int | P::Char)),
                    _ => false,
                },
                left if is_arithmetic(left) => is_arithmetic(right),
                _ => is_unsigned(db, receiver) && is_unsigned(db, arg),
            }
        }
        (C::UnaryPlus | C::UnaryMinus, _) => is_arithmetic(left),
        (C::Not, _) => left == Some(P::Boolean),
        (C::Inc | C::Dec, _) => {
            left.is_some_and(|ty| ty != P::Boolean) || is_unsigned(db, receiver)
        }
        (C::CompareTo, Some(arg)) if !is_nullable(arg) => {
            let text =
                |ty: &InferTy<'db>| matches!(ty, InferTy::Resolved(ty) if is_string(db, *ty));
            let right = number(db, arg);
            (text(receiver) && text(arg))
                || (is_unsigned(db, receiver) && is_unsigned(db, arg))
                || if is_arithmetic(left) {
                    is_arithmetic(right)
                } else {
                    left.is_some() && left == right
                }
        }
        _ => false,
    }
}

/// A built-in arithmetic member is selected by the operand types, using
/// the same promotion rules as the value inference of the operator.
fn arithmetic_signature<'db>(
    ctx: &InferenceContext<'db>,
    convention: ConventionName,
    receiver: &InferTy<'db>,
    args: &[ExprId<'db>],
) -> Option<(Type<'db>, Type<'db>)> {
    let op = match convention {
        ConventionName::Plus => BinaryOp::Add,
        ConventionName::Minus => BinaryOp::Sub,
        ConventionName::Times => BinaryOp::Mul,
        ConventionName::Div => BinaryOp::Div,
        ConventionName::Rem => BinaryOp::Mod,
        _ => return None,
    };
    let [arg] = args else { return None };
    let argument = ctx.expr_ty(*arg);
    if let (InferTy::Resolved(left), InferTy::Resolved(right)) = (receiver, &argument)
        && let Some(result) =
            crate::kotlin_view::unsigned_arithmetic_result(ctx.db, ctx.view, *left, *right)
    {
        return Some((
            right.with_top_nullability(ctx.db, vlie_types::Nullability::NotNull),
            result,
        ));
    }
    let left = super::flow::kotlin_number_operand(ctx, receiver)?;
    let right = super::flow::kotlin_number_operand(ctx, &argument)?;
    let result = super::flow::kotlin_arithmetic_result(left, right, op)?;
    Some((ctx.value_type(right), ctx.value_type(result)))
}

/// Publish the parameter and result of a selected intrinsic member.
fn record_intrinsic_binary<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    args: &[ExprId<'db>],
    parameter: Type<'db>,
    result: Type<'db>,
) {
    record_intrinsic_signature(ctx, expr, Box::new([parameter]), result);
    ctx.call_arg_targets
        .insert(expr, args.iter().map(|&arg| (arg, parameter)).collect());
}

fn record_intrinsic_signature<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    params: Box<[Type<'db>]>,
    result: Type<'db>,
) {
    let signature = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: None,
            params,
            ret: result,
            suspend: false,
        },
        vlie_types::Nullability::Unknown,
    );
    ctx.intrinsic_signatures.insert(expr, signature);
}

/// Raw FIR folds a sign on an unsuffixed integer literal into the literal
/// itself. Nested signs also fold while the operand remains such a literal.
fn folded_integer_sign<'db>(ctx: &InferenceContext<'db>, mut receiver: ExprId<'db>) -> bool {
    loop {
        match &ctx.bwsm.body.exprs[receiver] {
            Expr::Literal(literal) => return matches!(literal.kind, vlie_hir::LiteralKind::Int(_)),
            Expr::UnaryOp {
                expr: inner,
                op: UnaryOp::Plus | UnaryOp::Neg,
            } => receiver = *inner,
            _ => return false,
        }
    }
}

/// Settle an unstable smart cast of `receiver`, which the operator `expr_id`
/// needs only where no extension takes the declared type.
fn settle_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    convention: ConventionName,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) {
    super::unstable_smartcast::settle_receiver(ctx, receiver, |ctx, declared| {
        super::unstable_smartcast::search(ctx, args, arg_tys, |arg_tys| {
            let call = ReceiverCall {
                expr_id,
                method_name: convention.as_str(),
                args,
                arg_tys,
                type_args: &[],
                pass: super::call::Pass::Final,
            };
            super::extension::takes_receiver(ctx, &call, declared).then_some(())
        })
        .is_some()
    });
}

/// Settle the unstable smart casts of `args`, the operands of a built-in
/// operator ([`is_built_in`]) on `receiver`: a concatenation takes any value,
/// and every other one takes no null.
pub(super) fn settle_built_in_operands<'db>(
    ctx: &mut InferenceContext<'db>,
    convention: ConventionName,
    receiver: &InferTy<'db>,
    args: &[ExprId<'db>],
) {
    let concatenates = convention == ConventionName::Plus
        && matches!(receiver, InferTy::Resolved(ty) if is_string(ctx.db, *ty));
    for &arg in args {
        if concatenates {
            super::unstable_smartcast::settle_in_any_value(ctx, arg);
        } else {
            super::unstable_smartcast::report_needed(ctx, arg);
        }
    }
}

/// Whether `ty` is `kotlin.String` or `java.lang.String`.
pub(super) fn is_string<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    base.is(db, vlie_salsa::WellKnownType::JavaLangString)
        || vlie_def::kotlin_builtin_type_id(db, "String") == Some(*base)
}

/// The type of the Kotlin prefix `+` or `-` on the built-in operand `ty`:
/// `Int` for a `Byte` or a `Short`, as `kotlin.Byte.unaryMinus` declares,
/// and the operand's own type otherwise.
pub(super) fn built_in_sign<'db>(ctx: &InferenceContext<'db>, ty: InferTy<'db>) -> InferTy<'db> {
    match number(ctx.db, &ty) {
        Some(PrimitiveType::Byte | PrimitiveType::Short) => {
            InferTy::Resolved(ctx.value_type(PrimitiveType::Int))
        }
        _ => ty,
    }
}

/// The primitive that the number, `Char` or `Boolean` type `ty` stands for,
/// as a Kotlin class, a Java type or a literal.
pub(super) fn number<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> Option<PrimitiveType> {
    super::flow::unboxed_primitive_infer(db, ty).or_else(|| match ty {
        InferTy::Resolved(ty) => crate::kotlin_view::primitive_of_kotlin_class(db, *ty),
        _ => None,
    })
}

/// Whether `ty` is an unsigned integer class.
fn is_unsigned<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    matches!(ty, InferTy::Resolved(ty) if crate::kotlin_view::unsigned_name(db, *ty).is_some())
}
