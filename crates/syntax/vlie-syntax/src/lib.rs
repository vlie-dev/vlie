// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free event parser core, line index, binary-search positioning,
//! and syntax-check framework.
//!
//! Provides line indexing, positioning helpers, CST structural verification,
//! the shared parser core
//! (events, markers, tree sink, AST node traits, and incremental body reparse),
//! and the single-pass syntax-check framework.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | `LineIndex` converts byte offsets, scalar line/columns, and checked UTF-16 columns across LF, CRLF, bare CR, and multi-byte UTF-8. | pure data structure or algorithm | REQ-1631, REQ-8003 | `tests/crates/vlie-parser-tests/tests/it/line_positions.rs::scalar_line_col_and_scalar_offset_cover_multibyte_crlf_and_bounds` |
//! | Binary-search positioning and javac tree/expression positions skip trivia, strip type annotations, and fall back cleanly on malformed trees. | pure data structure or algorithm | — | `tests/crates/vlie-parser-tests/tests/it/syntax_api/positioning_and_analysis.rs::javac_tree_position_handles_call_with_trivia_postfix_and_fallback` |
//! | Structural verification detects every composite trivia node below the root while accepting valid trees and empty roots. | error path that no source file can reach | REQ-8408 | `tests/crates/vlie-parser-tests/tests/it/syntax_api/positioning_and_analysis.rs::validate_cst_accepts_valid_trees_and_empty_root_and_reports_composite_trivia` |
//! | Single-pass syntax analysis filters checks by language, enabled codes, and interested kinds while tracking Java and Kotlin scopes in `SyntaxContext`. | pure data structure or algorithm | REQ-1862, REQ-1863, REQ-1864, REQ-7605 | `tests/crates/vlie-parser-tests/tests/it/syntax_api/positioning_and_analysis.rs::run_enabled_checks_filters_by_codes_language_and_kind_and_fast_paths_empty` |
//! | Parser `Marker`, `CompletedMarker`, `TreeSink`, and `run_raw` construct lossless green trees with forward parents, split tokens, and materialized error spans. | pure data structure or algorithm | REQ-1680, REQ-1684, REQ-1771, REQ-1772, REQ-1773, REQ-1781 | `tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs::tree_sink_error_spans_expected_reported_at_and_split_tokens` |
//! | `Parser` fuel, error budget, frontier deduplication, bounded recovery skips, native depth guards, and token-limit-isolated group memos terminate without dropping tokens. | error path that no source file can reach | REQ-1742, REQ-1743, REQ-1744, REQ-1745, REQ-1746, REQ-7600, REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs::groups_boundaries_nonzero_pos_and_token_limit_isolation` |
//! | Speculative lookahead memos isolate parser state dimensions and incremental reparse rejects out-of-boundary edits and malformed body parses. | incremental recomputation | REQ-1039, REQ-1693, REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs::reparse_brace_interior_and_incremental_rejection_paths` |
//! | Typed-AST slot helpers dispatch single and repeated slots strictly without bleeding across empty or error placeholders. | pure data structure or algorithm | REQ-1804 | `tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs::support_accessors_word_token_and_slot_edge_cases` |

pub mod analysis;
pub mod counters;
pub mod line_index;
pub mod parser;
pub mod positioning;
pub mod structural;

pub use line_index::LineIndex;
pub use parser::core::MAX_ERRORS_PER_FILE;
pub use parser::reparse::{Language, TextEdit, apply_edits, find_reparse_boundary};
pub use parser::{
    AstNode, Diagnostic, Parse, ParseMode, ParseResult, SyntaxElement, SyntaxNode, SyntaxToken,
    VlieLang, is_java_module_info_path,
};
pub use vlie_diagnostics::DiagnosticKind;
