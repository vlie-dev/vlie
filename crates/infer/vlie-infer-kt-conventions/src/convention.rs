// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `convention` in `vlie-infer-kt-conventions`.

use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, Type};

use vlie_infer_ctx::context::InferenceContext;

use crate::delegate::lookup_operator;
use vlie_infer_resolve::delegate::OperatorLookup;

/// The receiver type when at least one concrete class type bounds `ty` (after
/// peeling type aliases, flexible types, captured types, intersections, and
/// type parameter bounds via [`vlie_infer_java_func::receivers::member_classes`]).
use vlie_infer_java_func::convention::resolved_class_receiver;
use vlie_infer_resolve::convention::member_is_method_named;

/// K18005 at the call `at` of a value of type `value` whose `invoke` lacks the
/// `operator` modifier.
pub fn check_invoke_modifier<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    at: ExprId<'db>,
    value: Type<'db>,
    args: &[Type<'db>],
) {
    let name = vlie_resolve::ConventionName::Invoke.as_str();
    if let Some((owner, member_index)) = ctx.in_progress.call_resolutions.get(at).copied().flatten()
        && member_is_method_named(ctx, owner, member_index, name)
    {
        let resolved = ResolvedName::Member {
            owner,
            member_index,
        };
        if !vlie_infer_kt_dispatch::operator_selection::is_operator(ctx, &resolved) {
            let range = ctx.expr_diagnostic_range(at);
            report_missing_modifier(ctx, range, name);
        }
        return;
    }
    if resolved_class_receiver(ctx, &InferTy::Resolved(value)).is_some()
        && let OperatorLookup::Found(_, _, true, _) =
            lookup_operator::<Walk>(ctx, at, value, name, args)
    {
        let range = ctx.expr_diagnostic_range(at);
        report_missing_modifier(ctx, range, name);
    }
}

/// K18005: the convention `name` is answered only by a function without the
/// `operator` modifier.
pub fn report_missing_modifier(
    ctx: &mut InferenceContext<'_>,
    range: rowan::TextRange,
    name: &str,
) {
    if !range.is_empty() {
        crate::kotlin_call_diagnostics::report_kotlin_overload(
            ctx,
            vlie_diagnostics::DiagnosticKind::KOperatorModifierRequired,
            range,
            name,
        );
    }
}
