// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language server protocol, session, diagnostics, and shared editor test fixtures.

use vlie_test_support as _;

mod actions;
mod assist;
mod colors;
mod commands;
mod completion;
mod completion_inline;
mod completion_list;
mod completion_resolve;
mod conformance;
mod constructor_calls;
mod debug;
mod delivery;
mod file_ops;
mod formatting;
mod handler_wire;
mod hierarchy;
mod inlay;
mod inline_values;
mod invalidation;
mod lenses;
mod library;
mod lifecycle;
mod navigation;
mod notebooks;
mod pull_diagnostics;
mod pull_diagnostics_workspace;
mod refactor_options;
mod rename;
mod resolve;
mod search;
mod semantic;
mod server_entry;
mod session;
mod signature_help;
mod structure;
mod text_search;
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
