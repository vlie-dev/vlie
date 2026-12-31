// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Vlie's Language Server Protocol 3.18 server (SPC-0260).
//!
//! Requests pass eight middleware layers before the router, in this order:
//! tracing, lifecycle, the client-process monitor, partial results,
//! catch-unwind, concurrency, Salsa cancellation, and priority. Tracing,
//! the client-process monitor, and catch-unwind come from `async-lsp`;
//! lifecycle, partial results, concurrency, cancellation, priority, and
//! the typed router are Vlie's own.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every advertised initialization option is consumed by the initialization handler. | configuration, project-model or command-line parsing | REQ-3681 | `server::tests::initialization_options_match_the_handler` |
//! | A failed index cannot admit a finite command at full semantic availability. | an error path that no source file can reach | REQ-0722 | `session::tests::failed_index_refuses_commands_even_at_full_semantic` |
//! | Daemon commits serialize without admitting a cancelled caller. | concurrency or cancellation | REQ-6221 | `session::actor::tests::commit_admission_serializes_and_honors_cancellation` |
//! | A closed workspace writer answers an editor request with an explicit error. | an error path that no source file can reach | — | `session::actor::tests::a_closed_writer_answers_the_request_with_an_error` |
//! | A saved editor buffer cannot obscure another divergent buffer. | incremental recomputation | REQ-0767 | `session::tests::a_saved_buffer_does_not_hide_another_editors_unsaved_text` |
//! | Disk command turns restore unsaved editor inputs even on failure. | concurrency or cancellation | REQ-0767 | `session::tests::disk_turn_restores_unsaved_inputs_after_failure` |
//! | Canonical paths share a usage collection permit. | concurrency or cancellation | REQ-0773 | `usages::tests::collectors_share_a_permit_for_canonical_workspace_roots` |
//! | A second process waits for a held workspace collection permit. | concurrency or cancellation | REQ-0773 | `usages::tests::collectors_wait_for_the_same_workspace_across_processes` |
//! | Interactive requests answer while shared background permits are occupied by snapshot and disk jobs. | concurrency or cancellation | REQ-1300 | `priority::tests::interactive_requests_answer_while_jobs_and_a_disk_job_run` |
//! | A late daemon-table notice cannot replace a newer observation. | a pure data structure or algorithm | REQ-3316 | `formatting::tests::daemon_notice_registry_rejects_late_observations` |
//! | A descriptorless platform fault is announced once until it clears. | a pure data structure or algorithm | REQ-7514 | `delivery::configuration::tests::missing_platform_notice_is_delivered_once_until_the_fault_clears` |
//! | A slow parse in warm-up or declaration hashing stays capped on a subsequent pull. | incremental recomputation | REQ-8742 | `delivery::tests::pull_after_slow_warm_keeps_syntax_cap` |
//! | A shutdown flush waits for pending membership discovery before taking its snapshot. | concurrency or cancellation | REQ-9895 | `executor::reruns::tests::a_shutdown_flush_waits_for_membership_discovery` |
//! | Storage replacement ends an in-run snapshot sequence and permits fresh work. | concurrency or cancellation | REQ-9897 | `executor::resuming::tests::a_storage_rebuild_refuses_in_run_reads_but_allows_fresh_work` |
//! | A diagnostic batch interrupted across an idle rebuild prepares a fresh plan. | concurrency or cancellation | REQ-9897 | `delivery::batch::tests::a_batch_cancelled_before_an_idle_rebuild_prepares_a_new_plan` |
//! | Idle reclamation leaves the shutdown flush alone. | concurrency or cancellation | REQ-9897 | `idle::tests::an_idle_tick_leaves_the_shutdown_flush_alone` |
//! | Saved declaration comparisons resolve unsaved views in the current storage. | incremental recomputation | REQ-9909 | `usages::write_back::tests::unsaved_declarations_resolve_the_view_in_the_current_storage` |
//! | Workspace extension inputs follow grants and revocations during a session. | configuration, project-model or command-line parsing | REQ-0792 | `watch::tests::changing_user_trust_reloads_extensions_in_place` |
//! | The trust monitor resumes after a scan leaves the installed database. | concurrency or cancellation | REQ-0792 | `watch::tests::trust_monitor_resumes_when_indexing_leaves_the_previous_database` |
//! | A client registers watchers again only for places they do not cover yet. | incremental recomputation | REQ-9950 | `watch::registration::tests::watch_coverage_is_replaced_only_for_new_places` |
//! | A command shares an editor's folder when the user's trust list decides for both. | configuration, project-model or command-line parsing | REQ-6222 | `session::tests::a_command_shares_a_folder_the_users_list_decides` |
//! | Superseded client watch acknowledgments keep native coverage until the current revision is installed. | concurrency or cancellation | REQ-9862 | `watch::registration::tests::watch_coverage_superseded_acknowledgment_keeps_native` |
//! | Loss of watch events recovers external configuration, build freshness, and source membership. | concurrency or cancellation | REQ-8633 | `watch::tests::watch_coverage_overflow_rereads_external_configuration` |
//! | A connection reattaching to an orphaned workspace reestablishes coverage. | concurrency or cancellation | REQ-9862 | `server::membership::tests::watch_coverage_reattaches_orphaned_workspace` |
//! | Partial push diagnostic reports carry the marker on their items. | an error path that no source file can reach | REQ-1228 | `delivery::push::tests::partial_diagnostic_delivery_marks_published_items` |
//! | Partial pull reports differ from complete reports even when their findings agree. | an error path that no source file can reach | REQ-1228 | `delivery::pull::tests::partial_diagnostic_delivery_marks_each_item_and_changes_result_identity` |
//! | Precomputed reports respect the severity floor. | configuration, project-model or command-line parsing | REQ-3200 | `diagnostics::tests::precomputed_findings_respect_the_configured_severity_floor` |
//! | A partial view marks the combined file report. | an error path that no source file can reach | REQ-1228 | `diagnostics::tests::one_partial_view_marks_the_entire_file_report` |
//! | The one edit a notification's changes reduce to gives the text they give one by one. | a pure data structure or algorithm | REQ-8019 | `document::tests::a_batch_of_changes_reduces_to_one_edit` |
//! | That edit runs from the first changed byte to the last. | a pure data structure or algorithm | REQ-8019 | `document::tests::the_coalesced_edit_spans_only_changed_bytes` |
//! | An unchanged or empty change batch writes no input. | incremental recomputation | REQ-8796 | `document::tests::an_unchanged_or_empty_batch_writes_nothing` |
//! | A single-character ranged `didChange` updates the token cache without re-lexing the whole file, while a whole-document change falls back to a full lex. | incremental recomputation | REQ-6215 | `document::tests::did_change_single_character_edit_lexes_only_affected_range_and_matches_fresh` |
//! | A client without a declaration-related refresh avoids declaration hashing during keystrokes. | incremental recomputation | REQ-9883 | `document::tests::keystroke_without_refresh_support_skips_declaration_hash` |
//! | Every fold follows ten ranged edits in a large open document. | incremental recomputation | REQ-9883, REQ-8802 | `document::tests::large_document_keystrokes_preserve_folds` |
//! | Body keystrokes followed by `textDocument/foldingRange` stay incremental and skip allocator purges. | incremental recomputation | REQ-9883 | `document::tests::keystroke_syntax_answer_does_not_purge_or_reparse_whole_file` |
//! | Periodic 64-edit sweeps defer writer and worker allocator purges to the next idle tick without purging any edit. | incremental recomputation | REQ-4014 | `idle::tests::periodic_edit_sweep_purges_writer_and_workers_on_sixty_fourth_edit` |
//! | A 30-second quiet sweep with an open document purges writer and worker allocator heaps. | incremental recomputation | REQ-4014 | `idle::tests::quiet_open_document_sweep_purges_writer_and_workers` |
//! | Refresh capabilities determine which clients track declaration hashes. | configuration, project-model or command-line parsing | REQ-9927 | `refresh::tests::declaration_tracking_follows_refresh_capabilities` |
//! | A refresh-capable client's edit waits for the collection window to compare declaration hashes. | incremental recomputation | REQ-9883, REQ-9927 | `refresh::tests::declaration_refresh_checks_wait_for_the_window` |
//! | Saving and closing an edited declaration before its refresh window ends preserves the dependent refresh. | incremental recomputation | REQ-9927 | `refresh::tests::closing_a_saved_declaration_preserves_its_refresh` |
//! | Warm completion recovers its cursor without lexing unrelated method bodies. | incremental recomputation | REQ-1345 | `tests/it/invalidation.rs::warm_completion_does_not_relex_the_whole_document` |
//! | Earlier body edits preserve later HIR, sites, inference, and hints while shifting diagnostics and navigation positions. | incremental recomputation | REQ-1158 | `tests/it/invalidation.rs::trivia_only_body_edits_leave_declaration_readers_memoized` |
//! | Shifted Java and Kotlin bodies retain their cyclic and completing inference memos. | incremental recomputation | REQ-1158 | `tests/it/invalidation.rs::shifted_cyclic_and_completing_inference_stays_memoized` |
//! | The end of a session cancels the queries it left running. | concurrency or cancellation | REQ-9959 | `server::tests::the_end_of_a_session_cancels_its_queries` |
//! | An event reaches only the session whose thread raised it. | concurrency or cancellation | REQ-9956 | `logging::tests::an_event_reaches_only_the_session_of_its_thread` |
//! | A warning of an analysis worker reaches the session its pool works for. | concurrency or cancellation | REQ-9956 | `logging::tests::a_warning_of_an_analysis_worker_is_its_sessions` |
//! | A failed client delivery uses the selected stderr log format. | an error path that no source file can reach | REQ-8877 | `logging::tests::failed_client_deliveries_use_json_stderr` |
//! | An incomplete report prevents import removal on offer and resolve. | an error path that no source file can reach | REQ-9931 | `actions::tests::partial_reports_refuse_import_removal_at_offer_and_resolve` |
//! | Cancelled and failed scans preserve workspace folder configuration order. | configuration, project-model or command-line parsing | REQ-9944 | `server::tests::an_interrupted_first_scan_preserves_workspace_config_order` |
//! | A symlinked workspace reads configuration from its client path. | configuration, project-model or command-line parsing | REQ-9950 | `workspace::tests::a_symlinked_workspace_uses_the_clients_config_ancestors` |
//! | A config event updates only folders whose nearest configuration changes. | configuration, project-model or command-line parsing | REQ-9950 | `workspace::tests::only_folders_reached_by_a_changed_config_are_updated` |
//! | Parameter-only live reload updates rule parameters in place without invalidating unrelated checks. | incremental recomputation | REQ-9950 | `server::project_config::tests::parameter_only_live_reload_updates_in_place_without_invalidating_unrelated_checks` |
//! | A warm document check emits no memoized analysis query spans. | incremental recomputation | REQ-8875 | `tests/it/invalidation.rs::a_warm_document_check_does_not_execute_memoized_analysis_stages` |
//! | Logging preserves the incremental recomputation of Java and Kotlin requests. | incremental recomputation | REQ-8875 | `tests/it/invalidation.rs::an_edit_recomputes_nothing_for_another_document` |
//! | `UriMapper` maps database logical paths and absent create targets under the deepest client workspace root. | a pure data structure or algorithm | REQ-9862 | `server::tests::uri_mapper_maps_database_logical_paths_under_client_roots` |
//! | Diagnostic `relatedInformation` locations map through the connection's `UriMapper`. | a pure data structure or algorithm | REQ-9862 | `diagnostics::tests::related_information_maps_locations_through_uri_mapper` |
//! | Package resolution canonicalizes both candidate source roots and target paths to pick the deepest root. | a pure data structure or algorithm | REQ-9867 | `workspace::file_ops::tests::a_new_file_starts_with_its_package_and_class` |
//! | Non-increasing document versions preserve the accepted text and revision. | incremental recomputation | REQ-8798 | `document::tests::stale_document_changes_do_not_replace_newer_text` |
//! | Creation guards retain pending paths and release only the matching generation. | a pure data structure or algorithm | REQ-9867 | `workspace::file_ops::tests::creation_guard_preserves_pending_paths_and_generations` |
//! | A compilation view's edit carries the physical document's version and encoded ranges. | a pure data structure or algorithm | REQ-8761 | `edits::tests::edit_context_versions_every_compilation_view` |
//! | Byte positions inside characters and CRLF map to valid protocol coordinates. | a pure data structure or algorithm | REQ-9815 | `position::tests::byte_positions_inside_characters_and_crlf_clamp` |
//! | Unread disk events are retained for discovery. | an error path that no source file can reach | REQ-9868 | `disk_sync::tests::unread_disk_events_are_retained_for_discovery` |
//! | File-operation notifications obey the same validated disk rules as watcher events. | incremental recomputation | REQ-9868 | `workspace::protocol::tests::file_operations_share_disk_validation` |
//! | Post-index disk rereads keep another connection's overlay authoritative. | concurrency or cancellation | REQ-1085 | `workspace::replay::tests::resync_after_indexing_preserves_another_connections_overlay` |
//! | Build-change prompts distinguish raw content, deletion, unreadability and recreation. | a pure data structure or algorithm | REQ-9824 | `window::build_sync::tracking::tests::build_prompt_distinguishes_create_edit_delete_unreadable_and_recreate` |
//! | Repeated build-input churn releases prompt observations and invalidates delayed checks. | concurrency or cancellation | REQ-9824 | `window::build_sync::tracking::tests::build_prompt_churn_retires_membership_and_rejects_late_checks` |
//! | Duplicate or out-of-order build observations produce one prompt, including deletion after retirement. | concurrency or cancellation | REQ-9824 | `window::build_sync::tracking::tests::build_prompt_duplicate_and_retired_deletion_results_are_ordered` |
//! | An untrusted connection's duplicate does not suppress a trusted connection's build-change prompt. | concurrency or cancellation | REQ-9824 | `window::build_sync::tracking::tests::build_prompt_untrusted_duplicate_does_not_supersede_trusted_check` |
//! | Nested VCS repositories cannot prompt by conventional names, but an explicitly opened nested workspace can. | configuration, project-model or command-line parsing | REQ-9824 | `window::build_sync::tests::build_prompt_nested_repositories_are_never_admitted_by_name` |
//! | Ordinary plugin directories stay silent while unreadable and non-regular files log warnings. | an error path that no source file can reach | REQ-9824 | `window::build_sync::tests::build_prompt_directory_and_failed_read_logging` |
//! | Shared workspace retirement preserves a surviving connection's report and re-admits it across indexing. | concurrency or cancellation | REQ-9824 | `window::build_sync::tests::build_prompt_disconnect_preserves_surviving_connection_checks` |
//! | User configuration edits reload configuration in both sync modes. | configuration, project-model or command-line parsing | REQ-9824 | `window::build_sync::tests::build_prompt_user_configuration_uses_config_dispatch` |
//! | A watched build input queues behind disk admission without holding a snapshot, and folder removal releases its observation. | concurrency or cancellation | REQ-1300, REQ-1305, REQ-9824 | `window::build_sync::tests::build_prompt_watcher_uses_disk_admission_without_a_snapshot` |
//! | Declared external inputs use their owning build for prompts. | configuration, project-model or command-line parsing | REQ-9824 | `window::build_sync::tests::build_prompt_uses_discovery_for_external_named_inputs` |
//! | Physical aliases share one build-change observation. | a pure data structure or algorithm | REQ-9824 | `window::build_sync::tests::build_prompt_deduplicates_physical_aliases` |
//! | A delayed sync acceptance after folder removal starts no build. | concurrency or cancellation | REQ-9824 | `sync::tests::a_delayed_sync_acceptance_cannot_start_after_folder_removal` |
//! | A pending file operation defers the whole request handler and releases it on settlement. | concurrency or cancellation | REQ-9868 | `session::actor::tests::a_file_operation_barrier_defers_the_whole_handler` |
//! | A failed rescan releases waiting requests only for its generation. | an error path that no source file can reach | REQ-9868 | `disk_sync::rescan::tests::a_failed_rescan_releases_only_requests_of_its_generation` |
//! | A file-operation notification that unwinds releases its request barrier. | an error path that no source file can reach | REQ-9942 | `workspace::tests::file_operations_that_unwind_release_waiting_requests` |
//! | A directory move applies its deletions and arrivals together. | concurrency or cancellation | REQ-9868 | `disk_sync::rescan::tests::a_directory_file_operation_applies_both_halves_together` |
//! | Buffered watch reports coalesce across batches and reset on discard. | a pure data structure or algorithm | REQ-8633 | `watch::tests::buffered_changes_coalesce_across_reports_and_reset_on_discard` |
//! | A full watch buffer becomes a rescan of the workspace roots. | a pure data structure or algorithm | REQ-8633 | `watch::tests::watch_coverage_overflow_rereads_external_configuration` |
//! | A rejected watcher removal leaves the acknowledged registration and native fallback active. | concurrency or cancellation | REQ-8633 | `tests/it/lifecycle.rs::refused_watcher_unregistration_keeps_native_coverage` |
//! | A removed folder cannot start a sync on a delayed progress reply. | concurrency or cancellation | REQ-9824 | `tests/it/window.rs::a_sync_finishing_after_folder_removal_ends_progress_without_a_notice` |
//! | A superseded sync cannot start a build on a delayed progress reply. | concurrency or cancellation | REQ-9824 | `tests/it/window.rs::a_superseded_sync_ends_progress_without_starting_its_build` |
//! | A refused watcher registration is reported to the editor. | an error path that no source file can reach | REQ-9822 | `tests/it/session.rs::watch_coverage_failed_registration_is_reported` |
//! | A client that does not read stops the session at its limits, and gets every answer once it reads. | concurrency or cancellation | REQ-9812 | `transport::tests::a_client_that_does_not_read_stops_the_session` |
//! | A lifecycle request is dispatched as a request and cannot be cancelled. | concurrency or cancellation | REQ-1299 | `concurrency::tests::a_lifecycle_request_is_dispatched_as_one_and_not_cancelled` |
//! | A cancellation reaches a request that waits behind others. | concurrency or cancellation | REQ-1299 | `transport::tests::cancellation_passes_the_requests_that_wait` |
//! | A cancellation reaches a request behind output the client does not read. | concurrency or cancellation | REQ-1299 | `transport::tests::cancellation_reaches_a_request_behind_blocked_output` |
//! | An answer of the client is reached past the limit of requests in flight. | concurrency or cancellation | REQ-9812 | `transport::tests::a_client_answer_is_reached_past_the_limit_and_in_order` |
//! | An invalid answer ends the server's request it names. | an error path that no source file can reach | REQ-9810 | `transport::tests::an_invalid_answer_ends_the_request_of_the_server` |
//! | A report that a message could not be read gets no answer. | an error path that no source file can reach | REQ-9810 | `transport::tests::a_report_of_the_client_is_not_answered` |
//! | A flood of messages that take no room leaves the handlers and the writer their turn. | concurrency or cancellation | REQ-9812 | `transport::tests::an_answer_leaves_during_a_flood_of_cancellations` |
//! | A server request whose caller stopped waiting is forgotten. | concurrency or cancellation | REQ-9812 | `transport::link::tests::abandoned_requests_are_forgotten` |
//! | A session ends in bounded time although its client does not read. | concurrency or cancellation | REQ-9959 | `transport::tests::a_session_ends_although_its_client_does_not_read` |
//! | Reports and logs give way at the output limit, and responses do not. | concurrency or cancellation | REQ-9812 | `transport::tests::reports_and_logs_give_way_at_the_limit` |
//! | Only the fields LSP types as `uinteger` have its range. | an error path that no source file can reach | REQ-9810 | `router::uinteger::tests::only_a_uinteger_field_has_the_range_of_one` |
//! | An edit initializing an open source carries its version. | concurrency or cancellation | REQ-9867 | `tests/it/session.rs::did_create_files_versions_open_empty_buffers` |
//! | An accepted build change checks trust again when the prompt is answered. | concurrency or cancellation | REQ-9824 | `tests/it/window.rs::an_accepted_build_change_does_not_sync_after_trust_revocation` |
//! | Directory file operations settle before later editor requests compute results. | concurrency or cancellation | REQ-9868 | `tests/it/session.rs::directory_file_operations_settle_before_the_next_request` |
//! | Malformed lifecycle requests do not advance the session phase. | an error path that no source file can reach | REQ-1296 | `lifecycle::tests::malformed_lifecycle_requests_leave_the_phase_unchanged` |
//! | A client can repeat an `initialize` request that was refused for the range of an integer. | an error path that no source file can reach | REQ-1296 | `lifecycle::tests::an_initialize_request_past_the_range_of_a_uinteger_can_be_repeated` |
//! | Flat document symbols use the document capability. | configuration, project-model or command-line parsing | REQ-9819 | `capabilities::tests::flat_document_symbols_use_the_document_symbol_capability` |
//! | Code action resolve uses the offer filter. | configuration, project-model or command-line parsing | REQ-9819 | `capabilities::tests::resolved_actions_filter_diagnostics_and_preference_like_offered_actions` |
//! | Dynamic registration uses exact feature capability paths. | configuration, project-model or command-line parsing | REQ-8807 | `capabilities::tests::dynamic_registration_is_scoped_to_the_actual_feature_path` |
//! | Explicit workspace folders override legacy roots. | configuration, project-model or command-line parsing | REQ-9813 | `server::tests::explicit_workspace_folder_selection_takes_precedence_over_legacy_roots` |
//! | Long UTF-8 lines clamp at byte and character boundaries. | a pure data structure or algorithm | REQ-9815 | `position::tests::utf8_offsets_clamp_on_long_lines` |
//! | URI queries, fragments and NUL bytes cannot name documents. | an error path that no source file can reach | REQ-9810 | `uri::review_tests::uri_paths_do_not_consume_queries_or_fragments` |
//! | Progress completion and abandonment release cancellation flags. | a pure data structure or algorithm | REQ-9826 | `window::tests::completed_and_abandoned_progress_release_their_flags` |
//! | Fallback logging releases the shared session registry before I/O. | concurrency or cancellation | REQ-9956 | `logging::tests::fallback_stderr_does_not_hold_the_session_registry` |
//! | Indexing progress percentages clamp even for large counts. | a pure data structure or algorithm | REQ-8808 | `server::indexing::tests::indexing_percentage_handles_large_counts_and_clamps` |
//! | Reloading baseline files in one directory marks one database change. | incremental recomputation | REQ-1269 | `server::project_config::tests::reloading_directory_baselines_batches_the_database_change` |

