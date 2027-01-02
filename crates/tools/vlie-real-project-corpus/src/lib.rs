// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pinned real-world project checkout, model preparation, diagnostic
//! baselines, and corpus reporting.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | --- | --- | --- | --- |
//! | Git checkout isolates hook environment variables and surfaces command errors | an error path that no source file can reach | — | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_sync_and_jdk.rs::checkout_git_initializes_repo_and_reports_command_failures` |
//! | Peak-RSS child wrapper disables the daemon and runs child processes | an error path that no source file can reach | REQ-7033 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_sync_and_jdk.rs::rusage_command_sets_no_daemon_and_runs_child_with_output` |
//! | Peak-RSS command construction rejects missing and non-file executable paths | an error path that no source file can reach | — | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_sync_and_jdk.rs::rusage_command_rejects_missing_and_non_file_binary_paths` |
//! | Catalog project names, repos, and commit SHAs are unique and valid | configuration, project-model or command-line parsing | REQ-7078 | `tests/crates/vlie-corpus-tests/tests/it/project_catalog.rs::project_names_and_repos_are_unique` |
//! | OpenJDK modeling writes `.vlie/project.json` when a matching JDK is installed | configuration, project-model or command-line parsing | REQ-7076 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_sync_and_jdk.rs::openjdk_ensure_model_writes_project_config_for_minimal_jdk_tree` |
//! | OpenJDK modeling deletes stale models and names the missing JDK version when absent | an error path that no source file can reach | REQ-7077 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_sync_and_jdk.rs::openjdk_ensure_model_deletes_stale_model_when_jdk_is_missing` |
//! | OpenJDK makefile evaluation parses flags, deduplicates excludes, and skips JDK 8 makefiles | configuration, project-model or command-line parsing | REQ-7076 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_sync_and_jdk.rs::openjdk_makefile_evaluator_parses_flags_deduplicates_excludes_and_skips_jdk8` |
//! | Sync rejects failing Maven and Gradle builds, discards corrupt models, and re-syncs when referenced archives disappear | an error path that no source file can reach | REQ-7057 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_sync_and_jdk.rs::sync_ensure_synced_recovers_from_corrupt_model_and_missing_archives` |
//! | Build-time sync fingerprint covers every workspace sync crate and capture source | configuration, project-model or command-line parsing | REQ-3751 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_sync_and_jdk.rs::sync_fingerprint_covers_all_sync_dispatch_crates_and_existing_sources` |
//! | Cache key rejects unreadable baselines, distinguishes missing from empty baselines, and round-trips cached runs | a pure data structure or algorithm | REQ-7031 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_cache_and_run.rs::cache_key_rejects_unreadable_baseline_and_distinguishes_missing_from_empty` |
//! | Report rendering handles short commits, delta summaries, and `InFlight` panic safety | a pure data structure or algorithm | REQ-7043 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_cache_and_run.rs::render_delta_formats_crash_determinism_other_env_truncation_and_unchanged` |
//! | Concurrency cap clamps zero cores and bounds concurrent jobs by peak memory | concurrency or cancellation | REQ-7046 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_cache_and_run.rs::job_count_clamps_zero_cores_and_memory_bounds` |
//! | Exit status prioritizes crashes over regressions over clean runs | a pure data structure or algorithm | REQ-7026 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_cache_and_run.rs::exit_status_prioritizes_crash_over_regression_over_clean` |
//! | Whole `check-corpus` run writes its run artifact and exits with code 2 when `vlie check` crashes | an error path that no source file can reach | REQ-7026 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_cache_and_run.rs::check_corpus_run_with_crashing_stand_in_vlie_writes_artifact_and_exits_two` |
//! | `vlie check` output parser rejects malformed JSON, non-error severities, empty notices, zero lines, and empty exit-1 runs | an error path that no source file can reach | REQ-7035 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_cache_and_run.rs::run_vlie_check_rejects_unusable_output_on_each_validation_branch` |
//! | A real child exit code of 127 remains a crash with its own stderr | an error path that no source file can reach | REQ-7026 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_cache_and_run.rs::run_vlie_check_preserves_a_child_exit_code_of_127` |
//! | Merged report rejects unknown project names | configuration, project-model or command-line parsing | — | `tests/crates/vlie-corpus-tests/tests/it/project_report_contract.rs::an_unknown_project_name_is_refused` |
//! | Merged report renders fixed, baseline-less, and crashed project artifacts with job links | a pure data structure or algorithm | REQ-7033 | `tests/crates/vlie-corpus-tests/tests/it/project_corpus_cache_and_run.rs::run_report_merges_fixed_nobaseline_and_crashed_artifacts_with_run_url` |
//!
//! Static project catalog tables in `src/check_corpus/projects/{java,kotlin,mixed}.rs`
//! are declarative data guarded by catalog uniqueness tests; live Git network
//! fetches and full Maven/Gradle downloads are exercised in the nightly workflow.

/// Running and reporting the real-world project corpus checks.
pub mod check_corpus;
/// Git checkout operations shared by source and project corpus preparation.
pub mod checkout;
/// Real-world corpus project metadata shared by checks and benchmarks.
#[path = "check_corpus/projects/mod.rs"]
pub mod projects;
/// Running a child under a peak-resident-set reporter, shared with the benchmarks.
pub mod rusage;
