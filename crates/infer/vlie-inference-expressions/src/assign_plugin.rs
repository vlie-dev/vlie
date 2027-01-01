// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `assign_plugin` in `vlie-inference-expressions`.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{CompoundAssignOperator, ExprId};

use crate::{operator_call, operator_selection};
use vlie_inference_context::context::InferenceContext;

use vlie_inference_functional::call::ReceiverCall;

use crate::operator_selection::Selection;
use vlie_inference_receiver_lookup::assign_plugin::ASSIGN;
use vlie_inference_receiver_lookup::assign_plugin::written;
use vlie_inference_receiver_lookup::operator_selection::Inapplicable;
use vlie_inference_type_attribution::operator_selection::Miss;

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
    let arg_tys = operator_selection::argument_types(ctx, &args);
    let call = ReceiverCall {
        expr_id,
        method_name: ASSIGN,
        args: &args,
        arg_tys: &arg_tys,
        type_args: &[],
        pass: vlie_inference_type_attribution::call::Pass::Final,
    };
    let selection = operator_selection::select_function::<Walk>(ctx, &call, target, &receiver);
    let function = match selection {
        Selection::Unique(function) => function,
        // An operator leaves its one member's arguments to the check of the
        // operand; the value of an assignment has no other check.
        Selection::Absent(Miss::Arguments(Inapplicable::OneMember)) => {
            if vlie_inference_call_completion_kotlin::kotlin_call_diagnostics::kt_arguments_are_judged::<Walk>(
                ctx, &args, &arg_tys,
            ) {
                let range = operator_call::operator_range(ctx, expr_id);
                vlie_inference_call_completion_kotlin::kotlin_call_diagnostics::report_kotlin_overload(
                    ctx,
                    DiagnosticKind::KInapplicableCandidate,
                    range,
                    ASSIGN,
                );
            }
            return;
        }
        selection => {
            operator_call::report_at_operator::<Walk>(ctx, &call, &receiver, &selection);
            return;
        }
    };
    // Flow analysis reads this: the assignment calls an assignment operator
    // and writes nothing.
    ctx.compound_assign_operators
        .insert(expr_id, CompoundAssignOperator::Assign);
    function.settle_arguments::<Walk>(ctx, &call);
    operator_call::record(ctx, expr_id, &function);
    let result = operator_call::result_type::<Walk>(ctx, &call, &receiver, *function);
    if operator_selection::is_unknown(ctx.db, &result) {
        return;
    }
    let result = vlie_inference_receiver_lookup::overload::arg_type(ctx, &result);
    if !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, result) {
        let range = operator_call::operator_range(ctx, expr_id);
        let found = ctx.type_printer().display_type(result);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KAssignmentOperatorReturnsUnit,
            range,
            [SmolStr::new_static(ASSIGN), SmolStr::new(found)],
        ));
    }
}
