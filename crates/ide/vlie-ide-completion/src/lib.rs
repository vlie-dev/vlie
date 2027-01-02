// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code completion, override insertion, and inline suggestions
//! (SPC-0300).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Schema completion and definition use the typed generated property and its source anchor. | pure data structure or algorithm | REQ-8491 | `tests/crates/vlie-ide-tests/tests/it/dataframe.rs::dataframe_schema_column_completion_and_navigation` |
//! | Cursor recovery within a method agrees with a full placeholder parse. | pure data structure or algorithm | REQ-8758 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_cursor_parse_contract.rs::marker_splice_matches_whole_cursor_parse` |
//! | Availability gating, UTF-8 boundary guards, inline suggestion filtering, and annotation drop caps preserve completion safety. | pure data structure or algorithm | REQ-9836 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_request_engine.rs::inline_suggestion_skips_postfix_items_with_remove_range` |
//! | Syntax context classifies Java/Kotlin type positions, supertype lists, and statement starts accurately. | pure data structure or algorithm | REQ-9318 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_context_positions.rs::kotlin_supertype_list_on_class_object_interface_are_type_positions` |
//! | Cursor tokenization distinguishes open/closed literals, Kotlin doc comments, Javadoc tags, and backtick prefixes. | pure data structure or algorithm | REQ-9314 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_cursor_and_tokens.rs::char_literal_escaped_quotes_open_vs_closed` |
//! | Expected type resolution and `@DslMarker` implicit receiver filtering rank compatible candidates without leaking outer scopes. | pure data structure or algorithm | REQ-8775 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_expected_and_implicit.rs::dsl_marker_hides_outer_enclosing_class_members_not_just_outer_lambda` |
//! | Import offers, method snippet escaping, and Java array member scoring preserve valid edits. | pure data structure or algorithm | REQ-8776 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_imports_and_items.rs::method_snippet_escapes_dollar_closing_brace_and_backslash_in_parameter_names` |
//! | Classpath proximity, usage-count priority/saturation, and locality bands order candidates deterministically within `GATHERED` and `LIMIT`. | pure data structure or algorithm | REQ-1347 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_library_and_ranking.rs::usage_points_priority_is_by_receiver_over_by_expected_over_overall` |
//! | Member gathering deduplicates generic method overrides, applies `Object`/`Any` penalties, and separates static vs instance members. | pure data structure or algorithm | REQ-8773 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_members_and_signatures.rs::generic_method_type_parameters_at_same_index_deduplicate_override` |
//! | Named arguments and `still_declaring` scoping exclude self-references and retype cleanly before `=`. | pure data structure or algorithm | REQ-9328 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_named_args_and_names.rs::named_arguments_retyping_before_existing_equals_omits_duplicate_equals` |
//! | Override stub positions, candidate filtering, and `override_insertion` formatting respect language rules and indent style. | pure data structure or algorithm | REQ-8774 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_overrides_full.rs::kotlin_override_var_accepts_val_and_var_while_override_val_rejects_var` |
//! | Postfix templates escape snippet metacharacters, guard nullability, and reject cross-line dots; receiver resolution terminates on cyclic bounds. | pure data structure or algorithm | REQ-9340 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_postfix_and_receiver.rs::postfix_escapes_dollar_backslash_and_closing_brace_in_snippet_only` |
//! | Syntax-only completion at `OpenFilesParsed`/`FullyParsed` and top-level Kotlin overload/extension resolution maintain scope invariants. | pure data structure or algorithm | REQ-1353 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_syntax_and_top_level.rs::top_level_multiple_overloads_format_overload_count_and_generic_snippet` |
//! | Nested classpath annotations, member-type visibility, and unlowered receiver chains resolve without lowering. | pure data structure or algorithm | REQ-8758 | `tests/crates/vlie-ide-completion-tests/tests/it/completion_types_and_unlowered.rs::nested_classpath_annotation_completes_after_at_in_java_and_kotlin` |

pub mod completion;

pub use completion::{
    CompletionItem, CompletionKind, Completions, InlineSuggestion, OverrideInsertion, completion,
    inline_suggestion, override_insertion,
};

use vlie_ide_declaration_rendering::render;
use vlie_ide_signature as signature;
use vlie_ide_source_generation::{formatting, member_stub};
use vlie_ide_symbol_search::importable;
use vlie_ide_symbol_search::workspace_symbols;
use {
    vlie_ide_symbol_queries::identifier as rename,
    vlie_ide_symbol_queries::{
        access, callables, cursor_scope, expression_types, implementation, structure, symbol,
    },
};

/// Internal navigation bridge combining core and library-aware destinations.
pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}
