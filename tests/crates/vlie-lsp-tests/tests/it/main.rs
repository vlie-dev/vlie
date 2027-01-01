// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The language server's integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

use vlie_test_support as _;

mod build_state;
mod conformance;
mod constructor_calls;
mod delivery;
mod invalidation;
mod idle_public;
mod library_changes;
mod lifecycle;
mod protocol_capabilities;
mod protocol_capability_sets;
mod protocol_code_spans;
mod protocol_config_notices;
mod protocol_descriptor_reports;
mod protocol_lazy_text;
mod protocol_log_registry;
mod protocol_partial_streams;
mod protocol_recency_capacity;
mod protocol_served_cache;
mod protocol_uinteger;
mod scheduling_snapshot_slots;
mod protocol_concurrency;
mod protocol_diagnostic_markup;
mod protocol_file_ops_guard;
mod protocol_library_uris;
mod protocol_limits;
mod protocol_logging;
mod protocol_position;
mod protocol_recency;
mod protocol_resolve;
mod protocol_semantic_cache;
mod protocol_settings;
mod protocol_text;
mod protocol_uri;
mod search;
mod semantic_tokens;
mod server_public;
mod session;
mod session_diagnostics_tests;
mod session_edits_tests;
mod session_executor;
mod executor_reruns;
mod session_gates;
mod session_replay;
mod session_working_set_tests;
mod signature_help;
mod snapshot_guard;
mod window;
mod wire;

thread_local! {
    static WORKSPACE_CACHE: tempfile::TempDir = tempfile::tempdir().expect("workspace test cache");
}

/// Each test's workspace stores remain in its temporary cache, including
/// stores shared by multiple sessions in a restart test. The parent owns
/// the cache directory for all child processes.
fn workspace_cache_dir() -> std::path::PathBuf {
    if let Some(cache) = std::env::var_os("VLIE_RESTART_CACHE") {
        return cache.into();
    }
    WORKSPACE_CACHE.with(|cache| cache.path().to_path_buf())
}

/// Run the same fixtures through the endpoint attachment used by the daemon.
fn attach_daemon_session(state: &mut vlie_lsp::server::ServerState) {
    if std::env::var_os("VLIE_TEST_DAEMON_SESSION").is_none() {
        return;
    }
    let endpoint = vlie_lsp::session::SessionEndpoint::new(|endpoint, _, _| {
        if endpoint.attached_actor().is_none() {
            endpoint.set_actor(
                vlie_lsp::session::WorkspaceActor::new()
                    .expect("start the workspace writer for daemon-mode tests"),
            );
        }
        Ok(())
    });
    endpoint.attach(state);
}
mod protocol_transport;

mod watch_public;
mod watch_registration_public;

mod handler_wire;
mod handler_assist;
mod handler_semantic;
mod handler_inlay;
mod handler_text_search;
mod handler_file_ops;
mod handler_actions;
mod handler_completion;
mod handler_commands;
mod handler_navigation;
mod handler_diagnostic_reports;
mod handler_diagnostic_wire;
mod handler_workspace_pull;
mod handler_refactor_options;
