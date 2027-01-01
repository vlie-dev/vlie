// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java typed-model diagnostic checks, including division by zero and
//! library-call analysis.

#[cfg(test)]
use vlie_test_support as _;

pub mod divzero;
pub mod java;

use vlie_analysis_hir_context::{HirCheck, HirFileCheck};

/// The built-in Java per-body HIR checks.
pub fn java_body_checks() -> &'static [&'static dyn HirCheck] {
    &[&divzero::DivisionByZero, &java::SimplifiableLibraryCalls]
}

/// The built-in Java file-level HIR checks.
pub fn java_file_checks() -> &'static [&'static dyn HirFileCheck] {
    java::file_checks()
}
