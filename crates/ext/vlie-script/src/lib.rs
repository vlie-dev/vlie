// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Starlark script host over IDE queries and workspace operations, with
//! stability declarations, run budgets, and semantic transaction gates.
//!
//! A script is an extension kind, or a single file or inline text. The host
//! evaluates it once per call, on one snapshot, one thread and one evaluator
//! (REQ-0666), in the sandbox `vlie-extension-starlark` gives a plugin (REQ-0780). A
//! script reads the workspace through the queries behind the command line
//! and the language server, so all of them give one answer (REQ-0782), and
//! every value it holds is owned data that names a declaration or a place,
//! never a semantic or database value (REQ-0783).
//!
//! The crate opens no workspace and reads no file: its caller passes the
//! script's text, a [`Snapshot`] and an [`Analysis`].
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every binding is declared with its signature, and each declaration is complete. | a pure data structure or algorithm | REQ-0795 | `tests/crates/vlie-script-tests/tests/it/ext_contracts/api_bindings.rs::every_binding_is_declared_with_its_signature` |
//! | `api` reaches every declaration, within its size bounds. | a pure data structure or algorithm | REQ-6231 | `tests/it/api.rs::api_reaches_every_binding_and_type_within_its_bounds` |
//! | Every example runs and gives its declared type. | a pure data structure or algorithm | REQ-6231 | `tests/it/api.rs::every_example_runs_and_gives_its_declared_type` |
//! | A target one run gives selects the same declaration in the next. | a pure data structure or algorithm | REQ-0781 | `tests/it/answers.rs::a_target_from_one_run_selects_the_same_declaration_in_the_next` |
//! | A source type alias is a declaration with a reusable target and service answers. | a pure data structure or algorithm | REQ-0781 | `tests/it/answers.rs::a_type_alias_has_a_declaration_and_a_round_trip_target` |
//! | A nested type alias is reached through its owner and import. | a pure data structure or algorithm | REQ-0781 | `tests/it/answers.rs::a_nested_type_alias_is_reached_through_its_owner_and_import` |
//! | A library type alias is a declaration with a reusable target. | a pure data structure or algorithm | REQ-0781 | `tests/it/answers.rs::a_library_type_alias_is_a_declaration_with_a_target` |
//! | A type alias has a target distinct from a same-named function. | a pure data structure or algorithm | REQ-0781 | `tests/it/answers.rs::a_type_alias_target_distinguishes_a_same_named_function` |
//! | Alias expression and annotation uses name their alias in resolution and references. | a pure data structure or algorithm | REQ-0781 | `tests/it/answers.rs::a_type_alias_has_expression_and_annotation_references` |
//! | Aliases spelled through imports and qualifiers retain identity, even with shadowing values. | a pure data structure or algorithm | REQ-0781 | `tests/it/answers.rs::a_type_alias_expression_respects_value_shadowing_and_import_spelling` |
//! | Each part of a header has an identity, a place and the calls of a declaration. | a pure data structure or algorithm | REQ-0781 | `tests/it/parts.rs::a_parts_target_selects_it_again` |
//! | A diagnostic of another file isn't taken for one of this file's. | an error path that no source file can reach | REQ-0782 | `tests/it/answers.rs::a_diagnostic_of_another_file_is_refused` |
//! | Equal symbol matches come by path and offset, whatever order the files came in. | a pure data structure or algorithm | REQ-0787 | `tests/it/answers.rs::equal_symbol_matches_come_by_path_and_offset` |
//! | A result keeps its order and its bytes, whatever order the files came in. | a pure data structure or algorithm | REQ-0787 | `tests/it/answers.rs::a_result_keeps_its_order_and_its_bytes` |
//! | A cut read reports how many matches there are. | a pure data structure or algorithm | REQ-0786 | `tests/it/answers.rs::a_limited_read_reports_the_full_count` |
//! | A cut rename preview and cut call sites report how many there are. | a pure data structure or algorithm | REQ-0786 | `tests/it/answers.rs::a_cut_preview_and_cut_call_sites_report_the_full_count` |
//! | A refused invocation runs none of the script. | configuration, project-model or command-line parsing | REQ-0789 | `tests/it/arguments.rs::a_refused_invocation_runs_none_of_the_top_level` |
//! | A second `ARGS` is refused before the script runs. | configuration, project-model or command-line parsing | REQ-0789 | `tests/it/arguments.rs::a_second_declaration_is_refused_before_the_script_runs` |
//! | An invocation that doesn't match the declaration never runs the script. | configuration, project-model or command-line parsing | REQ-0789 | `tests/it/arguments.rs::a_mismatched_invocation_never_runs_the_script` |
//! | An empty loop, a comprehension and host calls all spend the tick budget. | an error path that no source file can reach | REQ-0784 | `tests/it/limits.rs::a_runaway_loop_stops_at_the_tick_budget` |
//! | Ticks after the last host call count against the budget. | an error path that no source file can reach | REQ-0784 | `tests/it/limits.rs::a_run_whose_ticks_pass_the_budget_after_the_last_call_fails` |
//! | A log keeps nothing after its cut. | an error path that no source file can reach | REQ-0790 | `tests/it/limits.rs::a_log_past_its_bound_keeps_nothing_after_the_cut` |
//! | An oversized result fails with its whole size and the bound. | an error path that no source file can reach | REQ-0785 | `tests/it/limits.rs::an_oversized_result_fails_with_its_size_and_the_bound` |
//! | The deadline ends a host call that never returns. | concurrency or cancellation | REQ-0788 | `tests/it/limits.rs::the_deadline_ends_a_host_call_that_never_returns` |
//! | The deadline unwinds the threads an analysis started. | concurrency or cancellation | REQ-0784 | `tests/it/cancellation.rs::the_deadline_unwinds_the_workers_of_an_analysis` |
//! | A request that arrives inside a query of `refs` unwinds it there. | concurrency or cancellation | REQ-0788 | `tests/it/cancellation.rs::a_cancelled_run_unwinds_the_query_refs_is_in` |
//! | A cancelled run releases its snapshot and the next one succeeds. | concurrency or cancellation | REQ-0788 | `tests/it/limits.rs::a_run_cancelled_during_refs_releases_its_snapshot` |
//! | One edit restarts the run on the new state alone. | incremental recomputation | REQ-0665 | `tests/it/limits.rs::a_run_restarts_once_on_the_newer_snapshot` |
//! | A second edit ends the run. | incremental recomputation | REQ-0788 | `tests/it/limits.rs::a_second_edit_during_the_run_ends_it` |
//! | A merged transform that introduces an error in a Java or Kotlin dependent is refused. | a pure data structure or algorithm | REQ-0643 | `tests/it/semantic.rs::semantic_gate_checks_java_and_kotlin_dependents_of_a_java_edit` |
//! | Existing errors survive shifts and a new error in a different declaration refuses the transform. | incremental recomputation | REQ-0643 | `tests/it/semantic.rs::semantic_gate_preserves_existing_errors_but_refuses_a_replacement_error` |
//! | Created source is analyzed and the original workspace membership is restored. | incremental recomputation | REQ-0652 | `tests/it/semantic.rs::semantic_gate_checks_created_files_and_restores_membership` |
//! | Runs at the same time answer as each does alone. | concurrency or cancellation | REQ-0666 | `tests/it/limits.rs::concurrent_runs_answer_as_they_do_alone` |
//! | Transaction calls are refused in read-only mode and the edit union retains verification and overlap checks. | an error path that no source file can reach | REQ-6221 | `tests/it/edits.rs::transaction_calls_require_an_explicit_staging_mode` |
//! | Reads after staging and `tx.check` see staged edits, creates, renames, and deletes without mutating the base snapshot. | incremental recomputation | REQ-0668 | `tests/it/edits.rs::reads_after_staging_see_staged_edits_creates_renames_and_deletes` |
//! | Transform `ctx.edits` loops keep base-snapshot coordinates in staging modes and refuse post-staging handles. | a pure data structure or algorithm | REQ-6221 | `tests/it/edits.rs::ctx_edits_loop_keeps_snapshot_coordinates_in_staging_modes` |
//! | Stale declaration and location handles captured before `tx` staging fail cleanly instead of reading shifted offsets. | an error path that no source file can reach | REQ-0668 | `tests/it/edits.rs::stale_declaration_and_location_handles_fail_after_tx_staging` |
//! | Handles captured after `tx` staging become stale after later `ctx.edits` staging. | an error path that no source file can reach | REQ-0668 | `tests/it/edits.rs::handles_read_after_tx_staging_go_stale_after_ctx_edits` |
//! | Mixed `tx` and `ctx.edits` staging invalidates the cached staged snapshot. | incremental recomputation | REQ-0668 | `tests/it/edits.rs::mixed_tx_and_ctx_edits_invalidates_staged_cache` |
//! | `tx.rename_file` validates bare filenames relative to the workspace in mapped and unmapped sessions. | an error path that no source file can reach | REQ-6221 | `tests/it/edits.rs::tx_rename_file_validates_bare_filename_through_transaction_path` |
//! | Repeated staging and reading charges each re-snapshot to the tick budget and stops cleanly. | an error path that no source file can reach | REQ-0784 | `tests/it/limits.rs::staging_and_reading_in_a_loop_stops_at_the_tick_budget` |
//! | A runaway loop in a script declaring `ARGS` reports the configured tick limit. | an error path that no source file can reach | REQ-0784 | `tests/it/limits.rs::runaway_loop_with_inline_args_reports_configured_tick_limit` |
//! | Shared DAG values and large lists report their exact rendered character size without exponential expansion. | an error path that no source file can reach | REQ-0785 | `tests/it/limits.rs::dag_rendering_is_capped_before_exponential_expansion` |
//! | Shared large scalar strings are scanned once while reporting their exact rendered size. | an error path that no source file can reach | REQ-0785 | `tests/crates/vlie-script-tests/tests/it/ext_contracts/render_measure.rs::shared_string_payload_is_scanned_once_with_exact_size` |
//! | Multi-view rename previews group and deduplicate edits per physical file. | a pure data structure or algorithm | REQ-0782 | `tests/it/edits.rs::multi_view_rename_preview_deduplicates_edits_per_physical_file` |
//! | Cancellation during staged snapshot construction returns `ScriptError::Cancelled` cleanly. | concurrency or cancellation | REQ-0788 | `tests/it/limits.rs::cancellation_during_staged_snapshot_returns_clean_error` |
//! | The semantic gate delta counts fixed errors and renders introduced errors without mutating the workspace. | incremental recomputation | REQ-6221 | `tests/it/semantic.rs::semantic_gate_delta_counts_fixed_and_renders_introduced` |
//! | The semantic gate rejects created files that escape the workspace root through a symlink. | an error path that no source file can reach | REQ-0652 | `tests/it/semantic.rs::semantic_gate_rejects_created_file_escaping_root_through_symlink` |
//! | CRLF line endings survive edits, imports, and formatting without trailing indent spaces on blank lines. | a pure data structure or algorithm | REQ-0642 | `tests/it/edits.rs::crlf_line_endings_survive_edits_imports_and_formatting` |
//! | `api` handles nested unions, case-insensitive aliases, plain structs, and whole-word offline detection. | a pure data structure or algorithm | REQ-6231 | `tests/it/api.rs::api_handles_nested_unions_case_insensitive_aliases_and_whole_word_offline_check` |
//! | Top-level `main` follows source order and UTF-16 or character positions refuse past-EOL and non-string paths. | a pure data structure or algorithm | REQ-0781 | `tests/it/answers.rs::top_level_main_respects_source_order_and_positions_reject_past_eol` |

pub mod api;
pub mod arguments;
pub mod declaration;
mod diagnostic;
pub mod edits;
mod error;
pub mod file;
mod json;
mod key;
mod limits;
mod paged;
mod place;
pub mod rank;
pub mod render;
pub mod run;
mod script;
pub mod skills;
mod snapshot;
mod syntax;
mod top_level;
mod watch;
pub mod workspace;

pub use api::{reference, resource_text};
pub use arguments::Arguments;
pub use edits::SemanticGate;
pub use error::ScriptError;
pub use limits::{Limits, MAX_RESULT_CHARS};
pub use script::{
    Attached, DiagnosticsDelta, Invocation, RunOutput, RunResult, Script, TransactionReport, run,
    run_passes, run_without_workspace, try_run,
};
pub use snapshot::{
    Analysis, CodeActionMode, OverlayDiagnostics, OverlayError, PackagedScriptInfo, PackagedScripts,
    Snapshot, StagedChange, StagedSnapshot, StagedTurns, TransactionHostError, packaged_scripts,
};
pub use watch::cancellable;
