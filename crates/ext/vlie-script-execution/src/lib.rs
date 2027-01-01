// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Script execution state, snapshot analysis, resource limits and staged transaction validation.
//!
//! A run owns its snapshot, cancellation and charging state. The staged edit
//! set assembles primitives, projects intermediate source changes, and checks
//! final transactions before the embedding host can admit or publish them.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An empty loop, a comprehension and host calls all spend the tick budget. | an error path that no source file can reach | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_runaway_loop_stops_at_the_tick_budget` |
//! | Ticks after the last host call count against the budget. | an error path that no source file can reach | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_run_whose_ticks_pass_the_budget_after_the_last_call_fails` |
//! | The deadline ends a host call that never returns. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/limits.rs::the_deadline_ends_a_host_call_that_never_returns` |
//! | The deadline unwinds the threads an analysis started. | concurrency or cancellation | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/cancellation.rs::the_deadline_unwinds_the_workers_of_an_analysis` |
//! | A request that arrives inside a query of `refs` unwinds it there. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/cancellation.rs::a_cancelled_run_unwinds_the_query_refs_is_in` |
//! | A cancelled run releases its snapshot and the next one succeeds. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_run_cancelled_during_refs_releases_its_snapshot` |
//! | One edit restarts the run on the new state alone. | incremental recomputation | REQ-0665 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_run_restarts_once_on_the_newer_snapshot` |
//! | A second edit ends the run. | incremental recomputation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/limits.rs::a_second_edit_during_the_run_ends_it` |
//! | A merged transform that introduces an error in a Java or Kotlin dependent is refused. | a pure data structure or algorithm | REQ-0643 | `tests/crates/vlie-script-tests/tests/it/semantic.rs::semantic_gate_checks_java_and_kotlin_dependents_of_a_java_edit` |
//! | Existing errors survive shifts and a new error in a different declaration refuses the transform. | incremental recomputation | REQ-0643 | `tests/crates/vlie-script-tests/tests/it/semantic.rs::semantic_gate_preserves_existing_errors_but_refuses_a_replacement_error` |
//! | Created source is analyzed and the original workspace membership is restored. | incremental recomputation | REQ-0652 | `tests/crates/vlie-script-tests/tests/it/semantic.rs::semantic_gate_checks_created_files_and_restores_membership` |
//! | Runs at the same time answer as each does alone. | concurrency or cancellation | REQ-0666 | `tests/crates/vlie-script-tests/tests/it/limits.rs::concurrent_runs_answer_as_they_do_alone` |
//! | Transaction calls are refused in read-only mode and the edit union retains verification and overlap checks. | an error path that no source file can reach | REQ-6221 | `tests/crates/vlie-script-tests/tests/it/edits.rs::transaction_calls_require_an_explicit_staging_mode` |
//! | Reads after staging and `tx.check` see staged edits, creates, renames, and deletes without mutating the base snapshot. | incremental recomputation | REQ-0668 | `tests/crates/vlie-script-tests/tests/it/edits.rs::reads_after_staging_see_staged_edits_creates_renames_and_deletes` |
//! | Mixed `tx` and `ctx.edits` staging invalidates the cached staged snapshot. | incremental recomputation | REQ-0668 | `tests/crates/vlie-script-tests/tests/it/edits.rs::mixed_tx_and_ctx_edits_invalidates_staged_cache` |
//! | Repeated staging and reading charges each re-snapshot to the tick budget and stops cleanly. | an error path that no source file can reach | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/limits.rs::staging_and_reading_in_a_loop_stops_at_the_tick_budget` |
//! | A runaway loop in a script declaring `ARGS` reports the configured tick limit. | an error path that no source file can reach | REQ-0784 | `tests/crates/vlie-script-tests/tests/it/limits.rs::runaway_loop_with_inline_args_reports_configured_tick_limit` |
//! | A primitive absorbs only contained edits and unions compilation-view edits without duplicates. | a pure data structure or algorithm | REQ-0643 | `tests/crates/vlie-script-tests/tests/it/ext_contracts/edit_merge.rs::one_primitive_absorbs_only_contained_overlaps` |
//! | The draft gate leaves a live read handle valid after rejection or unwind. | concurrency or cancellation | REQ-0643 | `tests/crates/vlie-script-tests/tests/it/semantic.rs::semantic_gate_keeps_live_read_handles_through_failure_and_unwind` |
//! | A semantic gate and delta read warm diagnostics, creating one draft for trial edits and none for unchanged or refused transactions. | incremental recomputation | REQ-0643, REQ-6221 | `tests/crates/vlie-script-tests/tests/it/semantic.rs::semantic_gate_reuses_warm_diagnostics_and_creates_only_trial_drafts` |
//! | The semantic gate catches scoped cancellation. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/ext_contracts/semantic_read.rs::semantic_gate_read_catches_checkpoint_cancellation` |
//! | A run strips its workspace path prefix and distinguishes explicit cancellation from a changed revision. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-script-tests/tests/it/ext_contracts/run.rs::shown_path_strips_root_slash_and_draft_errors_preserve_their_cause` |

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

