// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `convention` in `vlie-infer-solve`.

use vlie_types::Type;

use vlie_infer_resolve::delegate::OperatorLookup;

/// What a `for` loop finds on its iterator.
pub struct Steps<'db> {
    pub iterator: Type<'db>,
    pub has_next: OperatorLookup<'db>,
    pub next: OperatorLookup<'db>,
}

