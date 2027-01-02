// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked source diagnostic suppression scopes.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A suppression follows an edit of the constant that names it in another file. | incremental recomputation | REQ-1039 | `tests/it/source_annotation_suppressions.rs::a_constant_edited_in_another_file_changes_what_an_annotation_names` |
//! | A Checkstyle range starting and ending on one line covers nothing. | pure data structure or algorithm | REQ-7140 | `tests/it/source_comment_suppressions.rs::a_checkstyle_range_can_start_and_end_on_one_line` |
//! | Line comment suppressions cover the right line under `\n`, `\r\n`, and `\r` terminators. | pure data structure or algorithm | REQ-1268 | `tests/it/source_comment_suppressions.rs::a_comment_covers_its_line_after_any_terminator` |
//! | Unclosed XML `tools:ignore` tags each cover only their own opening tag in a single pass. | property over generated input | REQ-7140 | `tests/it/xml_suppression.rs::unclosed_elements_cover_their_opening_tags_in_linear_time` |
//! | A nested XML closing tag closes only the innermost open element of the same name. | pure data structure or algorithm | REQ-7140 | `tests/it/xml_suppression.rs::a_closing_tag_ends_the_innermost_element_of_its_name` |
//! | XML suppression dispatch checks case-insensitive `.xml` extensions and ignores dotless names. | pure data structure or algorithm | — | `tests/it/xml_suppression.rs::extension_dispatch_is_case_insensitive_and_ignores_non_xml_paths` |
//! | Severity gates block suppression of ordinary compiler errors and internal diagnostic codes. | pure data structure or algorithm | — | `tests/it/suppression_matching_and_memo.rs::severity_gates_compiler_errors_gated_diagnostics_and_internal_codes` |

pub mod suppression;
