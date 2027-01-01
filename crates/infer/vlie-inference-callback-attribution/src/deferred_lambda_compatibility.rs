// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks whether a deferred lambda is compatible with a candidate's expected functional target.

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::InferTy;

use vlie_inference_context::context::InferenceContext;

/// Whether the Kotlin initializer `init` is a lambda whose type `init_ty` is
/// still the variable Case C deferred it with, and `declared` an interface no
/// Kotlin lambda converts to, a Kotlin one declared without `fun`: reports
/// the mismatch at the lambda (K08001) and leaves the variable unbound, since
/// binding it to `declared` would type the lambda as that interface. kotlinc
/// reports `val a: Measure = { value -> value.length }` so, with an actual
/// type of unknown parameter and result types.
pub fn deferred_lambda_meets_no_interface<'db>(
    ctx: &mut InferenceContext<'db>,
    init: ExprId<'db>,
    init_ty: &InferTy<'db>,
    declared: &InferTy<'db>,
) -> bool {
    let Expr::Lambda { params, .. } = &ctx.bwsm.body.exprs[init] else {
        return false;
    };
    let InferTy::Resolved(expected) = declared else {
        return false;
    };
    if matches!(
        ctx.table.shallow_resolve(init_ty.clone()),
        InferTy::Resolved(_)
    ) || !vlie_inference_overload_applicability::functional_descriptors::takes_no_lambda(
        *expected, ctx,
    ) || vlie_inference_context::utils::has_unprintable_type(ctx.db, *expected)
    {
        return false;
    }
    let found = format!("({}) -> ???", vec!["???"; params.len()].join(", "));
    let want = ctx.type_printer().display_type(*expected);
    let range = ctx.expr_diagnostic_range(init);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KTypeMismatch,
            range,
            [
                smol_str::SmolStr::new(&found),
                smol_str::SmolStr::new(&want),
            ],
        ));
    true
}
