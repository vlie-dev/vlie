// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's file-level HIR checks.

use super::HirFileCheck;

mod visibility;

/// Every Kotlin file-level HIR check, in the order the driver runs them.
pub(super) fn file_checks() -> &'static [&'static dyn HirFileCheck] {
    &[&visibility::KotlinInvisibleReferenceCheck]
}
