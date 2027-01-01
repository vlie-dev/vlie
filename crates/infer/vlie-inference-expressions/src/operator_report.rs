// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What is reported at a Kotlin operator that calls no one function
//! (`super::operator_overload_selection`).

use rowan::TextRange;
use vlie_diagnostics::DiagnosticKind;
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

use crate::operator_overload_selection::Selection;
use vlie_inference_functional::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::operator_candidate_shapes::Inapplicable;
use vlie_inference_type_attribution::operator_lookup_result::Miss;

/// Where an operator that selects no one function is reported.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Reported {
    /// The operator.
    pub operator: TextRange,
    /// What the operator lacks when nothing declares its function.
    pub unresolved: TextRange,
    /// The operator when its function lacks the `operator` modifier.
    pub modifier: TextRange,
}

impl Reported {
    /// Every report at `range`.
    pub fn at(range: TextRange) -> Self {
        Self {
            operator: range,
            unresolved: range,
            modifier: range,
        }
    }
}

/// Report that `call` on a value of type `receiver` selects no one function,
/// as `selection` says.
///
/// A receiver whose members aren't all known may have the function, a
/// property of the name is an error of its own, and an argument whose type
/// is in doubt may fit after all, so each leaves the operator unreported. So
/// does one member that doesn't take the arguments, as for a named call.
pub fn report<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: &InferTy<'db>,
    selection: &Selection<'db>,
    at: Reported,
) {
    // Code the source doesn't write has no range.
    if at.operator.is_empty() {
        return;
    }
    let receiver = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, receiver);
    let (kind, range) = match selection {
        Selection::Unique(_) | Selection::Unknown => return,
        Selection::Ambiguous => (DiagnosticKind::KOverloadResolutionAmbiguity, at.operator),
        Selection::Absent(miss) => {
            if !vlie_inference_type_attribution::invocation_types::members_are_known(ctx, receiver)
                || vlie_inference_candidate_mapping_kotlin::extension_member_lookup::member_property(
                    ctx,
                    receiver,
                    call.method_name,
                    vlie_declaration_types::FieldScope::InstanceOnly,
                )
                .is_some()
            {
                return;
            }
            match miss {
                Miss::Receiver => {
                    match vlie_inference_call_completion_kotlin::call_result_completion::receiver_miss::<Walk>(
                        ctx,
                        call.expr_id,
                        call.method_name,
                        receiver,
                        vlie_inference_receiver_lookup::call_site::ReceiverAccess::Call,
                    )
                    .diagnostic()
                    {
                        kind @ DiagnosticKind::KUnresolvedReference => (kind, at.unresolved),
                        kind => (kind, at.operator),
                    }
                }
                _ if !vlie_inference_call_completion_kotlin::kotlin_call_diagnostics::kt_arguments_are_judged::<Walk>(ctx, call.args, call.arg_tys) => {
                    return;
                }
                Miss::Invisible(function) => {
                    vlie_inference_invocation_java::member_access_and_type_resolution::check_function_visible(ctx, function, at.operator);
                    return;
                }
                Miss::NotOperator => (DiagnosticKind::KOperatorModifierRequired, at.modifier),
                Miss::Arguments(Inapplicable::OneMember) => return,
                Miss::Arguments(_) => (DiagnosticKind::KInapplicableCandidate, at.operator),
            }
        }
    };
    vlie_inference_call_completion_kotlin::kotlin_call_diagnostics::report_kotlin_overload(
        ctx,
        kind,
        range,
        call.method_name,
    );
}

/// Whether `selection`, of `call` on a value of type `receiver`, finds no
/// function of the name at all, kotlinc's unresolved name.
pub fn is_unresolved<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    selection: &Selection<'db>,
) -> bool {
    matches!(selection, Selection::Absent(Miss::Receiver))
        && matches!(
            vlie_inference_call_completion_kotlin::call_result_completion::receiver_miss::<Walk>(
                ctx,
                call.expr_id,
                call.method_name,
                receiver,
                vlie_inference_receiver_lookup::call_site::ReceiverAccess::Call,
            ),
            vlie_inference_candidate_mapping_kotlin::receiver_call_candidates::ReceiverMiss::Unresolved
        )
}
