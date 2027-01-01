// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's body-level and file-level HIR checks.

use vlie_analysis_hir_context::{HirCheck, HirFileCheck};

mod literal_misuse;
mod operator_modifier;
/// Optin analysis.
pub mod optin;
/// Outer receivers analysis.
pub mod outer_receivers;
mod tested_types;
/// Unused imports analysis.
pub mod unused_imports;

/// Every Kotlin body-level HIR check.
pub fn body_checks() -> &'static [&'static dyn HirCheck] {
    &[
        &optin::KotlinOptInUsageCheck,
        &literal_misuse::DivisionByZero,
        &literal_misuse::EmptyRange,
        &literal_misuse::TrimMarginBlankPrefix,
    ]
}

/// Every Kotlin file-level HIR check.
pub fn file_checks() -> &'static [&'static dyn HirFileCheck] {
    &[
        &operator_modifier::InapplicableOperatorModifier,
        &outer_receivers::InaccessibleOuterClassReceiver,
        &tested_types::UnresolvedTestedType,
        &unused_imports::UnusedImports,
    ]
}
