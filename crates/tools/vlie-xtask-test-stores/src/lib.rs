// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Offline Maven and Gradle stores and editor fixture preparation.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Maven mirrors preserve repository identity and retry arguments | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::cache_falls_back_to_the_central_mirror` |
//! | A warm Maven cache needs no mirror | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::a_warm_cache_makes_no_mirror_request` |
//! | Offline Maven failures are reported distinctly | error path | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::offline_failure_and_runner_error_are_distinct` |
//! | Sync goals are downloaded and proved offline | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::the_sync_test_plugins_are_downloaded_and_then_proved_offline` |
//! | Model fixtures warm their own goals and run offline | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::the_model_project_is_warmed_and_then_run_offline` |
//! | The editor fixture stays unchanged and Maven runs offline | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::the_project_is_fixed_warmed_and_run_offline_and_sets_maven_args` |
//! | A cache hit skips warming | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::a_cache_hit_skips_the_warm_up` |
//! | Gradle schema markers are substituted from model source | configuration, project-model or command-line parsing | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::schema_substitution_replaces_every_marker` |
//! | Invalid model schema declarations fail | error path | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::invalid_or_missing_model_schema_fails` |
//! | Gradle retains reusable caches and seals the store | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::extracts_only_reusable_caches_and_marks_store_read_only` |
//! | A missing compiled init script fails before writing a store | error path | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::a_gradle_run_that_compiled_no_init_script_gives_no_store` |
//! | Only an empty or marked store can be replaced | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::refuses_to_overwrite_unrelated_non_empty_directory_and_replaces_marked_store` |
//! | Replacing a store cannot modify a link target | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::replacement_does_not_follow_links_to_other_directories_or_files` |
//! | Failed extraction retains previous Gradle store | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::a_failed_extraction_preserves_the_previous_store` |
//! | Failed initial publication cleans staged output | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::a_failed_publication_without_a_previous_store_cleans_staging` |
//! | Gradle uses an isolated offline home to compile the init script | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::gradle_compiles_the_init_script_with_an_isolated_offline_home` |
//! | A missing or failed Gradle cannot supply reusable caches | error path | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::missing_or_failed_gradle_cannot_yield_a_store_source` |
//! | Failure writing mirror settings stops the retry | error path | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::a_mirror_settings_write_failure_prevents_the_second_execution` |
//! | Environment update follows a successful offline proof | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::environment_failure_is_reported_after_the_offline_proof` |
//! | Maven batch invocation preserves arguments and process errors | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::maven_runs_in_batch_mode_with_native_arguments_and_reports_exit_or_spawn_failure` |
//! | Mirror path arguments preserve native non-UTF8 paths | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::the_mirror_settings_argument_preserves_non_utf8_paths` |
//! | A failed mirror runner propagates its own error | error path | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::a_mirror_runner_error_propagates_after_the_first_failure` |
//! | A missing sync fixture cannot start Maven | error path | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::sync_fixture_copy_failure_never_invokes_maven` |
//! | Source read and write failures prevent Maven execution | error path | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::fixture_source_read_and_write_failures_stop_before_maven` |
//! | Model-only fixtures prove their cache offline on every run | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::model_projects_probe_offline_even_on_cache_hits_and_report_incomplete_cache` |
//! | Failed warming preserves the existing environment | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::failed_warming_never_appends_the_offline_environment` |
//! | The offline environment update appends to existing settings | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::offline_environment_append_preserves_earlier_settings` |
//! | Failed publication restores the old store and permits a retry | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::failed_replacement_restores_the_original_and_a_retry_publishes_the_new_store` |
//! | Sealed store publication and backup moves use same-parent renames | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::a_sealed_directory_can_be_published_only_within_the_same_parent` |
//! | The native filesystem publishes and replaces a sealed Gradle store | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::native_publication_and_replacement_keep_the_gradle_store_read_only` |
//! | Unsuccessful restoration retains both stores | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::failed_restoration_retains_both_stores_for_recovery` |
//! | Backup move or validation failure preserves the previous store | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::a_failed_backup_move_and_failed_backup_validation_preserve_the_store` |
//! | Staging collisions are refused without modifying existing entries | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::an_existing_staging_entry_never_gets_overwritten` |
//! | Unreadable cache metadata fails while optional files are ignored | error path | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::cache_metadata_failures_are_reported_and_optional_files_are_ignored` |
//! | Non-UTF8 cache paths survive copying | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::cache_with_non_utf8_file_name_is_retained_without_text_conversion` |
//! | Sealing failures clean partial output and retain the prior store | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::sealing_failure_cleans_the_partial_target_without_changing_the_previous_store` |
//! | An unrelated destination is refused before Gradle starts | port contract | — | `tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs::preparing_a_store_rejects_an_unrelated_destination_before_running_gradle` |

pub mod gradle_store;
pub mod maven_repository;
pub mod prepare_e2e;
