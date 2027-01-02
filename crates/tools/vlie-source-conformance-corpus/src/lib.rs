// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pinned upstream source files, lexer/parser/HIR conformance, and
//! compiler verdict comparison.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | --- | --- | --- | --- |
//! | CLI command dispatch is re-entrant and rejects unknown download languages | configuration, project-model or command-line parsing | REQ-8936 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_cli_and_toolchains.rs::cli_run_is_reentrant_and_rejects_unknown_download_language` |
//! | Detached child completion records errors and exit codes to its log | configuration, project-model or command-line parsing | REQ-7047 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_cli_and_toolchains.rs::finish_check_corpus_propagates_attached_errors_and_logs_detached_exit` |
//! | Unknown project selection fails naming the missing corpus project | configuration, project-model or command-line parsing | REQ-7047 | `tests/crates/vlie-corpus-tests/tests/it/cli.rs::detached_child_records_error_at_entry_point` |
//! | Every upstream source is pinned to a full 40-character commit hash | configuration, project-model or command-line parsing | REQ-8120 | `tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs::every_source_is_pinned_to_a_full_commit_hash` |
//! | Updating a source pin replaces cached files cleanly and rejects unpinned caches | configuration, project-model or command-line parsing | REQ-8120 | `tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs::a_new_pin_drops_the_files_it_no_longer_has` |
//! | Multi-file Java and Kotlin fixture extraction routes units by file language and skips script-only bundles | configuration, project-model or command-line parsing | REQ-3702 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_cli_and_toolchains.rs::extract_project_handles_unsupported_extension_and_multifile_bundles` |
//! | Maven `toolchains.xml` merging escapes paths, preserves existing entries, and backs up the original file | configuration, project-model or command-line parsing | REQ-7053 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_cli_and_toolchains.rs::corpus_toolchains_installs_and_merges_maven_toolchains_xml_end_to_end` |
//! | `corpus toolchains` rejects an empty `mise where` stdout before modifying Maven toolchains | an error path that no source file can reach | REQ-7053 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_cli_and_toolchains.rs::corpus_toolchains_rejects_empty_mise_where_stdout` |
//! | Whole-cache `corpus check` scans every pinned Java and Kotlin source and rejects unknown cache subdirectories | configuration, project-model or command-line parsing | REQ-3700 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_check_and_reports.rs::check_in_whole_cache_scan_succeeds_with_minimal_pinned_sources` |
//! | `javac` manifest validation enforces schema fields and the 50-byte error-position tolerance | a pure data structure or algorithm | REQ-8080 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_check_and_reports.rs::javac_manifest_validates_schema_fields_and_position_tolerance_boundary` |
//! | Allowlist validation rejects invalid corpus paths and invalid suppressions independently | configuration, project-model or command-line parsing | REQ-3708 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_check_and_reports.rs::allowlist_rejects_invalid_paths_and_invalid_suppressions_independently` |
//! | Failing units save their source, reconstructed text, and failure messages to the failures directory | an error path that no source file can reach | REQ-8938 | `tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs::saves_source_reconstruction_and_failures` |
//! | HIR checking captures Salsa panics across Java and Kotlin units | an error path that no source file can reach | REQ-3700 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_check_and_reports.rs::hir_check_captures_salsa_panics_and_lowers_mixed_java_kotlin_units` |
//! | `corpus compare` fails on missing baseline projects, unit panics, HIR arena violations, and read errors | a pure data structure or algorithm | REQ-7918 | `tests/crates/vlie-corpus-tests/tests/it/source_corpus_check_and_reports.rs::corpus_compare_fails_on_missing_projects_panics_arena_violations_and_read_errors` |
//!
//! Live `mise` toolchain installs and upstream Git fetches require network
//! access and are verified in CI workflows; their XML merging, pin checks,
//! and parser/comparison logic are unit-tested offline.

/// Parsed commands and command dispatch.
pub mod cli;
/// Downloading, dumping, and checking the upstream source corpora.
pub mod corpus;
