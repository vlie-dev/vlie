// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes the configured Kotlin assignment plugin's operator call.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{CompoundAssignOperator, ExprId};

use crate::{operator_attribution, operator_overload_selection};
use vlie_inference_context::context::InferenceContext;

use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;

use crate::operator_overload_selection::Selection;
use vlie_inference_receiver_lookup::assignment_plugin_configuration::ASSIGN;
use vlie_inference_receiver_lookup::assignment_plugin_configuration::written;
use vlie_inference_receiver_lookup::operator_candidate_shapes::Inapplicable;
use vlie_inference_type_attribution::operator_lookup_result::Miss;

/// Type the assignment `expr_id` as the call of `assign` on `target` with
/// `value`, which has to return `Unit`.
pub fn infer_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
) {
    // The property is read and never written.
    ctx.java_properties.remove(&written(ctx, target));
    let receiver = ctx.expr_ty(target);
    let args = [value];
    let arg_tys = operator_overload_selection::argument_types(ctx, &args);
    let call = ReceiverCall {
        expr_id,
        method_name: ASSIGN,
        args: &args,
        arg_tys: &arg_tys,
        type_args: &[],
        pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
    };
    let selection =
        operator_overload_selection::select_function::<Walk>(ctx, &call, target, &receiver);
    let function = match selection {
        Selection::Unique(function) => function,
        // An operator leaves its one member's arguments to the check of the
        // operand; the value of an assignment has no other check.
        Selection::Absent(Miss::Arguments(Inapplicable::OneMember)) => {
            if vlie_inference_call_selection::kotlin_call_diagnostics::kt_arguments_are_judged::<Walk>(
                ctx, &args, &arg_tys,
            ) {
                let range = operator_attribution::operator_range(ctx, expr_id);
                vlie_inference_call_selection::kotlin_call_diagnostics::report_kotlin_overload(
                    ctx,
                    DiagnosticKind::KInapplicableCandidate,
                    range,
                    ASSIGN,
                );
            }
            return;
        }
        selection => {
            operator_attribution::report_at_operator::<Walk>(ctx, &call, &receiver, &selection);
            return;
        }
    };
    // Flow analysis reads this: the assignment calls an assignment operator
    // and writes nothing.
    ctx.compound_assign_operators
        .insert(expr_id, CompoundAssignOperator::Assign);
    function.settle_arguments::<Walk>(ctx, &call);
    operator_attribution::record(ctx, expr_id, &function);
    let result = operator_attribution::result_type::<Walk>(ctx, &call, &receiver, *function);
    if operator_overload_selection::is_unknown(ctx.db, &result) {
        return;
    }
    let result = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &result);
    if !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, result) {
        let range = operator_attribution::operator_range(ctx, expr_id);
        let found = ctx.type_printer().display_type(result);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KAssignmentOperatorReturnsUnit,
            range,
            [SmolStr::new_static(ASSIGN), SmolStr::new(found)],
        ));
    }
}
