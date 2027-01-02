// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes conventional operators, indexed writes and comparison results.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::ConventionName;
use vlie_type_model::{InferTy, PrimitiveType, Type};

use vlie_inference_context::context::{Expected, InferenceContext};

use vlie_inference_context::expression_walk::{Step, sched_child_with_expected};

use crate::operator_overload_selection::{self, Selected, Selection};
use crate::operator_report::{self, Reported};
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::operator_candidate_shapes::is_unknown;

/// The convention the Kotlin binary operator `op` calls, and whether its
/// left operand receives the call: `a + b` calls `a.plus(b)`, `a in b`
/// calls `b.contains(a)`. `None` for an operator with no convention call
/// whose result reaches the expression's type; a comparison reads only the
/// sign of `compareTo`, which kotlinc types without reading its return type.
use vlie_inference_context::utils::is_string;
use vlie_inference_context::utils::number;
pub use vlie_inference_invocation_checks::operator_diagnostic_range::operator_range;
use vlie_inference_operand_attribution::operator_argument_shapes::arithmetic_signature;
use vlie_inference_operand_attribution::operator_argument_shapes::left_receiver_convention;
use vlie_inference_operand_attribution::operator_argument_shapes::token_range;
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::WriteKind;
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::built_in_sign;
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::folded_integer_sign;
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::record_intrinsic_signature;
pub use vlie_inference_type_attribution::intrinsic_operator_attribution::index_target;
pub use vlie_inference_type_attribution::intrinsic_operator_attribution::is_built_in;
use vlie_inference_type_attribution::intrinsic_operator_attribution::record_intrinsic_binary;

/// The `set` call a write through the index expression `target` stands for.
/// The write stores `value`: for `a[i] += v` and `a[i]++`, which store the
/// result of the operator they call, that is the write itself.
pub struct IndexedWrite<'db> {
    pub target: ExprId<'db>,
    pub base: ExprId<'db>,
    pub receiver: InferTy<'db>,
    pub args: Vec<ExprId<'db>>,
    pub arg_tys: Vec<InferTy<'db>>,
}

impl<'db> IndexedWrite<'db> {
    /// The write of `value`, of type `stored`, through `target`. `None` when
    /// that is no index expression or stores an array's element, which calls
    /// no function.
    pub fn of(
        ctx: &InferenceContext<'db>,
        target: ExprId<'db>,
        value: ExprId<'db>,
        stored: InferTy<'db>,
    ) -> Option<Self> {
        let (base, indices) = index_target(ctx, target)?;
        let receiver = ctx.access_receiver_ty(target, base);
        if let InferTy::Resolved(ty) = receiver
            && vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, ty).is_some()
        {
            return None;
        }
        let mut arg_tys = operator_overload_selection::argument_types(ctx, &indices);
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
            pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
        }
    }

    /// The function the write calls.
    pub fn select<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
    ) -> Selection<'db> {
        operator_overload_selection::select::<Walk>(ctx, &self.call(), self.base, &self.receiver)
    }

    /// Record the function that `selection`, the write's own, selects at the
    /// write's target and complete its constraint system against its
    /// arguments, or report that it selects none.
    pub fn settle<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &mut InferenceContext<'db>,
        selection: Selection<'db>,
        at: Reported,
        kind: WriteKind,
        recorded_as: Option<ExprId<'db>>,
    ) {
        match selection {
            Selection::Unique(function) => {
                if let Some(range) =
                    vlie_inference_context::pcla::unfixed_explicit_receiver(ctx, self.base)
                {
                    vlie_inference_context::pcla::report_stub_receiver(ctx, range);
                }
                if let Some(resolved) = function.resolved_name() {
                    vlie_inference_nullability_kotlin::check_enhanced_dispatch_receiver(
                        ctx,
                        self.target,
                        self.base,
                        &self.receiver,
                        &vlie_inference_nullability_kotlin::SelectedReceiverTarget {
                            resolved,
                            member_name: ConventionName::Set.as_str(),
                            arity: self.args.len(),
                            is_property: false,
                        },
                    );
                }
                function.settle_arguments::<Walk>(ctx, &self.call());
                record(ctx, self.target, &function);
                let call = self.call();
                let _ = type_selected_preserving_target::<Walk>(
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
                operator_report::report::<Walk>(ctx, &self.call(), &self.receiver, &selection, at);
            }
        }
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
    let result = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, result);
    if result.has_error(ctx.db) || result.has_solver_state(ctx.db) {
        return;
    }
    let range = operator_range(ctx, expr_id);
    if range.is_empty()
        || vlie_type_views::kotlin_view::primitive_of(ctx.db, result) == Some(PrimitiveType::Int)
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
        vlie_inference_call_selection::kotlin_call_diagnostics::report_kotlin_overload(
            ctx,
            DiagnosticKind::KOperatorModifierRequired,
            range,
            ConventionName::CompareTo.as_str(),
        );
    }
}

