// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's body-level and file-level HIR checks.

use super::{HirCheck, HirFileCheck};

mod literal_misuse;
mod operator_modifier;
mod optin;
pub(super) use optin::OptInFacts;
mod outer_receivers;
mod tested_types;
mod unused_imports;

/// Every Kotlin body-level HIR check.
pub(super) fn body_checks() -> &'static [&'static dyn HirCheck] {
    &[
        &optin::KotlinOptInUsageCheck,
        &literal_misuse::DivisionByZero,
        &literal_misuse::EmptyRange,
        &literal_misuse::TrimMarginBlankPrefix,
    ]
}

/// Every Kotlin file-level HIR check.
pub(super) fn file_checks() -> &'static [&'static dyn HirFileCheck] {
    &[
        &operator_modifier::InapplicableOperatorModifier,
        &outer_receivers::InaccessibleOuterClassReceiver,
        &tested_types::UnresolvedTestedType,
        &unused_imports::UnusedImports,
    ]
}
