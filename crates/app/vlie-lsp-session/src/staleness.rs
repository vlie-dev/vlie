// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether each workspace folder's model is stale (REQ-1132). The verdict
//! reads and hashes the folder's build files, so it is a disk-only job that
//! holds no snapshot, started when the workspace is indexed, a build input or
//! the model changes, or a sync ends. It runs no build, so an untrusted
//! folder gets it too.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use async_lsp::ErrorCode;
use vlie_lsp_build_state::staleness::{Folder, check};

use crate::router::Router;
use crate::server::ServerState;

/// A check whose verdicts were refused, because the session, its folders,
/// their trust or the watch generation changed while it ran.
struct Refused {
    generation: u64,
    roots: Vec<PathBuf>,
}

/// Check the models of the folders at `roots` again.
pub fn refresh(state: &mut ServerState, roots: Vec<PathBuf>) {
    if roots.is_empty() {
        return;
    }
    let generation = state.workspace.staleness.start(&roots);
    tracing::trace!(
        checks = state.workspace.staleness.started(),
        "model freshness checks"
    );
    #[cfg(feature = "test-utils")]
    let running = state.workspace.staleness_running.clone();
    let checking = roots.clone();
    let checked = crate::executor::on_disk(
        state,
        &roots,
        move || {
            let folders: Vec<_> = checking.into_iter().map(check).collect();
            #[cfg(feature = "test-utils")]
            if let Some(running) = running {
                running();
            }
            folders
        },
        move |state, folders| {
            install_checked(state, generation, folders);
            Ok(())
        },
    );
    let client = state.client.clone();
    vlie_runtime::context::spawn(async move {
        let Err(error) = checked.await else {
            return;
        };
        if error.code == ErrorCode::CONTENT_MODIFIED {
            // A closed connection has no folders left to check.
            let _ = client.emit(Refused { generation, roots });
        } else {
            // The last verdict stands.
            let message = format!("the model freshness check failed: {}", error.message);
            crate::window::log_error(&client, message);
        }
    });
}

/// Check again the folders of a refused check that are still open and have no
/// later check: what refused it need not have started one.
fn check_refused(state: &mut ServerState, refused: Refused) {
    if state.shutting_down {
        return;
    }
    let mut roots = refused.roots;
    roots.retain(|root| {
        state
            .workspace
            .staleness
            .is_current(root, refused.generation)
            && state.roots.contains(root)
    });
    refresh(state, roots);
}

/// Check the folders that any of `paths`, written, created or removed, is a
/// build input of. A file can be an input of several folders.
pub fn changed<'a>(state: &mut ServerState, paths: impl IntoIterator<Item = &'a Path>) {
    let roots = state
        .workspace
        .staleness
        .affected_roots(&state.roots, paths);
    refresh(state, roots);
}

/// Register the handler of the checks' verdicts.
pub fn register(router: &mut Router<ServerState>) {
    router.event::<Refused>(|state, refused| {
        check_refused(state, refused);
        ControlFlow::Continue(())
    });
}

fn install_checked(state: &mut ServerState, generation: u64, folders: Vec<(PathBuf, Folder)>) {
    let staleness = &mut state.workspace.staleness;
    for (root, folder) in folders {
        if state.roots.contains(&root) {
            staleness.install(root, generation, folder, &mut state.workspace.build_prompts);
        }
    }
    staleness.retain_roots(&state.roots);
    let stale = staleness
        .folders()
        .flat_map(|(_, folder)| folder.anchors.iter().cloned())
        .collect();
    let inputs = staleness
        .folders()
        .map(|(_, folder)| folder.inputs.clone())
        .collect();
    crate::delivery::staleness_changed(state, stale);
    // A file that was not watched yet may have changed since it was read.
    if crate::watch::watch_inputs(state, inputs) {
        refresh(state, state.roots.clone());
    }
}