/// The type of the Kotlin operator expression `expr_id` as the call
/// `receiver.convention(args)` it stands for, its resolution recorded at
/// `expr_id`: an error type when the call selects no one function, which is
/// reported at the operator. `None`, leaving the operator to its own typing,
/// when the receiver's type is unknown or when the walk types the operator
/// itself ([`is_built_in`]).
pub fn infer_operator_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    convention: ConventionName,
    args: &[ExprId<'db>],
) -> Option<InferTy<'db>> {
    let arg_tys = operator_overload_selection::argument_types(ctx, args);
    infer_with_types::<Walk>(ctx, expr_id, receiver, convention, args, &arg_tys)
}

/// Type the condition `in container` or `!in container` of a `when` as the
/// call of `contains` with `subject`, which the entries before this one can
/// have smart cast: past `null ->` the subject isn't null.
pub fn infer_when_in<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    subject: ExprId<'db>,
    container: ExprId<'db>,
) {
    let mut subject_ty = operator_overload_selection::argument_types(ctx, &[subject]);
    if let [InferTy::Resolved(ty)] = &mut subject_ty[..]
        && let Some(target) =
            vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<Walk>(
                ctx, subject,
            )
    {
        *ty = ctx.refinements.narrowed_type_target(&target, *ty, ctx.db);
    }
    let contains = ConventionName::Contains;
    infer_with_types::<Walk>(ctx, expr_id, container, contains, &[subject], &subject_ty);
}

