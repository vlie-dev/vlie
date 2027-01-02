// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Script execution state, error construction, path projection, snapshot
//! analysis, resource limits and staged transaction validation.
//!
//! A run owns its snapshot, cancellation and charging state. The staged edit
//! set assembles primitives, projects intermediate source changes, and checks
//! final transactions before the embedding host can admit or publish them.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An empty loop, a comprehension and host calls all spend the tick budget. | an error path | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_runaway_loop_stops_at_the_tick_budget` |
//! | Ticks after the last host call count against the budget. | an error path | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_run_whose_ticks_pass_the_budget_after_the_last_call_fails` |
//! | The deadline ends a host call that never returns. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/limits.rs::the_deadline_ends_a_host_call_that_never_returns` |
//! | The deadline unwinds the threads an analysis started. | concurrency or cancellation | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/cancellation.rs::the_deadline_unwinds_the_workers_of_an_analysis` |
//! | A request that arrives inside a query of `refs` unwinds it there. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/cancellation.rs::a_cancelled_run_unwinds_the_query_refs_is_in` |
//! | A cancelled run releases its snapshot and the next one succeeds. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_run_cancelled_during_refs_releases_its_snapshot` |
//! | One edit restarts the run on the new state alone. | incremental recomputation | REQ-0665 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_run_restarts_once_on_the_newer_snapshot` |
//! | A second edit ends the run. | incremental recomputation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_second_edit_during_the_run_ends_it` |
//! | A merged transform that introduces an error in a Java or Kotlin dependent is refused. | a pure data structure or algorithm | REQ-0643 | `tests/crates/vlie-script-execution-tests/tests/it/semantic.rs::semantic_gate_checks_java_and_kotlin_dependents_of_a_java_edit` |
//! | Capped analysis refuses both gate entry points; complete analysis admits the same edit. | an error path | REQ-0643 | `tests/crates/vlie-script-execution-tests/tests/it/semantic.rs::semantic_gate_refuses_capped_analysis_and_accepts_complete_analysis` |
//! | A failed diagnostic stage refuses both gate entry points; the recovered analysis admits the same edit. | an error path | REQ-0643 | `tests/crates/vlie-script-execution-tests/tests/it/semantic.rs::semantic_gate_refuses_partial_analysis_and_accepts_complete_analysis` |
//! | Existing errors survive shifts and a new error in a different declaration refuses the transform. | incremental recomputation | REQ-0643 | `tests/crates/vlie-script-execution-tests/tests/it/semantic.rs::semantic_gate_preserves_existing_errors_but_refuses_a_replacement_error` |
//! | Created source is analyzed and the original workspace membership is restored. | incremental recomputation | REQ-0652 | `tests/crates/vlie-script-execution-tests/tests/it/semantic.rs::semantic_gate_checks_created_files_and_restores_membership` |
//! | Runs at the same time answer as each does alone. | concurrency or cancellation | REQ-0666 | `tests/crates/vlie-script-tests/tests/it/limits.rs::concurrent_runs_answer_as_they_do_alone` |
//! | Transaction calls are refused in read-only mode and the edit union retains verification and overlap checks. | an error path | REQ-6221 | `tests/crates/vlie-script-tests/tests/it/edits.rs::transaction_calls_require_an_explicit_staging_mode` |
//! | Reads after staging and `tx.check` see staged edits, creates, renames, and deletes without mutating the base snapshot. | incremental recomputation | REQ-0668 | `tests/crates/vlie-script-tests/tests/it/edits.rs::reads_after_staging_see_staged_edits_creates_renames_and_deletes` |
//! | Mixed `tx` and `ctx.edits` staging invalidates the cached staged snapshot. | incremental recomputation | REQ-0668 | `tests/crates/vlie-script-tests/tests/it/edits.rs::mixed_tx_and_ctx_edits_invalidates_staged_cache` |
//! | Repeated staging and reading charges each re-snapshot to the tick budget and stops cleanly. | an error path | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/limits.rs::staging_and_reading_in_a_loop_stops_at_the_tick_budget` |
//! | A runaway loop in a script declaring `ARGS` reports the configured tick limit. | an error path | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/limits.rs::runaway_loop_with_inline_args_reports_configured_tick_limit` |
//! | A primitive absorbs only contained edits and unions compilation-view edits without duplicates. | a pure data structure or algorithm | — | `tests/crates/vlie-script-execution-tests/tests/it/edit_merge.rs::one_primitive_absorbs_only_contained_overlaps` |
//! | The draft gate leaves a live read handle valid after rejection or unwind. | concurrency or cancellation | REQ-0643 | `tests/crates/vlie-script-execution-tests/tests/it/semantic.rs::semantic_gate_keeps_live_read_handles_through_failure_and_unwind` |
//! | A semantic gate and delta read warm diagnostics, creating one draft for trial edits and none for unchanged or refused transactions. | incremental recomputation | REQ-0643, REQ-6221 | `tests/crates/vlie-script-execution-tests/tests/it/semantic.rs::semantic_gate_reuses_warm_diagnostics_and_creates_only_trial_drafts` |
//! | The semantic gate catches scoped cancellation. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/semantic_read.rs::semantic_gate_read_catches_checkpoint_cancellation` |
//! | A run strips its workspace path prefix and distinguishes explicit cancellation from a changed revision. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::shown_path_strips_root_slash_and_draft_errors_preserve_their_cause` |
//! | Configured limits preserve unspecified defaults and saturate conversion to bytes. | a pure data structure or algorithm | REQ-0784 | `tests/crates/vlie-script-execution-tests/tests/it/limits.rs::limits_keep_defaults_for_unspecified_settings_and_convert_mib_safely` |
//! | The aggregate host and evaluator tick budget admits its exact boundary and stops on excess. | an error path | REQ-0784 | `tests/crates/vlie-script-execution-tests/tests/it/limits.rs::host_and_evaluator_costs_meet_the_budget_exactly_then_stop` |
//! | Accumulating a host tick charge cannot wrap the counted budget. | an error path | REQ-0784 | `tests/crates/vlie-script-execution-tests/tests/it/limits.rs::a_large_host_charge_cannot_wrap_the_tick_budget` |
//! | Errors retain context and the exact resource-limit messages. | a pure data structure or algorithm | REQ-0784 | `tests/crates/vlie-script-execution-tests/tests/it/errors.rs::execution_errors_preserve_context_in_their_public_messages` |
//! | Glob syntax is validated and stars match path components as documented. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-script-execution-tests/tests/it/selection.rs::glob_stars_respect_path_components_and_invalid_patterns_fail` |
//! | File selection unions manifest conditions, intersects call globs and lists in path order. | a pure data structure or algorithm | — | `tests/crates/vlie-script-execution-tests/tests/it/selection.rs::matching_files_combines_glob_and_name_preconditions_in_path_order` |
//! | Base reads restore their owned snapshot after a reentrant refusal or unwind. | concurrency or cancellation | REQ-0783 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::base_read_releases_snapshot_on_reentrant_refusal_and_unwind` |
//! | The first stop reason persists and new reads are refused. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::run_retains_first_stop_reason_and_refuses_reads_after_stop` |
//! | The edit set preserves its primitive data for finalization and invalidates handle versions. | incremental recomputation | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::edit_set_projects_versions_and_preserves_returned_transaction` |
//! | A run hands the host analysis the selected files and requested diagnostic mode. | a port contract or isolated crate boundary | REQ-0782 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::selected_analysis_checks_only_the_requested_files_and_mode` |
//! | Staged trials match exactly the physical edit, delete, and create inputs and optional allocated identities. | a pure data structure or algorithm | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/snapshot.rs::trial_matches_physical_inputs_order_independently_and_checks_identity` |
//! | Only a staged snapshot carrying physical inputs transfers as a reusable trial. | a pure data structure or algorithm | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/snapshot.rs::staged_snapshot_transfers_only_trials_with_known_physical_inputs` |
//! | Default host methods refuse path escapes and missing capabilities. | a port contract or isolated crate boundary | — | `tests/crates/vlie-script-execution-tests/tests/it/snapshot.rs::default_analysis_port_checks_paths_and_reports_unsupported_operations` |
//! | Separate primitive edits refuse overlap and retain adjacent disjoint changes. | a pure data structure or algorithm | — | `tests/crates/vlie-script-execution-tests/tests/it/edit_merge.rs::merge_rejects_overlaps_across_primitives_and_keeps_disjoint_edits` |
//! | Line ending conversion preserves CRLF and is idempotent. | a pure data structure or algorithm | — | `tests/crates/vlie-script-execution-tests/tests/it/edit_merge.rs::crlf_conversion_is_idempotent_and_preserves_other_characters` |
//! | Watched work gets periodic observations and joins its watcher after normal return and unwind. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/watch.rs::watcher_runs_while_work_is_live_and_joins_when_work_returns` |
//! | Cancellation observed by the watcher reaches the active call. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/watch.rs::cancellable_provides_a_live_handle_and_observes_cancellation` |
//! | Semantic reads refuse a pre-cancelled call and propagate unrelated errors unchanged. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/semantic_read.rs::semantic_gate_read_checks_precancel_and_keeps_regular_errors` |
//! | Mode and stability admission precede host-call charges. | a pure data structure or algorithm | REQ-0795 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::host_call_admission_checks_mode_and_stability_before_charging` |
//! | Staged reads cost one projection per edit revision and one turn charge per read. | incremental recomputation | REQ-0784 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::staged_reads_charge_projection_once_per_content_revision_and_per_call` |
//! | Staged read budget refusal precedes entry into the host port. | an error path | REQ-0784 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::staged_budget_refusal_happens_before_the_port_is_invoked` |
//! | A line-index cache entry also names the source content hash. | incremental recomputation | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::line_index_cache_uses_content_hash_as_well_as_file_identity` |
//! | Overlay reads preserve latest path provenance and stop on invalid input. | a port contract or isolated crate boundary | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::overlay_reads_record_latest_provenance_and_stop_on_invalid_input` |
//! | Private staged drafts are reused when projected text is identical while newly unchanged checked files are retained. | incremental recomputation | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::private_draft_is_reused_for_identical_projected_changes_and_merges_unchanged_files` |
//! | An unchanged staged edit checks its original file without building a draft. | incremental recomputation | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::unchanged_staged_edit_reads_base_and_checks_only_unchanged_target` |
//! | Only the exact returned transaction receives a previously built reusable trial. | incremental recomputation | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::retain_staged_trial_hands_off_only_the_exact_returned_projection_once` |
//! | A failed draft leaves its base readable and may be rebuilt. | a port contract or isolated crate boundary | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::failed_private_draft_keeps_base_and_can_be_rebuilt` |
//! | A cancelled or changed draft stops the run before reading and retains its reason. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::staged_draft_cancellation_and_changed_revision_stop_before_reading` |
//! | A checkpoint from staged query work becomes cancellation instead of unwinding the evaluator. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::checkpoint_cancellation_inside_a_private_draft_is_not_a_host_panic` |
//! | An unrelated unwind during a staged query restores the cached draft. | concurrency or cancellation | REQ-0783 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::unwinding_a_private_draft_read_keeps_the_draft_for_the_next_read` |
//! | The staged projection describes all touched physical source paths, texts, moves, creates and deletes. | a port contract or isolated crate boundary | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::projection_prepares_moves_creations_and_deletions_before_calling_the_port` |
//! | A turn that returns without reading still restores the returned base handle. | a port contract or isolated crate boundary | REQ-0783 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::turn_that_returns_without_reading_refuses_result_but_restores_base` |
//! | Deadline attribution distinguishes a recently reached check from an overdue native call. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs::deadline_reason_differentiates_idle_check_from_single_native_call` |
//! | A maximum tick budget accepts its exact boundary but refuses a true combined or accumulated overflow. | an error path | REQ-0784 | `tests/crates/vlie-script-execution-tests/tests/it/limits.rs::maximum_tick_budget_distinguishes_exact_sum_from_overflow` |
//! | Every overlay and transaction host error preserves its public message. | an error path | — | `tests/crates/vlie-script-execution-tests/tests/it/errors.rs::overlay_and_transaction_host_errors_preserve_every_public_message` |
//! | Target ambiguity errors retain the argument name, selection count and optional examples. | a pure data structure or algorithm | — | `tests/crates/vlie-script-execution-tests/tests/it/errors.rs::ambiguous_target_message_omits_examples_when_targets_empty` |
//! | Rename preview moves have sorted workspace-relative paths and missing file identities are refused. | a pure data structure or algorithm | — | `tests/crates/vlie-script-execution-tests/tests/it/run.rs::preview_moves_are_sorted_with_relative_paths_and_preserve_destinations` |
//! | Merging disjoint edits within and across primitives refuses hashes from different source snapshots. | a pure data structure or algorithm | REQ-1437 | `tests/crates/vlie-script-execution-tests/tests/it/edit_merge.rs::merge_rejects_stale_hashes_within_and_across_primitives_before_losing_provenance` |
//! | The semantic gate refuses a physical and compilation view whose source hashes disagree before admitting a trial. | a pure data structure or algorithm | REQ-1437 | `tests/crates/vlie-script-execution-tests/tests/it/semantic.rs::semantic_gate_rejects_disagreement_between_physical_and_compilation_view_hashes` |
//! | Preview permits recoverable syntax while final merge applies the configured verification policy. | a pure data structure or algorithm | — | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs::syntax_validation_distinguishes_preview_final_and_disabled_verification` |
//! | Merge refuses competing resource operations and absent source file identities. | a pure data structure or algorithm | — | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs::transaction_merge_refuses_competing_resource_operations_and_missing_files` |
//! | A source edit splitting a UTF-8 character or passing the file end is refused even in preview. | an error path | — | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs::preview_refuses_edit_ranges_that_split_utf8_or_pass_the_snapshot_end` |
//! | Postprocessing preserves CRLF and charges changed final text exactly once. | a pure data structure or algorithm | REQ-0784 | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs::postprocessing_preserves_crlf_and_charges_only_changed_final_text` |
//! | Import-block consolidation retains edits that straddle the block for normal structural validation. | a pure data structure or algorithm | — | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs::disjoint_import_edits_consolidate_but_straddling_ranges_stay_as_written` |
//! | Refused write turns do not enter query callbacks and preserve cancellation and revision errors. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs::turn_refusals_preserve_cancellation_or_revision_change_and_query_does_not_run` |
//! | Checkpoint cancellation during a write turn is settled before returning to the evaluator. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs::turn_checkpoint_cancellation_does_not_escape_into_the_evaluator` |
//! | Diagnostics and explicit overlays read the analysis bound to the active staged revision. | a port contract or isolated crate boundary | REQ-0668 | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs::diagnostic_and_overlay_reads_use_the_analysis_bound_to_the_active_draft` |
//! | A revision whose lazy load became stale stops before another host call reads it. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries/stale_revision.rs::stale_load_marker_stops_the_run_before_the_next_host_read` |
//! | Base read cancellation distinguishes local requests, pending writes, and propagated panics by revision state. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries/stale_revision.rs::base_read_distinguishes_salsa_cancellation_pending_writes_and_propagated_panics` |
//! | A stale private draft classifies an interrupted query as a revision change without staling the base. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries/stale_revision.rs::private_draft_stale_load_overrides_cancellation_reason_without_staling_the_base` |
//! | A write turn classifies propagated panics by the revision it returns. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries/stale_revision.rs::staged_turn_classifies_propagated_panics_by_the_returned_revision` |
//!
//! The semantic gate tests use an in-memory Salsa database and retain the
//! existing workspace-adapter checks. The watcher is tested by observing
//! notifications and cancellation; an OS refusal to spawn its thread has no
//! controllable input at the public API. Full script evaluation and rendering
//! are exercised by the script host companion.

pub mod edit_set;
pub mod error;
pub mod limits;
pub mod merge;
pub mod run;
pub mod selection;
pub mod semantic;
pub mod snapshot;
pub mod watch;

pub use error::ScriptError;
pub use limits::{Limits, MAX_RESULT_CHARS};
pub use watch::cancellable;

/// Diagnostic delta reported by the `no_new_errors` semantic gate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticsDelta {
    /// Count of baseline error-level diagnostics resolved by the transaction.
    pub fixed: usize,
    /// Error-level diagnostics introduced by the transaction, in CLI JSON shape.
    pub introduced: Vec<serde_json::Value>,
}
