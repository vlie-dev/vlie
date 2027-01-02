// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! javac and kotlinc conformance oracle (oracle) and recorded fixture
//! verdict runner (verdict).
//!
//! The conformance oracle: runs `vlie check`, `javac` and `kotlinc` on the same
//! files and reports where they disagree (ADR-0395).
//!
//! It drives the `vlie` binary as a user does and links only `vlie-diagnostics`, for
//! the descriptor table, `vlie-sync-dispatch`, for the project file it writes and
//! reads, `vlie-salsa`, for the javac options a build passes, and `vlie-library-index`,
//! for the module each archive is.
//! Run it through `cargo xtask oracle`, which forwards its arguments here
//! (ADR-0408).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | --- | --- | --- | --- |
//! | Reference JDK version parsing, Adoptium query/package selection, and archive unpacking | configuration, project-model or command-line parsing | REQ-9794 | `tests/oracle_contracts/jdk.rs::the_package_is_the_pinned_releases_archive` |
//! | Pinned JDK home validation and error reporting on version mismatch | an error path that no source file can reach | REQ-9794 | `tests/oracle_contracts/oracle_modes.rs::installed_jdk_and_reference_jdk_validate_given_home` |
//! | Reference kotlinc `build.txt` parsing and staging path separation | configuration, project-model or command-line parsing | REQ-9704 | `tests/oracle_contracts/kotlinc.rs::the_version_comes_from_build_txt` |
//! | `OracleArgs` mode conflicts, report path resolution, and `--out` handling | configuration, project-model or command-line parsing | REQ-9700 | `tests/oracle_contracts/oracle_modes.rs::oracle_args_enforces_mode_conflicts_and_requirements` |
//! | `oracle::run` rejects a nonexistent `--java` home in `--project` and `--javac-examples` modes | an error path that no source file can reach | REQ-9794 | `tests/oracle_contracts/oracle_modes.rs::oracle_run_rejects_nonexistent_java_path` |
//! | Work-directory locking blocks a second concurrent `clear_work` caller until the first lock drops | concurrency or cancellation | — | `tests/oracle_contracts/oracle_modes.rs::clear_work_blocks_second_caller_until_lock_releases` |
//! | `vlie check` exit-status and output validation rejects verdictless runs | an error path that no source file can reach | REQ-9701 | `tests/oracle_contracts/examples_and_report.rs::compare_example_exercises_roles_check_errors_and_type_capture_failures` |
//! | `javac`, `kotlinc`, and `vlie check` diagnostic line parsing and level mapping | a pure data structure or algorithm | REQ-9722 | `tests/oracle_contracts/parse.rs::javac_error_line_gives_file_position_key_and_fragment` |
//! | `FullPathJavac` launcher build, argfile quoting, and unattributed/classfile classification | an error path that no source file can reach | REQ-9809 | `tests/oracle_contracts/javac.rs::only_an_exit_with_its_verdict_is_no_failure` |
//! | Staged path lookup matches by whole path components and rejects ambiguous names | a pure data structure or algorithm | REQ-9702 | `tests/oracle_contracts/staged.rs::a_printed_path_names_a_staged_file_by_whole_components_only` |
//! | Parity report acceptance, position, code, level, related-location, and type comparison | a pure data structure or algorithm | REQ-9700 | `tests/oracle_contracts/examples_and_report.rs::report_compare_handles_level_verdicts_related_vlie_only_types_and_io` |
//! | File-mode staging, language-version module splitting, and generated `.vlie/project.json` | configuration, project-model or command-line parsing | REQ-9746 | `tests/oracle_contracts/oracle_modes.rs::stage_inputs_handles_isolation_multi_inputs_language_versions_and_errors` |
//! | `javac` diagnostic examples option parsing, role layout preparation, and pairing | configuration, project-model or command-line parsing | REQ-9747 | `tests/oracle_contracts/examples_and_report.rs::examples_parse_options_covers_all_flag_families` |
//! | Diagnostics on files javac stopped before parsing are counted as `unjudged` and kept out of `vlie_only` | a pure data structure or algorithm | REQ-6929 | `tests/oracle_contracts/oracle_modes.rs::examples_pair_and_tally_count_unjudged_diagnostics_separately` |
//! | Whole-project compilation planning, Lombok/JDK platform handling, and setup classification | configuration, project-model or command-line parsing | REQ-9789 | `tests/oracle_contracts/project.rs::failed_and_unresolved_builds_are_reported_apart` |
//! | Kotlin `testData` staging, annotation jar detection, subject planning, and verdict checking | a pure data structure or algorithm | REQ-9707 | `tests/oracle_contracts/oracle_modes.rs::subjects_plan_partitions_suites_and_read_selection_validates_manifests` |
//! | Inferred type record capture configuration, UTF-16 mapping, and malformed output rejection | a pure data structure or algorithm | REQ-9423 | `tests/oracle_contracts/oracle_modes.rs::type_records_maps_compiler_rows_and_validates_vlie_and_kotlin_files` |
//! | `VerdictArgs`, `java_version`, `helper_failure`, and `verdict::run` archive, classpath, and patch-module wiring | configuration, project-model or command-line parsing | REQ-9427 | `tests/oracle_contracts/verdict_runner.rs::verdict_run_builds_classpath_modulepath_patcharchive_and_handles_special_fixtures` |
//! | `find_java` falls back to `PATH` and surfaces a missing-JDK error when `JAVA_HOME` and `PATH` hold no `java` | an error path that no source file can reach | — | `tests/oracle_contracts/verdict_runner.rs::find_java_without_java_home_or_path_reports_missing_java` |
//! | Persistent javac worker pool reuses idle JVMs and recycles a worker once it reaches its request cap | concurrency or cancellation | — | `tests/oracle_contracts/verdict_runner.rs::persistent_java_worker_recycles_after_max_requests` |
//! | Pinned `processors:` archives resolve from the local Maven or Gradle cache onto `-processorpath` | configuration, project-model or command-line parsing | — | `tests/oracle_contracts/verdict_runner.rs::verdict_run_resolves_pinned_processors_from_local_cache` |
//! | Compact type snapshot migration (`--compact-types`) and `--type-notes` validation | configuration, project-model or command-line parsing | REQ-9423 | `tests/oracle_contracts/verdict_compact.rs::compact_types_applies_valid_type_notes_and_rejects_invalid_manifests` |
//! | Kotlin verdict FIR plugin compilation, multiplatform unit ordering, and bundled plugin flags | a pure data structure or algorithm | REQ-9427 | `tests/oracle_contracts/oracle_modes.rs::verdict_kotlin_type_plugin_and_units_cover_version_selection_and_error_paths` |
//!
//! Live network download paths in `jdk::download` and `kotlinc::download`
//! require Adoptium/GitHub HTTP responses and are excluded from offline unit
//! tests; their URL construction, package selection, SHA-256 hex encoding,
//! staging paths, and archive unpacking are unit-tested directly.

pub mod jdk;
pub mod kotlinc;
pub mod oracle;
pub mod verdict;