/// [`infer_operator_call`] with arguments of the types `arg_tys`.
fn infer_with_types<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
    settle_receiver::<Walk>(ctx, expr_id, receiver, convention, args, arg_tys);
    let receiver_ty = ctx.access_receiver_ty(expr_id, receiver);
    if is_unknown(ctx.db, &receiver_ty) {
        return None;
    }
    if is_built_in(ctx, convention, &receiver_ty, args) {
        vlie_inference_nullability_kotlin::check_enhanced_builtin_operator_receiver(
            ctx,
            receiver,
            &receiver_ty,
        );
        if convention == ConventionName::Plus
            && let InferTy::Resolved(text) = receiver_ty
            && is_string(ctx.db, text)
        {
            let any_nullable = vlie_type_views::kotlin_view::top_class(ctx.db, ctx.view)
                .with_top_nullability(ctx.db, vlie_type_model::Nullability::Nullable);
            vlie_inference_call_completion::call_result_completion::finalize_nested_kotlin_args_against_params::<Walk>(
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
                    text.with_top_nullability(ctx.db, vlie_type_model::Nullability::NotNull),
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
        pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
    };
    match operator_overload_selection::select::<Walk>(ctx, &call, receiver, &receiver_ty) {
        Selection::Unique(function) => {
            if let Some(range) =
                vlie_inference_context::pcla::unfixed_explicit_receiver(ctx, receiver)
            {
                vlie_inference_context::pcla::report_stub_receiver(ctx, range);
            }
            if let Some(resolved) = function.resolved_name() {
                vlie_inference_nullability_kotlin::check_enhanced_dispatch_receiver(
                    ctx,
                    expr_id,
                    receiver,
                    &receiver_ty,
                    &vlie_inference_nullability_kotlin::SelectedReceiverTarget {
                        resolved,
                        member_name: convention.as_str(),
                        arity: args.len(),
                        is_property: false,
                    },
                );
            }
            Some(function.type_call::<Walk>(ctx, &call, &receiver_ty))
        }
        selection => {
            report_at_operator::<Walk>(ctx, &call, &receiver_ty, &selection);
            Some(ctx.error_ty())
        }
    }
}

/// The step of the Kotlin operator `operator` once the operand that receives
/// its call is typed: schedule the callback operand with the type the called
/// function's parameter gives it, as a named call schedules an argument.
pub fn post_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    operator: ExprId<'db>,
) {
    let (receiver, callback, conventions) = match ctx.bwsm.body.exprs[operator] {
        Expr::Index { base, index } => (base, index, [Some(ConventionName::Get.as_str()), None]),
        Expr::BinaryOp { lhs, rhs, op } => {
            use vlie_inference_context::utils::{Receives, binary_convention};
            // A contains call receives the right operand, while the callback
            // on its left is the argument, just as ordinary attribution reads it.
            match binary_convention(op) {
                Some((convention, Receives::Right)) => {
                    (rhs, lhs, [Some(convention.as_str()), None])
                }
                Some((convention, Receives::Left)) => (lhs, rhs, [Some(convention.as_str()), None]),
                None => (
                    lhs,
                    rhs,
                    [
                        left_receiver_convention(op).map(ConventionName::as_str),
                        None,
                    ],
                ),
            }
        }
        Expr::CompoundAssign { target, value, op } => {
            let (assign, plain) = crate::assign_operator::operator_names(op).unzip();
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
    vlie_inference_context::pcla::semi_fix_receiver(ctx, receiver);
    let receiver_ty = ctx.expr_ty(receiver);
    let args = [callback];
    let expected = conventions.into_iter().flatten().find_map(|name| {
        let signature = crate::lambda_and_constructor_scheduling::resolve_call_signature::<Walk>(
            ctx,
            operator,
            Some(&receiver_ty),
            name,
            &args,
            &[None],
        );
        let disagree = vlie_inference_call_completion::invocation_and_lambda_attribution::positions_candidates_disagree_on::<Walk>(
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
                if !disagrees || !vlie_inference_receiver_lookup::callback_signatures::takes_inputs_from_target(ctx, callback)
                {
                    return None;
                }
                vlie_inference_call_completion::invocation_and_lambda_attribution::chosen_expected_types::<Walk>(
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

/// Record `function` as the one the Kotlin operator `expr_id` calls.
pub fn record<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    function: &Selected<'db>,
) {
    if let Some(member) = function.member(ctx) {
        ctx.operator_resolutions.insert(expr_id, member);
    }
}

/// Record the function the Kotlin operator `expr_id` calls as
/// `receiver.convention(args)`, for an operator whose expression doesn't take
/// its type from it. Nothing is recorded when an operand's type is unknown,
/// when the operator is one a built-in class declares ([`is_built_in`]), or
/// when the call selects no one function, which is reported at the operator.
pub(crate) fn record_function<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    convention: ConventionName,
    args: &[ExprId<'db>],
) {
    ctx.operator_resolutions.remove(&expr_id);
    vlie_inference_context::pcla::semi_fix_receiver(ctx, receiver);
    let receiver_ty = ctx.access_receiver_ty(expr_id, receiver);
    if is_unknown(ctx.db, &receiver_ty) {
        return;
    }
    if is_built_in(ctx, convention, &receiver_ty, args) {
        vlie_inference_nullability_kotlin::check_enhanced_builtin_operator_receiver(
            ctx,
            receiver,
            &receiver_ty,
        );
        settle_built_in_operands(ctx, convention, &receiver_ty, args);
        return;
    }
    let arg_tys = operator_overload_selection::argument_types(ctx, args);
    let call = ReceiverCall {
        expr_id,
        method_name: convention.as_str(),
        args,
        arg_tys: &arg_tys,
        type_args: &[],
        pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
    };
    match operator_overload_selection::select::<Walk>(ctx, &call, receiver, &receiver_ty) {
        Selection::Unique(function) => {
            if let Some(range) =
                vlie_inference_context::pcla::unfixed_explicit_receiver(ctx, receiver)
            {
                vlie_inference_context::pcla::report_stub_receiver(ctx, range);
            }
            if let Some(resolved) = function.resolved_name() {
                vlie_inference_nullability_kotlin::check_enhanced_dispatch_receiver(
                    ctx,
                    expr_id,
                    receiver,
                    &receiver_ty,
                    &vlie_inference_nullability_kotlin::SelectedReceiverTarget {
                        resolved,
                        member_name: convention.as_str(),
                        arity: args.len(),
                        is_property: false,
                    },
                );
            }
            function.settle_arguments::<Walk>(ctx, &call);
            record(ctx, expr_id, &function);
            if convention == ConventionName::CompareTo {
                let java = operator_overload_selection::is_java_method(ctx, &function);
                let result = result_type::<Walk>(ctx, &call, &receiver_ty, *function);
                check_comparison_result(ctx, expr_id, &result, java);
            }
        }
        selection => report_at_operator::<Walk>(ctx, &call, &receiver_ty, &selection),
    }
}

/// Resolve the `inc` or `dec`, `convention`, that the Kotlin operator
/// `expr_id` calls on `target`, and the `set` that stores its result when
/// `target` is an index expression. Returns the type of that result, `None`
/// when no function gives it one.
pub fn record_increment<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        crate::statement_attribution::check_unsafe_operator::<Walk>(
            ctx, expr_id, convention, target, &target_ty,
        );
        if ctx.record_lowering_facts {
            let result = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &target_ty)
                .with_top_nullability(ctx.db, vlie_type_model::Nullability::NotNull);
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
            pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
        };
        match operator_overload_selection::select::<Walk>(ctx, &call, target, &target_ty) {
            Selection::Unique(function) => {
                if let Some(range) =
                    vlie_inference_context::pcla::unfixed_explicit_receiver(ctx, target)
                {
                    vlie_inference_context::pcla::report_stub_receiver(ctx, range);
                }
                let function = function
                    .settle_update_receiver::<Walk>(ctx, &call, target)
                    .unwrap_or(function);
                let target_ty = ctx.expr_ty(target);
                crate::statement_attribution::check_unsafe_operator::<Walk>(
                    ctx, expr_id, convention, target, &target_ty,
                );
                if let Some(resolved) = function.resolved_name() {
                    vlie_inference_nullability_kotlin::check_enhanced_dispatch_receiver(
                        ctx,
                        expr_id,
                        target,
                        &target_ty,
                        &vlie_inference_nullability_kotlin::SelectedReceiverTarget {
                            resolved,
                            member_name: convention.as_str(),
                            arity: 0,
                            is_property: false,
                        },
                    );
                }
                record(ctx, expr_id, &function);
                result_type::<Walk>(ctx, &call, &target_ty, *function)
            }
            selection => {
                report_at_operator::<Walk>(ctx, &call, &target_ty, &selection);
                return None;
            }
        }
    };
    if let Some(write) = IndexedWrite::of(ctx, target, expr_id, stored.clone()) {
        let at = Reported::at(ctx.expr_diagnostic_range(expr_id));
        let selection = write.select::<Walk>(ctx);
        write.settle::<Walk>(ctx, selection, at, WriteKind::WriteBack, None);
    }
    Some(stored)
}

/// Resolve the `set` that a Kotlin assignment `target = value` calls when
/// `target` is an index expression. Returns whether it calls one, whose
/// parameter then takes `value` in place of the target.
pub fn record_indexed_assignment<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
) -> bool {
    ctx.operator_resolutions.remove(&target);
    if let Some((base, _)) = index_target(ctx, target) {
        vlie_inference_context::pcla::semi_fix_receiver(ctx, base);
    }
    let stored = vlie_inference_expression_disambiguation::integer_literal::given_type(ctx, value);
    let Some(write) = IndexedWrite::of(ctx, target, value, stored) else {
        if let Some((base, indices)) = index_target(ctx, target)
            && let InferTy::Resolved(ty) = ctx.access_receiver_ty(target, base)
            && vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, ty).is_some()
        {
            let int_ty = ctx.value_type(PrimitiveType::Int);
            vlie_inference_call_completion::call_result_completion::finalize_nested_kotlin_args_against_params::<Walk>(
                ctx,
                &[int_ty],
                false,
                &indices,
            );
        }
        return false;
    };
    let at = reported(ctx, target);
    let selection = write.select::<Walk>(ctx);
    write.settle::<Walk>(ctx, selection, at, WriteKind::Plain, Some(expr));
    true
}

/// Report that the operator `call` stands for selects no one function, where
/// kotlinc does.
pub fn report_at_operator<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: &InferTy<'db>,
    selection: &Selection<'db>,
) {
    let at = reported(ctx, call.expr_id);
    operator_report::report::<Walk>(ctx, call, receiver, selection, at);
}

