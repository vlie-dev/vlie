// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read-only workspace navigation, symbol search, outline, hover and type-at query answers.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Source locations handle CR, CRLF, LF and non-BMP scalars using one cached line index per document. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs::scalar_locations_recognize_cr_crlf_and_lf` |
//! | Verbatim Windows logical roots relativize contained paths without altering sibling prefixes. | configuration, project-model or command-line parsing | REQ-3217 | `tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs::verbatim_windows_logical_paths_are_relative` |
//! | Location limits preserve sorted prefixes and count distinct omitted files. | a pure data structure or algorithm | REQ-0730 | `tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs::location_limit_preserves_prefix_and_counts_distinct_omitted_paths` |
//! | Definition, type-definition, implementations, calls, references and hierarchy resolve across Java, Kotlin, typealiases and libraries. | a pure data structure or algorithm | REQ-0720 | `tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs::implementations_subtypes_and_supertypes_cover_inheritance_and_typealiases` |
//! | Ambiguous, missing and malformed targets return contract exit codes and never truncate ambiguity candidates. | an error path that no source file can reach | REQ-0723, REQ-0729 | `tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs::ambiguous_not_found_and_invalid_targets_return_contract_exit_codes` |
//! | Cancelled navigation queries unwind at the Salsa cancellation boundary without producing partial answers. | concurrency or cancellation | REQ-0760 | `tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs::cancelled_navigation_query_stops_at_salsa_cancellation_boundary` |
//! | Omitted library overload groups count each owning class once per group and omit zero-count notices at exact limits. | a pure data structure or algorithm | REQ-0730 | `tests/crates/vlied-tests/tests/it/navigation_listing_contract.rs::omitted_overloads_count_each_class_once_per_group` |
//! | Symbol searches enforce scope and source-root rules, filter declaration kinds and deduplicate multi-compilation files. | configuration, project-model or command-line parsing | REQ-0720, REQ-0725 | `tests/crates/vlied-tests/tests/it/navigation_listing_contract.rs::symbols_scope_and_source_root_validation_rejects_invalid_combinations` |
//! | Outlines preserve preorder nesting depth and count skipped descendants under result limits. | a pure data structure or algorithm | REQ-0730 | `tests/crates/vlied-tests/tests/it/navigation_inspection_contract.rs::outline_limit_counts_skipped_descendants_and_sets_omitted_files_to_one` |
//! | Hover and type-at cover positions, declaration fallbacks, language spelling, libraries and target errors. | a pure data structure or algorithm | REQ-0725 | `tests/crates/vlied-tests/tests/it/navigation_inspection_contract.rs::type_at_renders_java_kotlin_library_fallback_and_error_cases` |
//!
//! ## Review exclusions
//!
//! - Cross-process daemon parity for CLI navigation flags is exercised in
//!   the CLI integration suite rather than isolated crate tests.

pub mod navigation;
