// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP 3.18 request handlers, router, capability filter, and server
//! entry point.
//!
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
//! | Every incoming LSP 3.18.0 message and advertised capability has a registered handler. | configuration, project-model or command-line parsing | REQ-9813 | `tests/crates/vlie-lsp-tests/tests/it/conformance.rs::editor_protocol_lists_the_custom_request_handlers` |
//! | Entry routers register every stateless LSP feature handler and serve scoped transports cleanly. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9810 | `tests/crates/vlie-lsp-tests/tests/it/server_entry.rs::register_handlers_and_router_wire_expected_methods` |
//! | Code actions are offered only in forms the client capability declaration can apply. | configuration, project-model or command-line parsing | REQ-9819 | `tests/crates/vlie-lsp-tests/tests/it/actions.rs::action_delivery_requires_a_form_the_client_can_apply` |
//! | Incomplete diagnostic reports refuse import removal at offer and resolve time. | an error path that no source file can reach | REQ-9931 | `tests/crates/vlie-lsp-tests/tests/it/actions.rs::partial_reports_refuse_import_removal_at_offer_and_resolve` |
//! | Signature help label offsets count in UTF-16 units. | a pure data structure or algorithm | REQ-9815 | `tests/crates/vlie-lsp-tests/tests/it/assist.rs::label_offsets_count_in_utf16_units` |
//! | Hover renders Java and Kotlin declarations and returns null on comments or whitespace. | a pure data structure or algorithm | REQ-9819 | `tests/crates/vlie-lsp-tests/tests/it/assist.rs::hover_renders_java_and_kotlin_declarations_and_null_on_comments_or_whitespace` |
//! | Java document color detection and presentation edits round-trip RGB, float, alpha, and hex literals. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-tests/tests/it/colors.rs::java_document_colors_and_presentations_cover_rgb_float_alpha_and_hex` |
//! | Malformed folder arguments in `workspace/executeCommand` are rejected before selecting all folders. | an error path that no source file can reach | REQ-9870 | `tests/crates/vlie-lsp-tests/tests/it/commands.rs::malformed_folder_commands_do_not_select_all_folders` |
//! | Completion registration wires list, resolve, and inline completion handlers on the router. | a pure data structure or algorithm | REQ-9836 | `tests/crates/vlie-lsp-tests/tests/it/completion.rs::register_wires_completion_resolve_and_inline_completion_on_a_bare_router` |
//! | Inline completion offers the top-ranked candidate suffix in Java and Kotlin. | a pure data structure or algorithm | REQ-9836 | `tests/crates/vlie-lsp-tests/tests/it/completion_inline.rs::inline_completion_suggests_unique_prefix_in_java_and_kotlin` |
//! | Completion overlap checks normalize reversed endpoints. | a pure data structure or algorithm | REQ-6048 | `tests/crates/vlie-lsp-tests/tests/it/completion_list.rs::overlapping_completion_edits_normalize_reversed_endpoints` |
//! | Completion lists apply snippet formatting, member imports, and large-list capping. | configuration, project-model or command-line parsing | REQ-6048 | `tests/crates/vlie-lsp-tests/tests/it/completion_list.rs::snippet_capability_member_imports_and_item_limit_shape_completion_lists` |
//! | Lazy completion resolve populates documentation and auto-imports while rejecting conflicting edits. | an error path that no source file can reach | REQ-6048 | `tests/crates/vlie-lsp-tests/tests/it/completion_resolve.rs::resolve_renders_docs_and_lazy_auto_imports_in_java_and_kotlin` |
//! | Debug syntax-tree, item-tree, and metrics endpoints inspect documents and skip memory walks while busy. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-tests/tests/it/debug.rs::syntax_tree_and_item_tree_inspect_java_and_kotlin_documents` |
//! | Package resolution canonicalizes candidate source roots and target paths to pick the deepest root. | a pure data structure or algorithm | REQ-9867 | `tests/crates/vlie-lsp-tests/tests/it/file_ops.rs::a_new_file_starts_with_its_package_and_class` |
//! | Full, range, on-type, and save formatting honor `.vlie.toml` and EditorConfig across Java and Kotlin. | configuration, project-model or command-line parsing | REQ-3313 | `tests/crates/vlie-lsp-tests/tests/it/formatting.rs::full_formatting_formats_java_and_kotlin_and_returns_empty_when_clean` |
//! | Call and type hierarchies traverse Java, Kotlin, anonymous subtypes, and library targets. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-tests/tests/it/hierarchy.rs::call_hierarchy_prepares_and_traverses_java_and_kotlin_calls` |
//! | Inlay hints decode percent-escaped document languages and toggle each hint kind independently. | a pure data structure or algorithm | REQ-9938 | `tests/crates/vlie-lsp-tests/tests/it/inlay.rs::encoded_file_uri_uses_document_language` |
//! | Inline values track lexical scopes, shadowing, and debugger stop lines in Java and Kotlin. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-tests/tests/it/inline_values.rs::java_and_kotlin_inline_values_track_scope_shadowing_and_stop_line` |
//! | Code lenses count Java and Kotlin references and implementations eagerly or lazily and reject shifted ranges. | incremental recomputation | REQ-9839, REQ-9942 | `tests/crates/vlie-lsp-tests/tests/it/lenses.rs::java_and_kotlin_code_lenses_count_references_and_implementations` |
//! | Read-only library content is advertised and served only for valid `vlie-lib:` archive paths. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9874 | `tests/crates/vlie-lsp-tests/tests/it/library.rs::initialize_advertises_vlie_lib_scheme_only_when_client_declares_content` |
//! | Streamed reference retries reject partial locations absent from the completed answer. | concurrency or cancellation | REQ-9827 | `tests/crates/vlie-lsp-tests/tests/it/navigation.rs::retry_rejects_locations_absent_from_the_completed_answer` |
//! | Initialization omits `notebookDocumentSync` and queues no notebook registrations. | configuration, project-model or command-line parsing | REQ-9813 | `tests/crates/vlie-lsp-tests/tests/it/notebooks.rs::initialize_advertises_no_notebook_document_sync_capability` |
//! | Notebook synchronization notifications succeed as silent no-ops without mutating open documents. | an error path that no source file can reach | REQ-9813 | `tests/crates/vlie-lsp-tests/tests/it/notebooks.rs::notebook_notifications_succeed_as_no_ops_without_mutating_open_or_overlay_state` |
//! | Partial pull reports differ from complete reports even when their findings agree. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-lsp-tests/tests/it/pull_diagnostics.rs::partial_diagnostic_delivery_marks_each_item_and_changes_result_identity` |
//! | Workspace diagnostic pulls order active, other open, and working-set closed files and clear unreported URIs deterministically. | a pure data structure or algorithm | REQ-9856 | `tests/crates/vlie-lsp-tests/tests/it/pull_diagnostics_workspace.rs::workspace_pull_orders_active_open_then_other_open_then_working_set_closed` |
//! | Workspace diagnostic pulls stream full partial chunks and return the remaining items. | concurrency or cancellation | REQ-9827 | `tests/crates/vlie-lsp-tests/tests/it/pull_diagnostics_workspace.rs::a_pull_streams_full_chunks_and_answers_the_rest` |
//! | Workspace diagnostic pulls advance past sources removed before analysis. | an error path that no source file can reach | REQ-9856 | `tests/crates/vlie-lsp-tests/tests/it/pull_diagnostics_workspace.rs::review_sync_workspace_pull_advances_past_a_missing_source` |
//! | Interactive refactoring options rerun across internal changes and validate user answers before applying edits. | concurrency or cancellation | REQ-9818 | `tests/crates/vlie-lsp-tests/tests/it/refactor_options.rs::internal_change_reruns_option_lookup_and_edit_computation` |
//! | Prepare-rename and cross-language rename validate identifiers and reject read-only library targets. | an error path that no source file can reach | REQ-6048 | `tests/crates/vlie-lsp-tests/tests/it/rename.rs::prepare_rename_returns_placeholder_or_null_and_refuses_library_documents` |
//! | Versioned `ResolveData` payloads round-trip and detect document text modifications. | a pure data structure or algorithm | REQ-9942 | `tests/crates/vlie-lsp-tests/tests/it/resolve.rs::a_payload_round_trips_and_knows_its_text` |
//! | Semantic token delta edits replace only changed token groups across Java and Kotlin edits. | incremental recomputation | REQ-8387 | `tests/crates/vlie-lsp-tests/tests/it/semantic.rs::a_delta_replaces_only_the_changed_groups` |
//! | Document symbols, selection ranges, links, and workspace symbols adapt to negotiated capabilities. | a pure data structure or algorithm | REQ-9819 | `tests/crates/vlie-lsp-tests/tests/it/structure.rs::document_symbol_switches_between_hierarchical_and_flat_forms_for_java_and_kotlin` |
//! | Text search parses scopes, honors unsaved overlays, and canonicalizes missing leaf directories under symlinked roots. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-tests/tests/it/text_search.rs::unsaved_editor_overlay_takes_precedence_over_disk_text_until_closed` |
//! | Interactive requests answer while shared background permits are occupied by snapshot and disk jobs. | concurrency or cancellation | REQ-1300 | `tests/crates/vlie-lsp-tests/tests/it/wire/priority_tests.rs::interactive_requests_answer_while_jobs_and_a_disk_job_run` |
//! | A diagnostic batch interrupted across an idle rebuild prepares a fresh plan. | concurrency or cancellation | REQ-9897 | `tests/crates/vlie-lsp-tests/tests/it/wire/delivery_batch_tests.rs::a_batch_cancelled_before_an_idle_rebuild_prepares_a_new_plan` |
//! | An unchanged or empty change batch writes no input. | incremental recomputation | REQ-8796 | `tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs::an_unchanged_or_empty_batch_writes_nothing` |
//! | A single-character ranged `didChange` updates the token cache without re-lexing the whole file, while a whole-document change falls back to a full lex. | incremental recomputation | REQ-6215 | `tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs::did_change_single_character_edit_lexes_only_affected_range_and_matches_fresh` |
//! | A client without a declaration-related refresh avoids declaration hashing during keystrokes. | incremental recomputation | REQ-9883 | `tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs::keystroke_without_refresh_support_skips_declaration_hash` |
//! | Every fold follows ten ranged edits in a large open document. | incremental recomputation | REQ-9883, REQ-8802 | `tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs::large_document_keystrokes_preserve_folds` |
//! | Body keystrokes followed by `textDocument/foldingRange` stay incremental and skip allocator purges. | incremental recomputation | REQ-9883 | `tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs::keystroke_syntax_answer_does_not_purge_or_reparse_whole_file` |
//! | Warm completion recovers its cursor without lexing unrelated method bodies. | incremental recomputation | REQ-1345 | `tests/crates/vlie-lsp-tests/tests/it/invalidation.rs::warm_completion_does_not_relex_the_whole_document` |
//! | Earlier body edits preserve later HIR, sites, inference, and hints while shifting diagnostics and navigation positions. | incremental recomputation | REQ-1158 | `tests/crates/vlie-lsp-tests/tests/it/invalidation.rs::trivia_only_body_edits_leave_declaration_readers_memoized` |
//! | Shifted Java and Kotlin bodies retain their cyclic and completing inference memos. | incremental recomputation | REQ-1158 | `tests/crates/vlie-lsp-tests/tests/it/invalidation.rs::shifted_cyclic_and_completing_inference_stays_memoized` |
//! | A warm document check emits no memoized analysis query spans. | incremental recomputation | REQ-8875 | `tests/crates/vlie-lsp-tests/tests/it/invalidation.rs::a_warm_document_check_does_not_execute_memoized_analysis_stages` |
//! | Logging preserves the incremental recomputation of Java and Kotlin requests. | incremental recomputation | REQ-8875 | `tests/crates/vlie-lsp-tests/tests/it/invalidation.rs::an_edit_recomputes_nothing_for_another_document` |
//! | Non-increasing document versions preserve the accepted text and revision. | incremental recomputation | REQ-8798 | `tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs::stale_document_changes_do_not_replace_newer_text` |
//! | File-operation notifications obey the same validated disk rules as watcher events. | incremental recomputation | REQ-9868 | `tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs::file_operations_share_disk_validation` |
//! | A rejected watcher removal leaves the acknowledged registration and native fallback active. | concurrency or cancellation | REQ-8633 | `tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs::refused_watcher_unregistration_keeps_native_coverage` |
//! | A removed folder cannot start a sync on a delayed progress reply. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/window.rs::a_sync_finishing_after_folder_removal_ends_progress_without_a_notice` |
//! | A superseded sync cannot start a build on a delayed progress reply. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/window.rs::a_superseded_sync_ends_progress_without_starting_its_build` |
//! | A refused watcher registration is reported to the editor. | an error path that no source file can reach | REQ-9822 | `tests/crates/vlie-lsp-tests/tests/it/session.rs::watch_coverage_failed_registration_is_reported` |
//! | An edit initializing an open source carries its version. | concurrency or cancellation | REQ-9867 | `tests/crates/vlie-lsp-tests/tests/it/session.rs::did_create_files_versions_open_empty_buffers` |
//! | An accepted build change checks trust again when the prompt is answered. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/window.rs::an_accepted_build_change_does_not_sync_after_trust_revocation` |
//! | Directory file operations settle before later editor requests compute results. | concurrency or cancellation | REQ-9868 | `tests/crates/vlie-lsp-tests/tests/it/session.rs::directory_file_operations_settle_before_the_next_request` |

