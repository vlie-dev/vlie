// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Navigation, symbol identity, spelling, suppression, callables, and lexical
//! scope helpers for the Vlie analysis pipeline.

#[cfg(test)]
use vlie_test_support as _;

pub mod annotation_syntax;
pub mod argument_labels;
pub mod body_classes;
pub mod callables;
pub mod counters;
pub mod kotlin_stdlib;
pub mod navigation;
pub mod reference_types;
pub mod scope_helpers;
pub mod spelling;
pub mod suppression;
pub mod symbol;
pub mod views;

pub use scope_helpers::{file_availability, is_test_source};

use vlie_salsa::Db;

/// Size this crate's LRU memo capacities to `cap`.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    suppression::set_memo_capacity(db, cap);
    argument_labels::set_memo_capacity(db, cap);
}
