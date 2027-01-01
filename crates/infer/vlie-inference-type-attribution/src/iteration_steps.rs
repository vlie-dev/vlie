// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Represents the attribution steps for an iteration convention call.

use vlie_type_model::Type;

use vlie_inference_receiver_lookup::delegate_operator_contracts::OperatorLookup;

/// What a `for` loop finds on its iterator.
pub struct Steps<'db> {
    pub iterator: Type<'db>,
    pub has_next: OperatorLookup<'db>,
    pub next: OperatorLookup<'db>,
}
