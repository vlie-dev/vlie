// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Body-dependent Kotlin construction and inheritance diagnostics.

use vlie_analysis_hir_context::HirFileCheck;

pub mod construction;
pub mod super_calls;

/// File-level HIR checks owned by Kotlin inheritance and construction.
pub fn file_checks() -> &'static [&'static dyn HirFileCheck] {
    &[
        &construction::KotlinInstanceAccessBeforeSuperCallCheck,
        &super_calls::KotlinSuperDefaultCallCheck,
    ]
}