#[cfg(test)]
use vlie_test_support as _;

pub mod actions;
pub mod assist;
pub mod bridge;
pub mod cancellation;
pub mod capabilities;
pub mod colors;
pub mod commands;
pub mod completion;
pub mod concurrency;
pub mod convert;
pub mod debug;
pub mod delivery;
pub mod diagnostics;
mod disk_sync;
pub mod document;
pub mod edits;
pub mod executor;
pub mod formatting;
mod guard;
pub mod hierarchy;
mod host_link;
pub mod idle;
pub mod inlay;
pub mod inline_values;
pub mod lenses;
pub mod library;
pub mod lifecycle;
pub mod logging;
pub mod navigation;
pub mod notebooks;
pub mod partial;
mod poison;
pub mod position;
pub mod priority;
pub mod protocol;
pub mod recency;
pub mod refactor_options;
pub mod refresh;
pub mod registration;
pub mod rename;
pub mod resolve;
pub mod router;
pub mod semantic;
pub mod server;
pub mod session;
mod staleness;
pub mod structure;
mod sync;
pub mod text_search;
pub mod transport;
pub mod uri;
pub mod usages;
mod watch;
pub mod window;
pub mod workspace;

pub use host_link::HostLink;
use std::sync::Arc;

use async_lsp::client_monitor::ClientProcessMonitorLayer;
use async_lsp::panic::CatchUnwindLayer;
use async_lsp::tracing::TracingLayer;
use futures::{AsyncBufRead, AsyncWrite};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use tower::ServiceBuilder;

