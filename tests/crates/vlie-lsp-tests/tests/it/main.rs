// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The language server's integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

use vlie_test_support as _;

mod build_state;
mod conformance;
mod constructor_calls;
mod delivery;
mod executor_reruns;
mod idle_public;
mod invalidation;
mod library_changes;
mod lifecycle;
mod protocol_capabilities;
mod protocol_capability_sets;
mod protocol_code_spans;
mod protocol_concurrency;
mod protocol_config_notices;
mod protocol_descriptor_reports;
mod protocol_diagnostic_markup;
mod protocol_file_ops_guard;
mod protocol_lazy_text;
mod protocol_library_uris;
mod protocol_limits;
mod protocol_log_registry;
mod protocol_logging;
mod protocol_partial_streams;
mod protocol_position;
mod protocol_recency;
mod protocol_recency_capacity;
mod protocol_resolve;
mod protocol_semantic_cache;
mod protocol_served_cache;
mod protocol_settings;
mod protocol_text;
mod protocol_uinteger;
mod protocol_uri;
mod scheduling_snapshot_slots;
mod search;
mod semantic_tokens;
mod server_public;
mod session;
mod session_diagnostics_tests;
mod session_edits_tests;
mod session_executor;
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

mod handler_actions;
mod handler_assist;
mod handler_commands;
mod handler_completion;
mod handler_diagnostic_reports;
mod handler_diagnostic_wire;
mod handler_file_ops;
mod handler_inlay;
mod handler_navigation;
mod handler_refactor_options;
mod handler_semantic;
mod handler_text_search;
mod handler_wire;
mod handler_workspace_pull;

mod session_mapped_pages;

mod session_host_relief;

mod session_workspace_changes;

mod session_workspace_settings;

mod session_command_readiness;

mod session_command_refresh;

mod session_superseding;

mod session_disk_changes;

mod session_disk_membership;

mod session_disk_rescans;

mod session_refresh_contracts;

mod session_delivery_contracts;

mod session_delivery_push;

mod session_delivery_save;

mod session_delivery_configuration;

mod session_document_race;

mod session_progress;

mod session_sync_contracts;

mod session_staleness_race;

mod session_build_prompts;

mod session_disk_jobs;

mod session_request_contracts;

mod session_resuming_contracts;

mod session_shutdown_discovery;

mod session_actor_contracts;

mod session_indexing_wire;

mod session_indexing_percentage;

mod session_server_indexing;

mod session_server_membership;

mod session_project_config;

mod session_usage_contracts;

mod session_usage_writeback;
