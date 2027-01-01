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

use vlie_diagnostics::Diagnostic;
use vlie_salsa::{Db, SourceFile};

/// Size this crate's LRU memo capacities to `cap`.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    suppression::set_memo_capacity(db, cap);
    argument_labels::set_memo_capacity(db, cap);
}

/// Trim every range in `out` to significant tokens, then order its first
/// `syntax_len` entries, the syntax stage's, on the trimmed ranges.
///
/// A range marks significant tokens only, because the tree attaches trivia
/// to the following node and a node's range would otherwise start on the
/// line above (REQ-3419). It runs before anything compares positions,
/// because a recovery node that starts in trivia otherwise sorts ahead of
/// the diagnostic it shares a position with.
///
/// # Panics
///
/// Panics if `syntax_len` exceeds the length of `out`, or, in debug
/// builds, a diagnostic range still starts or ends in trivia.
pub fn trim_ranges(db: &dyn Db, file: SourceFile, out: &mut [Diagnostic], syntax_len: usize) {
    if out.is_empty() {
        return;
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let file_id = file.file_id(db);
    for d in out.iter_mut() {
        d.range = vlie_parser::positioning::significant_range(&root, d.range);
        // A related range in another file comes from that file's
        // `decl_name_ranges`, which trims it there.
        if let Some(context) = d.context.as_mut() {
            for r in context.related.iter_mut().filter(|r| r.file == file_id) {
                r.range = vlie_parser::positioning::significant_range(&root, r.range);
            }
        }
        debug_assert!(
            vlie_parser::positioning::is_significant(&root, d.range),
            "{} range {:?} starts or ends in trivia",
            d.code(),
            d.range
        );
    }
    // Lexer codes before parser codes at one position, so the
    // one-Error-per-position rule keeps the first stage's report.
    out[..syntax_len].sort_by_key(|d| (d.range.start(), d.code()));
}
