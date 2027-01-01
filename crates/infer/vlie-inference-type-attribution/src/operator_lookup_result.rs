// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Describes the selected operator members or the reason lookup failed.

use vlie_name_resolution::ResolvedName;
use vlie_type_model::Type;

use vlie_inference_context::state::Candidate;

/// What an operator's call selects.
use vlie_inference_receiver_lookup::operator_candidate_shapes::Inapplicable;

/// Why no function takes an operator's call.
pub enum Miss<'db> {
    /// The only functions that take it lack the `operator` modifier.
    NotOperator,
    /// The function that takes it isn't visible here.
    Invisible(ResolvedName<'db>),
    /// Operator functions of the receiver don't take the arguments.
    Arguments(Inapplicable),
    /// The receiver has no operator function of the name.
    Receiver,
}

/// The members across all class bounds of an operator call's name.
pub struct SiteMembers<'db> {
    /// Every member of the name paired with the receiver bound that reaches it.
    pub members: Vec<(
        Type<'db>,
        vlie_inference_receiver_lookup::kotlin_member_signatures::ReceiverMember<'db>,
    )>,
    /// The visible operator functions that argument mapping accepts.
    pub operators: Vec<Candidate<'db>>,
    /// The visible functions without the modifier that it accepts.
    pub plain: Vec<Candidate<'db>>,
}
