// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Human-readable Java and Kotlin type display.

#[cfg(test)]
use vlie_test_support as _;

/// Type text and structured components for presentation.
pub mod type_printer;

pub use type_printer::{TypePart, TypePrinter};
