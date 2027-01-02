// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP session actor, workspace lifecycle, and synchronization contract tests.

use vlie_test_support as _;

mod delivery;
mod delivery_configuration;
mod delivery_documents;
mod delivery_push;
mod disk_sync;
mod disk_sync_command;
mod disk_sync_membership;
mod disk_sync_rescan;
mod document;
mod edits;
mod executor;
mod executor_jobs;
mod executor_requests;
mod executor_reruns;
mod guard;
mod host_link;
mod idle;
mod poison;
mod refresh;
mod registration;
mod server;
mod server_indexing;
mod server_membership;
mod server_project_config;
mod server_release_notice;
mod server_reload;
mod server_teardown;
mod session;
mod session_actor;
mod session_commit;
mod session_gate;
mod session_serve;
mod staleness;
mod support;
mod sync;
mod usages;
mod watch;
mod window;
mod window_build_sync;
mod workspace;
mod workspace_protocol;
mod workspace_replay;
mod workspace_settings;

thread_local! {
    static WORKSPACE_CACHE: tempfile::TempDir = tempfile::tempdir().expect("workspace test cache");
}

/// Isolated temporary workspace store cache for tests in this process.
fn workspace_cache_dir() -> std::path::PathBuf {
    if let Some(cache) = std::env::var_os("VLIE_RESTART_CACHE") {
        return cache.into();
    }
    WORKSPACE_CACHE.with(|cache| cache.path().to_path_buf())
}

/// Attach a daemon session endpoint when `VLIE_TEST_DAEMON_SESSION` is set.
fn attach_daemon_session(state: &mut vlie_lsp_session::server::ServerState) {
    if std::env::var_os("VLIE_TEST_DAEMON_SESSION").is_none() {
        return;
    }
    let endpoint = vlie_lsp_session::session::SessionEndpoint::new(|endpoint, _, _| {
        if endpoint.attached_actor().is_none() {
            endpoint.set_actor(
                vlie_lsp_session::session::WorkspaceActor::new()
                    .expect("start the workspace writer for daemon-mode tests"),
            );
        }
        Ok(())
    });
    endpoint.attach(state);
}