pub mod actions;
pub mod assist;
mod colors;
pub mod commands;
pub mod completion;
pub mod debug;
pub mod file_ops;
pub(crate) mod formatting;
mod hierarchy;
pub mod inlay;
mod inline_values;
pub mod lenses;
pub mod library;
pub mod navigation;
mod notebooks;
pub mod pull_diagnostics;
pub mod refactor_options;
mod rename;
pub mod resolve;
pub mod semantic;
pub(crate) mod structure;
pub mod text_search;

pub(crate) use vlie_lsp_protocol::recency;
pub use vlie_lsp_protocol::{
    ServerError, bridge, cancellation, capabilities, convert, diagnostics, logging, partial,
    position, protocol, router, transport, uri,
};
use vlie_lsp_scheduling::priority;
pub(crate) use vlie_lsp_session::{delivery, document, idle, sync};
pub use vlie_lsp_session::{executor, server, session, window, workspace};

use std::sync::Arc;

use futures::{AsyncBufRead, AsyncWrite};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};

use crate::bridge::Client;
use crate::router::Router;
use crate::server::ServerState;

/// Registers every stateless LSP feature handler on `router`.
pub fn register_handlers(router: &mut Router<ServerState>) {
    pull_diagnostics::register(router);
    file_ops::register(router);
    structure::register(router);
    navigation::register(router);
    library::register(router);
    hierarchy::register(router);
    assist::register(router);
    actions::register(router);
    inlay::register(router);
    inline_values::register(router);
    colors::register(router);
    lenses::register(router);
    commands::register(router);
    refactor_options::register(router);
    semantic::register(router);
    rename::register(router);
    formatting::register(router);
    notebooks::register(router);
    completion::register(router);
    debug::register(router);
    text_search::register(router);
}

