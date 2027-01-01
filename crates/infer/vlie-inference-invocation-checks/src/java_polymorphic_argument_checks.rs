// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks polymorphic Java arguments against the selected invocation.

use vlie_hir_queries::ExprId;
use vlie_type_model::InferTy;

use vlie_inference_context::context::InferenceContext;

/// Schedules the Java invocation `expr_id` in the walk: its outer instance
/// and receiver, each a standalone expression (JLS 15.12, 8.8.7.1), then each
/// argument with no target, then the invocation itself. No argument is typed
/// against a candidate's parameter before one is chosen (JLS 15.12.2.2): an
/// implicitly typed lambda's body waits for the check phase, and a nested
/// generic invocation keeps its inference context open for this one.
use vlie_inference_functional::java_poly_arguments::is_poly;
use vlie_inference_functional::java_poly_arguments::split_leaves;

/// Closes any poly argument (generic invocation, diamond creation, or
/// conditional/switch holding one) passed to a signature-polymorphic
/// invocation against `java.lang.Object` so its inference finishes and
/// records its resolved type instead of staying open as `Error` (JLS 15.12.3).
pub fn check_polymorphic_arguments<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    args: &[ExprId<'db>],
) {
    let object = vlie_inference_context::utils::object_type(ctx.db, ctx.view);
    for &arg in args {
        let leaves = split_leaves(ctx, arg);
        let split = leaves.len() > 1 || leaves.first() != Some(&arg);
        for leaf in leaves {
            if is_poly(ctx, leaf) {
                crate::receiver_and_constructor_selection::retype_and_record_poly_argument::<Walk>(
                    ctx, leaf, object,
                );
            }
        }
        if split
            && vlie_inference_type_attribution::application_diagnostics::met_by_form(ctx, arg)
            && !object.has_error(ctx.db)
        {
            ctx.in_progress.record_expr(arg, InferTy::Resolved(object));
        }
    }
}
