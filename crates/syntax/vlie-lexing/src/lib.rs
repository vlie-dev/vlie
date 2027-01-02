// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java and Kotlin lexers, incremental token snapshots, lexer faults,
//! and source-text edits.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Lexer counters record full runs in `FILES_LEXED` and incremental token edits in `TOKENS_LEXED` alone. | incremental recomputation | REQ-8017, REQ-8934 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs::counters_track_full_and_incremental_lexes_separately` |
//! | `apply_edits` applies unsorted, adjacent, empty, and multi-byte UTF-8 edits in source order. | pure data structure or algorithm | — | `tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs::apply_edits_handles_empty_unsorted_adjacent_insert_delete_and_utf8` |
//! | `Lexed::from_snapshot` shares snapshot slices without copying and `token_offsets` tracks cumulative lengths. | pure data structure or algorithm | REQ-6215 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs::lexed_constructors_and_token_offsets` |
//! | Hexadecimal and decimal float decoders preserve IEEE-754 rounding, sticky bits, and overflow/underflow bounds. | pure data structure or algorithm | REQ-8004 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs::float_literal_hex_and_decimal_edge_cases` |
//! | JLS §3.3 Unicode translation decodes surrogate pairs and multi-`u` escapes while preserving original byte offsets. | pure data structure or algorithm | REQ-1504, REQ-1510, REQ-1511 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs::translate_unicode_escapes_and_java_cursor_boundaries` |
//! | Java string, char, and text-block decoders implement Java whitespace, incidental indent stripping, and escape translation. | pure data structure or algorithm | REQ-1512 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs::java_literal_whitespace_indent_text_block_and_escapes` |
//! | Java keywords, contextual keywords, and Unicode-escaped keywords classify without conflating contextual identifiers. | pure data structure or algorithm | REQ-1503, REQ-1504 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/java_tokens.rs::java_keywords_contextual_identifiers_and_unicode_keywords` |
//! | Java block comments do not nest while empty doc comments and EOF comments stay lossless. | pure data structure or algorithm | REQ-1514 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/java_tokens.rs::java_comments_do_not_nest_and_handle_empty_doc_and_eof` |
//! | Java operators and `..` illegal dots classify losslessly across all compound forms. | pure data structure or algorithm | REQ-8004 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/java_tokens.rs::java_operators_and_dots` |
//! | Java numeric literals and error paths classify radix, float, non-ASCII digit, and underscore faults in one pass. | pure data structure or algorithm | REQ-1505, REQ-1506, REQ-8004, REQ-8020 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/java_tokens.rs::java_numeric_literals_and_diagnostics` |
//! | Java chars, strings, text blocks, and CRLF char-literal line ends recover losslessly matching javac. | pure data structure or algorithm | REQ-1507, REQ-1512, REQ-8007, REQ-8021 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/java_tokens.rs::java_chars_strings_text_blocks_and_crlf_char_regression` |
//! | Kotlin hard/soft keywords, shebangs, nested comments, and bare `$` tokens classify losslessly. | pure data structure or algorithm | REQ-1503, REQ-1513, REQ-1515, REQ-1516 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_tokens.rs::hard_and_soft_keywords` |
//! | Kotlin numeric literals reject octal leading zeros, bad suffixes, and underscore faults in one pass. | pure data structure or algorithm | REQ-7606 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_tokens.rs::numeric_literal_diagnostics` |
//! | Kotlin strings, raw multiline strings, and multi-dollar interpolation prefixes track template state losslessly. | pure data structure or algorithm | REQ-1517, REQ-8011, REQ-8012, REQ-8013, REQ-8015 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_tokens.rs::strings_templates_and_multi_dollar_interpolation` |
//! | Both lexers recover from stalled token dispatch without producing empty tokens. | error path that no source file can reach | REQ-1502 | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/java_lexer_dispatch.rs::stalled_dispatch_consumes_one_decoded_character_in_original_bytes` |
//! | Both lexers keep every byte on character boundaries without panicking across arbitrary UTF-8 and repeated unfinished constructs. | property over generated input | REQ-1500, REQ-1501, REQ-8930 | `tests/crates/vlie-parser-tests/tests/it/lexer_properties.rs::tokens_and_diagnostics_stay_on_character_boundaries` |
//! | Incremental `TokenCache` edits preserve exact equivalence with fresh lexes and enforce string, template, and half-file guards. | incremental recomputation | REQ-1650, REQ-1651, REQ-1652, REQ-1653, REQ-7602, REQ-8017, REQ-8018, REQ-8019 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/token_cache_details.rs::string_and_template_outer_whitespace_vs_inner_boundary` |
//! | Diagnostic rebasing shifts primary ranges and full diagnostic contexts while rejecting out-of-bounds edits. | pure data structure or algorithm | REQ-1650 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/token_cache_details.rs::rebase_diagnostic_shifts_plain_and_full_context` |
//! | `TokenSnapshot::from_raw_parts` rejects structural mismatches, malformed interior spans, invalid checkpoint encodings, and oversized counts. | error path that no source file can reach | REQ-1650 | `tests/crates/vlie-parser-tests/tests/it/lexing_api/token_cache_details.rs::from_raw_parts_rejects_structural_and_language_mismatches` |

pub mod counters;
pub mod lexer;
mod text_edit;
pub mod token_cache;

pub use lexer::java::token_stream;
pub use lexer::kotlin_literal::{identifier_name, kotlin_string_ref_name};
pub use lexer::{LexOutput, LexerFault, Token};
pub use text_edit::{TextEdit, apply_edits};
