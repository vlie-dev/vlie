// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validated refactoring transactions, code-action provider contracts, document formatting, and edit construction.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | `AddOverride` annotates overriding Java methods across classes, interfaces, enums, and records while skipping component accessors, anonymous bodies, and existing `@java.lang.Override`, and qualifies `@java.lang.Override` when shadowed. | a pure data structure or algorithm | REQ-8772 | `tests/crates/vlie-ide-edit-tests/tests/it/add_override_actions.rs::shadowed_custom_override_adds_qualified_java_lang_override` |
//! | `CodeActionData` and `CodeActionKind` preserve kind, answers, and JSON round-trip across every variant, and `ActionAnchor::locate` requires an exact group count. | a pure data structure or algorithm | REQ-9872 | `tests/crates/vlie-ide-edit-tests/tests/it/code_action_api_contracts.rs::code_action_data_kind_answers_and_serde_round_trip_all_variants` |
//! | `compute_refactoring_with_options` enforces language-level bounds, validates declared options, rejects unexpected CLI options, and validates the resulting transaction. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-edit-tests/tests/it/code_action_provider_dispatch.rs::compute_refactoring_with_options_enforces_level_options_fallback_and_validation` |
//! | Refactoring option validation checks Java and Kotlin identifiers, choices, types, packages, and classes before a provider computes its edit. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-edit-tests/tests/it/code_action_options.rs::checked_java_type_name_accepts_primitives_arrays_generics_annotations_and_qualifier_args` |
//! | Diagnostic correspondence matches findings across multi-file edits in bounded edit reads without panicking on out-of-bounds file indices or non-UTF8 ranges. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-edit-tests/tests/it/diagnostic_correspondence_edges.rs::out_of_bounds_finding_file_index_does_not_panic` |
//! | Document and range formatting handle Java, Kotlin, and Kotlin scripts, skip already-formatted and library documents, and reject unsupported languages. | a pure data structure or algorithm | REQ-8751 | `tests/crates/vlie-ide-edit-tests/tests/it/formatting_and_on_type.rs::format_text_formats_java_kotlin_and_kotlin_script_and_rejects_other_languages` |
//! | On-type indentation respects tab and width options, falls back to bracket depth in unclosed `ERROR` regions, continues doc comments, and skips library documents and invalid UTF-8 offsets. | a pure data structure or algorithm | REQ-9972 | `tests/crates/vlie-ide-edit-tests/tests/it/formatting_and_on_type.rs::on_type_error_fallback_counts_open_brackets_and_dedents_closers_in_java_and_kotlin` |
//! | `import_transaction` orders imports by the configured layout, preserves line endings, skips already-imported names, and rejects unwritable paths. | a pure data structure or algorithm | REQ-3313 | `tests/crates/vlie-ide-edit-tests/tests/it/edit_imports.rs::the_import_transaction_follows_the_layout_of_the_options` |
//! | `ExpandOnDemandImport` replaces used wildcards with sorted single imports, removes unused wildcards, skips module imports, and refuses meaning-changing expansions. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-edit-tests/tests/it/imports_and_expand_on_demand.rs::expand_on_demand_replaces_regular_wildcard_with_used_single_imports` |
//! | `ExpandStaticImport` qualifies statically imported uses, skips enum switch `case` labels, respects shadowing, and keeps wildcards when unresolved candidates remain. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-edit-tests/tests/it/expand_static_import.rs::expand_static_wildcard_keeps_import_when_unresolved_nested_static_type_may_need_it` |
//! | `ReplaceText` spells replacement types with imports or full qualification when shadowed, refuses shadowed package prefixes, and inserts separating spaces at identifier boundaries. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-edit-tests/tests/it/replace_text_actions.rs::offer_expands_multiple_type_names_in_reverse_offset_order` |
//! | A transaction with two entries for one file, overlapping edits, stale content, or new syntax errors is refused atomically. | a pure data structure or algorithm | REQ-9919 | `tests/crates/vlie-ide-edit-tests/tests/it/edit_transactions.rs::two_entries_of_one_file_are_refused` |
//! | `FileEdits` indexes and joins per-file edits in O(1) without scanning sibling entries. | a pure data structure or algorithm | REQ-9919 | `tests/crates/vlie-ide-edit-tests/tests/it/file_edit_work_contract.rs::edits_in_turn_of_many_files_visit_no_other_entry` |
//! | Joining file edits from different snapshots refuses the entire append and retains the original entry. | a pure data structure or algorithm | REQ-1437 | `tests/crates/vlie-ide-edit-tests/tests/it/edit_file_edits.rs::joining_different_snapshot_hashes_of_one_file_leaves_original_edits_intact` |
//! | Transaction placeholders must lie on UTF-8 boundaries within an existing edit, remain disjoint, and hold equal values per option. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-edit-tests/tests/it/transaction_core_and_validation.rs::placeholder_validation_checks_missing_file_missing_edit_mid_utf8_empty_span_and_cross_file` |
//! | `Splice` lays out replaced, inserted, and deleted regions while preserving surrounding bytes, attached comments, list commas, and Kotlin delegates. | a pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ide-edit-tests/tests/it/splice.rs::java_statements_are_inserted_and_deleted_formatted` |
//! | Transaction target reservation unifies Windows verbatim, ordinary, and drive-case spellings while keeping relative and Unix case-distinct paths separate. | a pure data structure or algorithm | REQ-9919 | `tests/crates/vlie-ide-edit-tests/tests/it/transaction_target_spellings.rs::validate_targets_handles_windows_verbatim_moves_and_cross_spelling_collisions` |
//! | `FileValidator` deduplicates edits, refuses touching insertions with different text, and rejects edits that increase a file's syntax error count. | a pure data structure or algorithm | REQ-9919 | `tests/crates/vlie-ide-edit-tests/tests/it/transaction_core_and_validation.rs::file_validator_checks_missing_hash_original_errors_dedup_overlap_and_syntax_flag` |
//! | `admit` refuses transactions touching generated, extracted library, or decompiled files. | an error path that no source file can reach | REQ-0651 | `tests/crates/vlie-ide-edit-tests/tests/it/transaction_origin_contract.rs::admit_refuses_the_extracted_copy_of_a_library_document` |

pub mod add_override;
pub mod code_action_api;
pub mod diagnostic_correspondence;
pub mod formatting;
pub mod imports;
pub mod on_type;
pub mod replace_text;
pub mod transaction;

use code_action_api as fixes;
use vlie_ide_declaration_rendering::library;
use {
    vlie_ide_symbol_queries::identifier as rename,
    vlie_ide_symbol_queries::{cursor_scope, document, implementation, references, symbol},
};

/// Internal navigation bridge combining core and library-aware destinations.
pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}

/// Internal refactor bridge exposing `types` and `change_signature::Refusal`
/// for edit modules that reference `crate::refactor::*`.
pub(crate) mod refactor {
    pub use vlie_ide_source_generation::types;
    /// Re-export of [`crate::code_action_api::Refusal`] under its original path.
    pub mod change_signature {
        pub use crate::code_action_api::Refusal;
    }
}

pub use formatting::{FormatOptions, IndentStyle, format, format_range};
pub use imports::import_transaction;
