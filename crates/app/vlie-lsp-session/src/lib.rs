// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP session actor, workspace lifecycle, and orchestration of analysis, delivery, and
//! synchronization.
//!
//! Language server runtime: [`server::ServerState`], workspace session actor,
//! snapshot executor, diagnostics push delivery, file watching, and workspace
//! synchronization.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every advertised initialization option is consumed by the initialization handler. | configuration, project-model or command-line parsing | REQ-3681 | `tests/crates/vlie-lsp-session-tests/tests/it/server.rs::initialization_options_match_the_handler` |
//! | Explicit workspace folders override legacy roots. | configuration, project-model or command-line parsing | REQ-9813 | `tests/crates/vlie-lsp-session-tests/tests/it/server.rs::explicit_workspace_folder_selection_takes_precedence_over_legacy_roots` |
//! | The end of a session cancels the queries it left running. | concurrency or cancellation | REQ-9959 | `tests/crates/vlie-lsp-session-tests/tests/it/server.rs::the_end_of_a_session_cancels_its_queries` |
//! | `UriMapper` maps database logical paths and absent create targets under the deepest client workspace root. | a pure data structure or algorithm | REQ-9862 | `tests/crates/vlie-lsp-session-tests/tests/it/server.rs::uri_mapper_maps_database_logical_paths_under_client_roots` |
//! | A failed index cannot admit a finite command at full semantic availability. | an error path that no source file can reach | REQ-0722 | `tests/crates/vlie-lsp-session-tests/tests/it/session.rs::failed_index_refuses_commands_even_at_full_semantic` |
//! | A saved editor buffer cannot obscure another divergent buffer. | incremental recomputation | REQ-0767 | `tests/crates/vlie-lsp-session-tests/tests/it/session.rs::a_saved_buffer_does_not_hide_another_editors_unsaved_text` |
//! | Disk command turns restore unsaved editor inputs even on failure. | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-lsp-session-tests/tests/it/session.rs::disk_turn_restores_unsaved_inputs_after_failure` |
//! | A command shares an editor's folder when the user's trust list decides for both. | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-lsp-session-tests/tests/it/session.rs::a_command_shares_a_folder_the_users_list_decides` |
//! | Daemon commits serialize without admitting a cancelled caller. | concurrency or cancellation | REQ-6221 | `tests/crates/vlie-lsp-session-tests/tests/it/session_actor.rs::commit_admission_serializes_and_honors_cancellation` |
//! | A closed workspace writer answers an editor request with an explicit error. | an error path that no source file can reach | — | `tests/crates/vlie-lsp-session-tests/tests/it/session_actor.rs::a_closed_writer_answers_the_request_with_an_error` |
//! | A pending file operation defers the whole request handler and releases it on settlement. | concurrency or cancellation | REQ-9868 | `tests/crates/vlie-lsp-session-tests/tests/it/session_actor.rs::a_file_operation_barrier_defers_the_whole_handler` |
//! | Buffer commits sort by owner and path and reject stale revisions. | concurrency or cancellation | REQ-0650 | `tests/crates/vlie-lsp-session-tests/tests/it/session_commit.rs::commit_buffers_sorts_by_owner_and_path_and_detects_revision_mismatch` |
//! | Gate turns leave the workspace at its current revision without cancelling requests. | concurrency or cancellation | REQ-9818 | `tests/crates/vlie-lsp-session-tests/tests/it/session_gate.rs::a_gate_turn_leaves_the_workspace_at_its_revision` |
//! | Shared multi-root indexing progress stays monotonic across connections. | concurrency or cancellation | REQ-8808 | `tests/crates/vlie-lsp-session-tests/tests/it/session_serve.rs::review_shared_multi_root_progress_is_monotone` |
//! | A slow parse in warm-up or declaration hashing stays capped on a subsequent pull. | incremental recomputation | REQ-8742 | `tests/crates/vlie-lsp-session-tests/tests/it/delivery.rs::pull_after_slow_warm_keeps_syntax_cap` |
//! | Platform configuration notices show once per fault until cleared. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-7514 | `tests/crates/vlie-lsp-session-tests/tests/it/delivery_configuration.rs::missing_platform_notice_is_delivered_once_until_the_fault_clears` |
//! | Opening, editing, saving, and closing documents coordinate push vs. pull delivery. | incremental recomputation | REQ-9858 | `tests/crates/vlie-lsp-session-tests/tests/it/delivery_documents.rs::document_opened_branches_on_mutation_and_delivery_mode` |
//! | Partial push diagnostics mark published items and preserve result identity rules. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-lsp-session-tests/tests/it/delivery_push.rs::partial_diagnostic_delivery_marks_published_items` |
//! | Unread disk events are retained for discovery. | an error path that no source file can reach | REQ-9868 | `tests/crates/vlie-lsp-session-tests/tests/it/disk_sync.rs::unread_disk_events_are_retained_for_discovery` |
//! | Command disk refreshes recover cleanly from unreadable sources across folders. | an error path that no source file can reach | REQ-0767 | `tests/crates/vlie-lsp-session-tests/tests/it/disk_sync_command.rs::command_refresh_recovers_from_unreadable_sources_in_all_folders` |
//! | A new file saved while open joins workspace membership on close. | incremental recomputation | REQ-8800 | `tests/crates/vlie-lsp-session-tests/tests/it/disk_sync_membership.rs::a_new_file_saved_while_open_joins_the_workspace_on_close` |
//! | A failed rescan releases waiting requests only for its generation. | an error path that no source file can reach | REQ-9868 | `tests/crates/vlie-lsp-session-tests/tests/it/disk_sync_rescan.rs::a_failed_rescan_releases_only_requests_of_its_generation` |
//! | A directory move applies its deletions and arrivals together. | concurrency or cancellation | REQ-9868 | `tests/crates/vlie-lsp-session-tests/tests/it/disk_sync_rescan.rs::a_directory_file_operation_applies_both_halves_together` |
//! | Document edits clear raced diagnostic cache entries before advancing generation. | concurrency or cancellation | REQ-1304 | `tests/crates/vlie-lsp-session-tests/tests/it/document.rs::empty_cache_edit_clears_report_raced_before_generation_bump` |
//! | A compilation view's edit carries the physical document's version and encoded ranges. | a pure data structure or algorithm | REQ-8761 | `tests/crates/vlie-lsp-session-tests/tests/it/edits.rs::edit_context_versions_every_compilation_view` |
//! | Storage replacement ends an in-run snapshot sequence and permits fresh work. | concurrency or cancellation | REQ-9897 | `tests/crates/vlie-lsp-session-tests/tests/it/executor.rs::a_storage_rebuild_refuses_in_run_reads_but_allows_fresh_work` |
//! | Disk-only requests do not hold a database snapshot or delay edits. | concurrency or cancellation | REQ-1300 | `tests/crates/vlie-lsp-session-tests/tests/it/executor_jobs.rs::delayed_disk_request_does_not_hold_a_snapshot_or_delay_an_edit` |
//! | Unavailable requests finish immediately without dispatching worker snapshots. | concurrency or cancellation | REQ-8807 | `tests/crates/vlie-lsp-session-tests/tests/it/executor_requests.rs::unavailable_requests_finish_without_dispatching_work` |
//! | Gate updates never cancel in-flight requests regardless of rerun policy. | concurrency or cancellation | REQ-9818 | `tests/crates/vlie-lsp-session-tests/tests/it/executor_reruns.rs::a_gate_does_not_cancel_requests_regardless_of_rerun_policy` |
//! | Snapshot guard permits sixteen concurrent snapshots without shedding. | concurrency or cancellation | REQ-8796 | `tests/crates/vlie-lsp-session-tests/tests/it/guard.rs::sixteen_snapshots_leave_the_guard_idle` |
//! | Host memory relief waits for background admission before flushing memos. | concurrency or cancellation | REQ-6222 | `tests/crates/vlie-lsp-session-tests/tests/it/host_link.rs::host_relief_waits_for_background_admission` |
//! | Idle reclamation leaves the shutdown flush alone. | concurrency or cancellation | REQ-9897 | `tests/crates/vlie-lsp-session-tests/tests/it/idle.rs::an_idle_tick_leaves_the_shutdown_flush_alone` |
//! | Periodic 64-edit sweeps defer writer and worker allocator purges to the next idle tick. | incremental recomputation | REQ-4014 | `tests/crates/vlie-lsp-session-tests/tests/it/idle.rs::periodic_edit_sweep_purges_writer_and_workers_on_sixty_fourth_edit` |
//! | A 30-second quiet sweep with an open document purges writer and worker allocator heaps. | incremental recomputation | REQ-4014 | `tests/crates/vlie-lsp-session-tests/tests/it/idle.rs::quiet_open_document_sweep_purges_writer_and_workers` |
//! | Clean documents and non-file URIs are never refused by document poison tracking. | an error path that no source file can reach | REQ-9942 | `tests/crates/vlie-lsp-session-tests/tests/it/poison.rs::refusal_returns_none_for_clean_documents_and_non_file_uris` |
//! | Reaching a new availability level stales semantic tokens and pulled diagnostics once. | incremental recomputation | REQ-9927 | `tests/crates/vlie-lsp-session-tests/tests/it/refresh.rs::a_reached_level_stales_tokens_and_pulled_diagnostics_once` |
//! | Static-only clients receive capabilities at `initialize` and zero dynamic registrations. | configuration, project-model or command-line parsing | REQ-8807 | `tests/crates/vlie-lsp-session-tests/tests/it/registration.rs::static_only_client_advertises_at_initialize_and_sends_zero_dynamic_registrations` |
//! | Cancelled and failed scans preserve workspace folder configuration order. | configuration, project-model or command-line parsing | REQ-9944 | `tests/crates/vlie-lsp-session-tests/tests/it/server_indexing.rs::an_interrupted_first_scan_preserves_workspace_config_order` |
//! | A connection reattaching to an orphaned workspace reestablishes coverage. | concurrency or cancellation | REQ-9862 | `tests/crates/vlie-lsp-session-tests/tests/it/server_membership.rs::watch_coverage_reattaches_orphaned_workspace` |
//! | An idle leader reloads when a departing non-leader takes away an exclusive workspace root. | concurrency or cancellation | REQ-9862 | `tests/crates/vlie-lsp-session-tests/tests/it/server_membership.rs::idle_leader_reloads_when_nonleader_with_exclusive_root_disconnects` |
//! | Parameter-only live reload updates rule parameters in place without invalidating unrelated checks. | incremental recomputation | REQ-9950 | `tests/crates/vlie-lsp-session-tests/tests/it/server_project_config.rs::parameter_only_live_reload_updates_in_place_without_invalidating_unrelated_checks` |
//! | Reloading baseline files in one directory marks one database change. | incremental recomputation | REQ-1269 | `tests/crates/vlie-lsp-session-tests/tests/it/server_project_config.rs::reloading_directory_baselines_batches_the_database_change` |
//! | Release notices stay disabled by default and respect offline workspace policy. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-lsp-session-tests/tests/it/server_release_notice.rs::release_notices_are_disabled_by_default_and_suppressed_by_offline_workspace` |
//! | Reload cancels active indexing, clears stale state, and advances generations. | concurrency or cancellation | REQ-9862 | `tests/crates/vlie-lsp-session-tests/tests/it/server_reload.rs::reload_cancels_active_indexing_clears_stale_state_and_advances_generations` |
//! | A shutdown flush waits for pending membership discovery before taking its snapshot. | concurrency or cancellation | REQ-9895 | `tests/crates/vlie-lsp-session-tests/tests/it/server_teardown.rs::a_shutdown_flush_waits_for_membership_discovery` |
//! | A freshness check started under an older origin is dropped once origin advances. | concurrency or cancellation | REQ-1132 | `tests/crates/vlie-lsp-session-tests/tests/it/staleness.rs::a_running_check_is_dropped_once_its_origin_changes` |
//! | A delayed sync acceptance after folder removal starts no build. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-session-tests/tests/it/sync.rs::a_delayed_sync_acceptance_cannot_start_after_folder_removal` |
//! | Overlapping stores retire closed sources and keep open ones across collections. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-lsp-session-tests/tests/it/usages.rs::review_usage_store_membership_tracks_and_retires` |
//! | Workspace extension inputs follow grants and revocations during a session. | configuration, project-model or command-line parsing | REQ-0792 | `tests/crates/vlie-lsp-session-tests/tests/it/watch.rs::changing_user_trust_reloads_extensions_in_place` |
//! | The trust monitor resumes after a scan leaves the installed database. | concurrency or cancellation | REQ-0792 | `tests/crates/vlie-lsp-session-tests/tests/it/watch.rs::trust_monitor_resumes_when_indexing_leaves_the_previous_database` |
//! | Loss of watch events recovers external configuration, build freshness, and source membership. | concurrency or cancellation | REQ-8633 | `tests/crates/vlie-lsp-session-tests/tests/it/watch.rs::watch_coverage_overflow_rereads_external_configuration` |
//! | Completed and abandoned progress tokens release their cancellation flags. | concurrency or cancellation | REQ-9826 | `tests/crates/vlie-lsp-session-tests/tests/it/window.rs::completed_and_abandoned_progress_release_their_flags` |
//! | Ordinary plugin directories stay silent while unreadable and non-regular files log warnings. | an error path that no source file can reach | REQ-9824 | `tests/crates/vlie-lsp-session-tests/tests/it/window_build_sync.rs::build_prompt_directory_and_failed_read_logging` |
//! | Shared workspace retirement preserves a surviving connection's report and re-admits it across indexing. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-session-tests/tests/it/window_build_sync.rs::build_prompt_disconnect_preserves_surviving_connection_checks` |
//! | User configuration edits reload configuration in both sync modes. | configuration, project-model or command-line parsing | REQ-9824 | `tests/crates/vlie-lsp-session-tests/tests/it/window_build_sync.rs::build_prompt_user_configuration_uses_config_dispatch` |
//! | A watched build input queues behind disk admission without holding a snapshot, and folder removal releases its observation. | concurrency or cancellation | REQ-1300, REQ-1305, REQ-9824 | `tests/crates/vlie-lsp-session-tests/tests/it/window_build_sync.rs::build_prompt_watcher_uses_disk_admission_without_a_snapshot` |
//! | A symlinked workspace reads configuration from its client path. | configuration, project-model or command-line parsing | REQ-9950 | `tests/crates/vlie-lsp-session-tests/tests/it/workspace.rs::a_symlinked_workspace_uses_the_clients_config_ancestors` |
//! | A config event updates only folders whose nearest configuration changes. | configuration, project-model or command-line parsing | REQ-9950 | `tests/crates/vlie-lsp-session-tests/tests/it/workspace.rs::only_folders_reached_by_a_changed_config_are_updated` |
//! | Reloading project configs reconciles shifted, removed, and same-index replaced roots. | configuration, project-model or command-line parsing | REQ-9950 | `tests/crates/vlie-lsp-session-tests/tests/it/workspace.rs::reload_project_configs_reconciles_middle_tail_and_same_index_root_changes` |
//! | A file-operation notification that unwinds releases its request barrier. | an error path that no source file can reach | REQ-9942 | `tests/crates/vlie-lsp-session-tests/tests/it/workspace.rs::file_operations_that_unwind_release_waiting_requests` |
//! | Workspace folder updates add, deduplicate, reload, and roll back refused roots. | configuration, project-model or command-line parsing | REQ-9862 | `tests/crates/vlie-lsp-session-tests/tests/it/workspace_protocol.rs::did_change_workspace_folders_adds_deduplicates_reloads_and_rolls_back_refused_roots` |
//! | Post-index disk rereads keep another connection's overlay authoritative. | concurrency or cancellation | REQ-1085 | `tests/crates/vlie-lsp-session-tests/tests/it/workspace_replay.rs::resync_after_indexing_preserves_another_connections_overlay` |
//! | Push configuration dynamically registers changes without delaying first-sync prompts. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9953 | `tests/crates/vlie-lsp-session-tests/tests/it/workspace_settings.rs::push_configuration_registers_changes_without_delaying_first_sync` |

