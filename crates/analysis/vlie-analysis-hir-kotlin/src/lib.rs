// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin body-level and file-level HIR diagnostics.

#[cfg(test)]
use vlie_test_support as _;

pub mod hir;

use vlie_analysis_symbols::{navigation, reference_types};
