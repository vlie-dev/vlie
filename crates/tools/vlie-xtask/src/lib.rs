// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cargo xtask command dispatcher for development automation without linking analysis
//! crates.

//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The dispatcher exposes all development jobs | configuration, project-model or command-line parsing | — | `tests/xtask_contracts/cli.rs::dispatcher_exposes_every_development_job` |
//! | Forwarded commands preserve every argument | configuration, project-model or command-line parsing | — | `tests/xtask_contracts/cli.rs::dispatcher_forwards_flags_and_arguments_verbatim` |
//! | A forwarded process exit status is propagated | pure data structure or algorithm | — | `tests/xtask_contracts/forwarded.rs::a_forwarded_job_keeps_its_exit_status` |
//! | Cache families keep their newest entries | pure data structure or algorithm | — | `tests/xtask_contracts/caches.rs::each_family_keeps_its_newest_caches` |
//! | Retirement rechecks main before each deletion | port contract | REQ-9420 | `tests/xtask_contracts/caches.rs::retirement_rechecks_main_before_every_deletion` |
//! | A pull request selects only required checks | pure data structure or algorithm | — | `tests/xtask_contracts/ci_select.rs::a_pull_request_never_runs_the_full_gate` |
//! | Compiler cache consolidation counts distinct keys | pure data structure or algorithm | — | `tests/xtask_contracts/compiler_cache.rs::consolidation_counts_the_distinct_union_before_retaining_a_bounded_cache` |
//! | Gold coverage and unit coverage are separate | pure data structure or algorithm | — | `tests/xtask_contracts/coverage_combine.rs::gold_never_counts_for_unit_tests_and_tools_never_for_the_product` |
//! | Coverage compares identical crate subsets | pure data structure or algorithm | — | `tests/xtask_contracts/coverage_comparison.rs::a_fall_compares_only_the_identical_crate_subset` |
//! | Coverage export deduplicates instantiations and excludes unrelated files | pure data structure or algorithm | — | `tests/xtask_contracts/coverage_export.rs::instantiations_are_one_function_and_other_files_are_left_out` |
//! | Companion tests count toward their owner | pure data structure or algorithm | — | `tests/xtask_contracts/coverage_measure.rs::companion_tests_count_toward_their_package` |
//! | Coverage parts reject malformed and nonfinite durations | error path | REQ-9420 | `tests/xtask_contracts/coverage_measure.rs::malformed_or_nonfinite_junit_times_never_enter_a_coverage_part` |
//! | Coverage identifies changed lines outside unit tests | pure data structure or algorithm | — | `tests/xtask_contracts/coverage_render.rs::a_pull_request_names_the_changed_lines_that_no_test_reaches` |
//! | Main reuses the reports of a successful merge group | pure data structure or algorithm | — | `tests/xtask_contracts/coverage_reuse.rs::main_takes_the_report_of_its_merge_group` |
//! | Coverage excludes test-only code | pure data structure or algorithm | — | `tests/xtask_contracts/coverage_source.rs::test_code_and_listed_files_are_not_counted` |
//! | Main takes only the exact merge-group debug build | pure data structure or algorithm | — | `tests/xtask_contracts/exact_build.rs::main_takes_the_build_of_the_queue_and_never_one_of_a_pull_request` |
//! | Exact-build restoration checks every required program before mode changes | port contract | REQ-9420 | `tests/xtask_contracts/exact_build.rs::exact_build_requires_every_program_before_restoring_any_mode` |
//! | Fuzz failures are identified from Cargo output | configuration, project-model or command-line parsing | — | `tests/xtask_contracts/fuzz.rs::only_the_message_of_cargo_fuzz_is_a_failure` |
//! | Selected jobs may not be skipped | pure data structure or algorithm | — | `tests/xtask_contracts/gate.rs::an_unselected_job_may_be_skipped_and_a_selected_one_may_not` |
//! | A repeated HikariCP preparation uses the mirror | pure data structure or algorithm | — | `tests/xtask_contracts/hikaricp.rs::a_repeated_attempt_asks_the_mirror` |
//! | Preparation requires both a successful command and the project model | port contract | REQ-9420 | `tests/xtask_contracts/hikaricp.rs::preparation_retries_until_both_command_and_model_succeed` |
//! | Job timing summaries identify the longest slow step | pure data structure or algorithm | — | `tests/xtask_contracts/job_durations.rs::completed_jobs_report_totals_and_the_longest_step_above_the_target` |
//! | Mutation selects packages and tools independently of the measurement | pure data structure or algorithm | REQ-9443 | `tests/xtask_contracts/mutation.rs::mutation_selection_passes_each_package_separately_and_prepares_its_tools` |
//! | Mutation rejects empty, duplicate, unknown and uncovered package selections | error path | REQ-9443 | `tests/xtask_contracts/mutation.rs::mutation_selection_refuses_unknown_duplicate_uncovered_or_empty_packages` |
//! | Publication stops on failures outside its explicit list | pure data structure or algorithm | — | `tests/xtask_contracts/nightly_decide.rs::without_a_list_every_failure_stops_the_publication` |
//! | A passing commit is skipped by the next nightly gate | pure data structure or algorithm | — | `tests/xtask_contracts/nightly_gate.rs::a_commit_that_passed_is_not_run_again` |
//! | Nightly build identifiers combine the date and commit | pure data structure or algorithm | — | `tests/xtask_contracts/nightly_package.rs::the_build_id_has_the_date_and_the_commit` |
//! | Every result except success counts as a nightly failure | pure data structure or algorithm | — | `tests/xtask_contracts/nightly_parts.rs::every_result_but_success_is_a_failure` |
//! | Pruning retains newest nightly releases regardless of list order | pure data structure or algorithm | — | `tests/xtask_contracts/nightly_prune.rs::the_newest_builds_stay_in_any_order_of_the_list` |
//! | Pruning removes a release before its tag | port contract | REQ-9420 | `tests/xtask_contracts/nightly_prune.rs::pruning_dry_run_and_retries_preserve_release_before_tag_order` |
//! | Nightly tags use the build date | pure data structure or algorithm | — | `tests/xtask_contracts/nightly_publish.rs::the_tag_has_the_date_of_the_build` |
//! | Nightly tracking ignores pull requests with the failure label | pure data structure or algorithm | — | `tests/xtask_contracts/nightly_track.rs::a_pull_request_with_the_label_is_not_the_issue` |
//! | Nightly tracking closes each real issue once | port contract | REQ-9420 | `tests/xtask_contracts/nightly_track.rs::tracking_a_passing_run_comments_then_closes_each_open_issue_once` |
//! | A full oracle run selects every shard | pure data structure or algorithm | — | `tests/xtask_contracts/oracle.rs::a_full_run_has_every_shard_of_every_suite` |
//! | The test environment pins each reference javac JDK | configuration, project-model or command-line parsing | — | `tests/xtask_contracts/prepare_env.rs::a_jdk_is_pinned_for_every_reference_javac` |
//! | Layer activation requires every directory and regular JAR | port contract | REQ-9420 | `tests/xtask_contracts/prepare_env.rs::activation_requires_every_directory_and_regular_jar_before_returning_a_plan` |
//! | Compiler cache staging checks archive bodies before eviction or observation | port contract | REQ-9420 | `tests/xtask_contracts/compiler_cache.rs::a_corrupt_delta_body_leaves_retained_objects_and_observations_intact` |
//! | Failed cache publication preserves original objects | error path | REQ-9420 | `tests/xtask_contracts/compiler_cache.rs::an_archive_publication_failure_restores_the_original_object_set` |
//! | Cache adapters agree on copy and publication | port contract | REQ-9420 | `tests/xtask_contracts/compiler_cache.rs::cache_adapters_agree_on_new_entry_copy_staging_and_publication` |
//! | Cache delta requires a fresh regular destination within the budget | error path | REQ-9420 | `tests/xtask_contracts/compiler_cache.rs::delta_respects_size_budget_and_refuses_a_nonempty_or_linked_output` |
//! | Coverage rejects malformed counts and region positions | error path | REQ-9420 | `tests/xtask_contracts/coverage_export.rs::malformed_counts_and_regions_cannot_become_coverage_hits` |
//! | Unit measurement checks exact execution before writing verdict and evidence | port contract | REQ-9420 | `tests/xtask_contracts/coverage_measure.rs::unit_measurement_checks_exact_execution_before_publishing_verdict_and_evidence` |
//! | Command gold accepts only the independent fixture language | pure data structure or algorithm | — | `tests/xtask_contracts/coverage_measure.rs::command_gold_fixture_shares_require_the_independent_language` |
//! | Command gold coverage exports the instrumented runner, client and engine | port contract | REQ-9420 | `tests/xtask_contracts/coverage_measure.rs::command_gold_measures_the_instrumented_client_and_engine` |
//! | Gold verdict survives a failed export and the fixture selection is exact | port contract | REQ-9420 | `tests/xtask_contracts/coverage_measure.rs::gold_measurement_separates_test_failure_from_export_failure_and_preserves_fixture_selection` |
//! | Source inventory counts shared production sources and directory binaries | port contract | REQ-9420 | `tests/xtask_contracts/coverage_source.rs::shared_source_and_directory_binary_targets_are_counted_as_product` |
//! | Source inventory refuses module cycles and escapes | error path | REQ-9420 | `tests/xtask_contracts/coverage_source.rs::module_inventory_refuses_cycles_and_paths_outside_the_checkout` |
//! | Coverage artifact traversal reads regular JSON files and rejects links | port contract | REQ-9420 | `tests/xtask_contracts/coverage_combine.rs::artifact_traversal_refuses_symlinks_and_reads_only_regular_json_parts` |
//! | Exact-build publication validates every source before writing its manifest | port contract | REQ-9420 | `tests/xtask_contracts/exact_build.rs::exact_build_publication_validates_sources_and_never_certifies_partial_copy` |
//! | Coverage lookup polls the trusted run before searching its artifact | port contract | REQ-9420 | `tests/xtask_contracts/coverage_reuse.rs::coverage_lookup_polls_the_trusted_run_before_searching_for_its_artifact` |
//! | Pruning deletes draft tags independently of the completed-build retention limit | port contract | REQ-9420 | `tests/xtask_contracts/nightly_prune.rs::unfinished_nightly_drafts_lose_their_tags_even_below_the_retention_limit` |
//! | Mutation refuses fixture programs not built by nextest for each mutation | error path | REQ-9443 | `tests/xtask_contracts/mutation.rs::mutation_requires_current_mutant_fixture_programs` |
//! | Empty job inventories have zero runner minutes and no elapsed time | pure data structure or algorithm | REQ-9420 | `tests/xtask_contracts/job_durations.rs::empty_and_pending_job_inventories_do_not_report_elapsed_time` |
//! | Job and step timestamps must form nonnegative intervals | error path | REQ-9420 | `tests/xtask_contracts/job_durations.rs::malformed_job_and_step_intervals_never_produce_negative_durations` |
//! | Pruning does not delete a draft tag when deleting its release fails | port contract | REQ-9420 | `tests/xtask_contracts/nightly_prune.rs::pruning_a_draft_waits_for_release_deletion_before_deleting_its_tag` |

use std::process::{ExitCode, ExitStatus};

pub mod ci;
pub mod cli;
pub mod nightly;

/// The status a child ended with, as this process's own.
pub fn exit_code(status: ExitStatus) -> ExitCode {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None::<i32>;
    // A shell reports a child that a signal ended as 128 and the signal.
    let code = status.code().or(signal.map(|signal| 128 + signal));
    ExitCode::from(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}