pub mod delivery;
pub mod disk_sync;
pub mod document;
pub mod edits;
pub mod executor;
pub mod guard;
pub mod host_link;
pub mod idle;
pub mod poison;
pub mod refresh;
pub mod registration;
pub mod server;
pub mod session;
pub mod staleness;
pub mod sync;
pub mod usages;
pub mod watch;
pub mod window;
pub mod workspace;

pub(crate) use vlie_lsp_protocol::panic_message;
pub use vlie_lsp_protocol::{
    ServerError, bridge, cancellation, capabilities, concurrency, convert, diagnostics, lifecycle,
    logging, partial, position, protocol, recency, router, transport, uri,
};

use std::sync::Arc;

use async_lsp::client_monitor::ClientProcessMonitorLayer;
use async_lsp::panic::CatchUnwindLayer;
use async_lsp::tracing::TracingLayer;
use futures::{AsyncBufRead, AsyncWrite};
use tower::ServiceBuilder;

use crate::bridge::Client;
use crate::cancellation::SalsaCancellationLayer;
use crate::concurrency::ConcurrencyLayer;
use crate::lifecycle::{ExitStatus, LifecycleLayer};
use crate::partial::PartialResultsLayer;
use crate::router::Router;
use crate::server::ServerState;
use crate::transport::Session;
use vlie_lsp_scheduling::priority::PriorityLayer;

