// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks the required Kotlin operator modifier on invoke declarations.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

use crate::delegate_operator_selection::lookup_operator;
use vlie_inference_receiver_lookup::delegate_operator_contracts::OperatorLookup;

/// The receiver type when at least one concrete class type bounds `ty` (after
/// peeling type aliases, flexible types, captured types, intersections, and
/// type parameter bounds via [`vlie_inference_receiver_lookup::receiver_scope::member_classes`]).
use vlie_inference_receiver_constraints::convention_receiver_types::resolved_class_receiver;
use vlie_inference_receiver_lookup::convention_receiver_context::member_is_method_named;

/// K18005 at the call `at` of a value of type `value` whose `invoke` lacks the
/// `operator` modifier.
pub fn check_invoke_modifier<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    at: ExprId<'db>,
    value: Type<'db>,
    args: &[Type<'db>],
) {
    let name = vlie_name_resolution::ConventionName::Invoke.as_str();
    if let Some((owner, member_index)) = ctx.in_progress.call_resolutions.get(at).copied().flatten()
        && member_is_method_named(ctx, owner, member_index, name)
    {
        let resolved = ResolvedName::Member {
            owner,
            member_index,
        };
        if !vlie_inference_candidate_mapping::operator_extension_lookup::is_operator(
            ctx, &resolved,
        ) {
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
