// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What is reported at a Kotlin operator that calls no one function
//! ([`super::operator_selection`]).

use rowan::TextRange;
use vlie_common::DiagnosticKind;
use vlie_types::{InferTy, Type};

use crate::context::InferenceContext;

use super::call::ReceiverCall;
use super::operator_selection::{Inapplicable, Miss, Selection};

/// Where an operator that selects no one function is reported.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Reported {
    /// The operator.
    pub(super) operator: TextRange,
    /// What the operator lacks when nothing declares its function.
    pub(super) unresolved: TextRange,
    /// The operator when its function lacks the `operator` modifier.
    pub(super) modifier: TextRange,
}

impl Reported {
    /// Every report at `range`.
    pub(super) fn at(range: TextRange) -> Self {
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
pub(super) fn report<'db>(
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
    let receiver = super::overload::arg_type(ctx, receiver);
    let (kind, range) = match selection {
        Selection::Unique(_) | Selection::Unknown => return,
        Selection::Ambiguous => (DiagnosticKind::KOverloadResolutionAmbiguity, at.operator),
        Selection::Absent(miss) => {
            if !super::call::members_are_known(ctx, receiver)
                || super::receivers::member_property(
                    ctx,
                    receiver,
                    call.method_name,
                    super::resolve::FieldScope::InstanceOnly,
                )
                .is_some()
            {
                return;
            }
            if matches!(miss, Miss::Receiver) {
                match super::call::receiver_miss(
                    ctx,
                    call.expr_id,
                    call.method_name,
                    receiver,
                    super::call::ReceiverAccess::Call,
                )
                .diagnostic()
                {
                    kind @ DiagnosticKind::KUnresolvedReference => (kind, at.unresolved),
                    kind => (kind, at.operator),
                }
            } else if !super::kotlin_call::kt_arguments_are_judged(ctx, call.args, call.arg_tys) {
                return;
            } else {
                match miss {
                    Miss::Invisible(function) => {
                        super::resolve::check_function_visible(ctx, function, at.operator);
                        return;
                    }
                    Miss::NotOperator => (DiagnosticKind::KOperatorModifierRequired, at.modifier),
                    Miss::Arguments(Inapplicable::OneMember) | Miss::Receiver => return,
                    Miss::Arguments(_) => (DiagnosticKind::KInapplicableCandidate, at.operator),
                }
            }
        }
    };
    super::kotlin_call::report_kotlin_overload(ctx, kind, range, call.method_name);
}

/// Whether `selection`, of `call` on a value of type `receiver`, finds no
/// function of the name at all, kotlinc's unresolved name.
pub(super) fn is_unresolved<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    selection: &Selection<'db>,
) -> bool {
    matches!(selection, Selection::Absent(Miss::Receiver))
        && matches!(
            super::call::receiver_miss(
                ctx,
                call.expr_id,
                call.method_name,
                receiver,
                super::call::ReceiverAccess::Call,
            ),
            super::call::ReceiverMiss::Unresolved
        )
}