/// Builds a router with the core lifecycle and runtime handlers registered,
/// plus any extra feature handlers supplied by `register_extra`.
pub fn router_with(
    client: Client,
    register_extra: impl FnOnce(&mut Router<ServerState>),
) -> Router<ServerState> {
    let filter = client.filter().clone();
    let mut router = Router::new(ServerState::new(client), filter);
    server::register_core(&mut router);
    register_extra(&mut router);
    router
}

/// Serves one session with an explicit `priority` layer and `extend` hook.
///
/// # Errors
/// Returns an error when the transport or session runtime fails.
pub async fn serve_with_priority(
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
                let mut router = router_with(client, |_| {});
                router.state_mut().background = Some(priority.budget());
                extend(&mut router, &private);
                session::SessionRouter::new(router, private)
            })
    });
    session.run(input, output).await?;
    Ok(exit.code())
}

/// Serves one session scheduled on `scheduler` with `register_extra` registering
/// stateless feature handlers and `configure` customizing the initial state.
///
/// # Errors
/// Returns an error when the transport or session runtime fails.
pub async fn serve_scheduled(
    input: impl AsyncBufRead + Unpin,
    output: impl AsyncWrite + Unpin,
    scheduler: &vlie_runtime::scheduler::Scheduler,
    register_extra: impl FnOnce(&mut Router<ServerState>),
    configure: impl FnOnce(&mut ServerState, &Arc<session::WorkspaceActor>),
) -> Result<i32, ServerError> {
    scheduler
        .scope(
            vlie_runtime::scheduler::Lane::Interactive,
            vlie_runtime::context::scope_tasks(serve_with_priority(
                input,
                output,
                PriorityLayer::shared(scheduler),
                |router, writer| {
                    register_extra(router);
                    configure(router.state_mut(), writer);
                },
            )),
        )
        .await
}