/// Where kotlinc reports what the operator `expr` calls: a missing `get` or
/// `set` at the brackets of the index expression, an assignment operator
/// without its modifier at the whole assignment, and anything else at
/// [`operator_range`].
pub fn reported<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Reported {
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

/// The type `function` gives `call` on a value of type `receiver`, for an
/// operator that stores its result: nothing is recorded or reported for it.
pub fn result_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: &InferTy<'db>,
    function: Selected<'db>,
) -> InferTy<'db> {
    type_selected_preserving_target::<Walk>(ctx, call, receiver, function, None, false, None)
}

/// Like [`result_type`], with an expected `return_target` so result-dependent
/// generic value operators (`a += b` desugared to `a = a.plus(b)`) infer
/// against the same target type they were probed with.
pub fn result_type_with_target<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: &InferTy<'db>,
    function: Selected<'db>,
    return_target: Option<Type<'db>>,
) -> InferTy<'db> {
    type_selected_preserving_target::<Walk>(
        ctx,
        call,
        receiver,
        function,
        return_target,
        false,
        None,
    )
}

/// A Kotlin indexed write is a `set` call. Its receiver and indices have
/// already been attributed, and the selected parameter supplies the value
/// target, including function inputs of a lambda stored in a collection.
pub fn schedule_indexed_value<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        && let Some(element) = vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, ty)
    {
        sched_child_with_expected(stack, value, Expected::Type(InferTy::Resolved(element)));
        return;
    }
    let mut known = args
        .iter()
        .map(|&arg| {
            Some(vlie_inference_receiver_lookup::overload_inputs::arg_type(
                ctx,
                &ctx.expr_ty(arg),
            ))
        })
        .collect::<Vec<_>>();
    known.push(None);
    args.push(value);
    let expected = crate::lambda_and_constructor_scheduling::resolve_call_signature::<Walk>(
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

/// Settle the unstable smart casts of `args`, the operands of a built-in
/// operator ([`is_built_in`]) on `receiver`: a concatenation takes any value,
/// and every other one takes no null.
pub fn settle_built_in_operands<'db>(
    ctx: &mut InferenceContext<'db>,
    convention: ConventionName,
    receiver: &InferTy<'db>,
    args: &[ExprId<'db>],
) {
    let concatenates = convention == ConventionName::Plus
        && matches!(receiver, InferTy::Resolved(ty) if is_string(ctx.db, *ty));
    for &arg in args {
        if concatenates {
            vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(ctx, arg);
        } else {
            vlie_inference_call_selection::unstable_smartcast::report_needed(ctx, arg);
        }
    }
}

/// Settle an unstable smart cast of `receiver`, which the operator `expr_id`
/// needs only where no extension takes the declared type.
pub fn settle_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    convention: ConventionName,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) {
    vlie_inference_call_selection::unstable_smartcast::settle_receiver(
        ctx,
        receiver,
        |ctx, declared| {
            vlie_inference_call_selection::unstable_smartcast::search(
                ctx,
                args,
                arg_tys,
                |arg_tys| {
                    let call = ReceiverCall {
                        expr_id,
                        method_name: convention.as_str(),
                        args,
                        arg_tys,
                        type_args: &[],
                        pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
                    };
                    vlie_inference_call_completion::extension_applicability::takes_receiver::<Walk>(
                        ctx, &call, declared,
                    )
                    .then_some(())
                },
            )
            .is_some()
        },
    );
}

/// Type `call` as a call of `function` on `receiver` under `return_target`
/// (or `Expected::Nothing` when `None`) without overwriting the target
/// expression's recorded `call_resolutions` or `method_type_args`. When
/// `keep_diagnostics` is `false`, any diagnostics emitted during the call are
/// truncated so write-backs and probes do not repeat reports already emitted
/// for the read.
fn type_selected_preserving_target<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
    let ty = function.type_call::<Walk>(ctx, call, receiver);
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
