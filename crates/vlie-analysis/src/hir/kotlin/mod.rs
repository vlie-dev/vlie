// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's body-level HIR checks.

use super::HirCheck;

mod literal_misuse;

/// Every Kotlin body-level HIR check.
pub(super) fn body_checks() -> &'static [&'static dyn HirCheck] {
    &[
        &literal_misuse::DivisionByZero,
        &literal_misuse::EmptyRange,
        &literal_misuse::TrimMarginBlankPrefix,
    ]
}