use crate::bridge::Client;
use crate::cancellation::SalsaCancellationLayer;
use crate::concurrency::ConcurrencyLayer;
use crate::lifecycle::{ExitStatus, LifecycleLayer};
use crate::partial::PartialResultsLayer;
use crate::priority::PriorityLayer;
use crate::router::Router;
use crate::server::ServerState;
use crate::transport::Session;

/// The text a panic carried, for a log line or an error message.
pub(crate) fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .or_else(|| {
            payload
                .downcast_ref::<salsa::Cancelled>()
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Why the server stopped other than by `exit`.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// The transport failed or the client left without `exit`.
    #[error("language server transport: {0}")]
    Transport(#[from] async_lsp::Error),
    /// The client's messages can't be told apart any further.
    #[error("language server transport: {0}")]
    Framing(#[from] transport::FrameError),
    /// The runtime couldn't start, or stdio couldn't be taken.
    #[error("language server runtime: {0}")]
    Io(#[from] std::io::Error),
}

/// The router with every handler registered, over a fresh server state that
/// talks to the client through `client`.
pub fn router(client: Client) -> Router<ServerState> {
    let filter = client.filter().clone();
    let mut router = Router::new(ServerState::new(client), filter);
    server::register(&mut router);
    router
}

/// Configure the newly created server state before it handles messages.
///
/// The main loop parses each edit as it arrives, so the caller runs this on
/// a thread with [`vlie_common::depth::stack_size`]'s stack, as
/// [`serve_stdio`] does; requests and jobs run on the server's own analysis
/// threads.
///
/// # Errors
/// Returns an error when the transport fails.
pub async fn serve_with(
    input: impl AsyncBufRead + Unpin,
    output: impl AsyncWrite + Unpin,
    configure: impl FnOnce(&mut ServerState),
) -> Result<i32, ServerError> {
    let (jobs, _) = vlie_analysis::resolve_jobs(None, None);
    let scheduler = priority::scheduler(vlie_analysis::Jobs::pool(
        jobs.threads().min(vlie_analysis::Jobs::auto().threads()),
    ))?;
    serve_scheduled(input, output, &scheduler, |state, _| configure(state)).await
}

/// [`serve_with`], with `priority` configuring the background request pool and
/// `extend` registering more handlers on the router.
async fn serve_with_priority(
    input: impl AsyncBufRead + Unpin,
    output: impl AsyncWrite + Unpin,
    priority: PriorityLayer,
    extend: impl FnOnce(&mut Router<ServerState>, &Arc<session::WorkspaceActor>),
) -> Result<i32, ServerError> {
    logging::log_panics();
    let exit = ExitStatus::default();
    let lifecycle = LifecycleLayer::new(exit.clone());
    let private = session::WorkspaceActor::new()?;
    let (session, _) = Session::new(|client| {
        ServiceBuilder::new()
            .layer(TracingLayer::default())
            .layer(lifecycle)
            .layer(ClientProcessMonitorLayer::new(client.socket().clone()))
            .layer(PartialResultsLayer::new(client.clone()))
            .layer(CatchUnwindLayer::default())
            .layer(ConcurrencyLayer::new(&client))
            .layer(SalsaCancellationLayer::new(client.clone()))
            .layer(priority.clone())
            .service({
                let mut router = router(client);
                router.state_mut().background = Some(priority.budget());
                extend(&mut router, &private);
                session::SessionRouter::new(router, private)
            })
    });
    session.run(input, output).await?;
    Ok(exit.code())
}

async fn serve_scheduled(
    input: impl AsyncBufRead + Unpin,
    output: impl AsyncWrite + Unpin,
    scheduler: &vlie_common::scheduler::Scheduler,
    configure: impl FnOnce(&mut ServerState, &Arc<session::WorkspaceActor>),
) -> Result<i32, ServerError> {
    scheduler
        .scope(
            vlie_common::scheduler::Lane::Interactive,
            vlie_common::context::scope_tasks(serve_with_priority(
                input,
                output,
                PriorityLayer::shared(scheduler),
                |router, writer| configure(router.state_mut(), writer),
            )),
        )
        .await
}

/// Serve one session over this process's stdin and stdout.
///
/// # Errors
///
/// Returns `Err` when the runtime can't start or the transport fails.
pub fn serve_stdio() -> Result<i32, ServerError> {
    serve_stdio_observed(|_| {})
}

/// [`serve_stdio`] for a process that answers for the session's buffers:
/// `on_writer` receives the session's workspace writer before the first
/// message is read.
///
/// # Errors
///
/// Returns `Err` when the runtime can't start or the transport fails.
pub fn serve_stdio_observed(
    on_writer: impl FnOnce(&std::sync::Arc<session::WorkspaceActor>),
) -> Result<i32, ServerError> {
    run_session(session_runtime().build()?, async {
        #[cfg(unix)]
        let (input, output) = (
            async_lsp::stdio::PipeStdin::lock_tokio()?,
            async_lsp::stdio::PipeStdout::lock_tokio()?,
        );
        #[cfg(not(unix))]
        let (input, output) = (
            tokio::io::stdin().compat(),
            tokio::io::stdout().compat_write(),
        );
        let (jobs, _) = vlie_analysis::resolve_jobs(None, None);
        let scheduler = priority::scheduler(vlie_analysis::Jobs::pool(
            jobs.threads().min(vlie_analysis::Jobs::auto().threads()),
        ))?;
        serve_scheduled(
            futures::io::BufReader::new(input),
            output,
            &scheduler,
            |state, writer| {
                state.enable_release_notices();
                on_writer(writer);
            },
        )
        .await
    })
}

/// Serve one of a process's sessions over `input` and `output` on the calling
/// thread, with the daemon's shared runtime and scheduler.
///
/// Returns `None` when `stopped` completes first, which drops the session
/// where it stands, as an interrupt ends a server that owns its process. The
/// calling thread needs [`vlie_common::depth::stack_size`]'s stack, as for
/// [`serve_with`].
///
/// # Errors
///
/// Returns `Err` when the runtime can't start or the transport fails.
pub fn serve_scoped(
    input: impl tokio::io::AsyncRead + Unpin,
    output: impl tokio::io::AsyncWrite + Unpin,
    scope: &logging::Scope,
    scheduler: &vlie_common::scheduler::Scheduler,
    runtime: &tokio::runtime::Handle,
    stopped: impl Future<Output = ()>,
    configure: impl FnOnce(&mut ServerState),
) -> Result<Option<i32>, ServerError> {
    let _entered = scope.context().enter();
    let served = runtime.block_on(async {
        let input = futures::io::BufReader::new(input.compat());
        tokio::select! {
            served = serve_scheduled(
                input,
                output.compat_write(),
                scheduler,
                |state, _| configure(state),
            ) => served.map(Some),
            () = stopped => Ok(None),
        }
    });
    // Cache writes belong to the daemon after the session ends. Flush on
    // background admission without keeping the departing client's pipe open.
    let scheduler = scheduler.clone();
    runtime.spawn(async move {
        let (pool, _) = scheduler.background();
        if let Ok(permit) = pool.acquire_owned().await {
            drop(
                scheduler
                    .submit(vlie_common::scheduler::Lane::Background, move || {
                        let _permit = permit;
                        vlie_stubs::flush_stub_cache();
                    })
                    .await,
            );
        }
    });
    // The process goes on without the session's memory.
    vlie_common::memory::purge();
    served
}

/// A runtime for one session's transport, timers and requests to the client.
fn session_runtime() -> tokio::runtime::Builder {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    // Requests and jobs run analysis on these threads, so they get the
    // analysis stack the depth budget is sized against (REQ-9889), not
    // tokio's 2 MiB.
    runtime
        .enable_all()
        .thread_name("vlie-lsp")
        .thread_stack_size(vlie_common::depth::stack_size());
    runtime
}

/// Run `session` to its end on `runtime`.
fn run_session<T>(runtime: tokio::runtime::Runtime, session: impl Future<Output = T>) -> T {
    let served = runtime.block_on(session);
    // This runtime holds the transport, timers and requests to the client.
    // Analysis runs on the private scheduler. The session is over, so
    // whatever still waits here is
    // dropped at once rather than waited for (REQ-9959).
    runtime.shutdown_background();
    // The next session starts from the stubs this one parsed (REQ-3114).
    vlie_stubs::flush_stub_cache();
    served
}