/// The router with every handler registered, over a fresh server state that
/// talks to the client through `client`.
pub fn router(client: Client) -> Router<ServerState> {
    vlie_lsp_session::router_with(client, register_handlers)
}

/// Configure the newly created server state before it handles messages.
///
/// The main loop parses each edit as it arrives, so the caller runs this on
/// a thread with [`vlie_runtime::depth::stack_size`]'s stack, as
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

async fn serve_scheduled(
    input: impl AsyncBufRead + Unpin,
    output: impl AsyncWrite + Unpin,
    scheduler: &vlie_runtime::scheduler::Scheduler,
    configure: impl FnOnce(&mut ServerState, &Arc<session::WorkspaceActor>),
) -> Result<i32, ServerError> {
    vlie_lsp_session::serve_scheduled(input, output, scheduler, register_handlers, configure).await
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
/// calling thread needs [`vlie_runtime::depth::stack_size`]'s stack, as for
/// [`serve_with`].
///
/// # Errors
///
/// Returns `Err` when the runtime can't start or the transport fails.
pub fn serve_scoped(
    input: impl tokio::io::AsyncRead + Unpin,
    output: impl tokio::io::AsyncWrite + Unpin,
    scope: &logging::Scope,
    scheduler: &vlie_runtime::scheduler::Scheduler,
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
                    .submit(vlie_runtime::scheduler::Lane::Background, move || {
                        let _permit = permit;
                        vlie_library_index::flush_stub_cache();
                    })
                    .await,
            );
        }
    });
    // The process goes on without the session's memory.
    vlie_runtime::memory::purge();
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
        .thread_stack_size(vlie_runtime::depth::stack_size());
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
    vlie_library_index::flush_stub_cache();
    served
}
