// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin typed-model diagnostic checks for opt-in usage, literals,
//! operators, receivers, tested types, and imports.

#[cfg(test)]
use vlie_test_support as _;

pub mod hir;

use vlie_analysis_symbols::{navigation, reference_types};
