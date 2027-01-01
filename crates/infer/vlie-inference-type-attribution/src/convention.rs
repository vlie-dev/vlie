// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `convention` in `vlie-inference-type-attribution`.

use vlie_type_model::Type;

use vlie_inference_receiver_lookup::delegate::OperatorLookup;

/// What a `for` loop finds on its iterator.
pub struct Steps<'db> {
    pub iterator: Type<'db>,
    pub has_next: OperatorLookup<'db>,
    pub next: OperatorLookup<'db>,
}
