// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-change observations belong to the shared workspace. Only a disk
//! job resolves paths, probes trust and reads the reported build inputs.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_lsp_build_state::observations::{Observation, Outcome, read_observation};
use vlie_sync_dispatch::BuildInput;

use crate::router::Router;
use crate::server::ServerState;
use crate::workspace::SyncMode;

use super::{SyncAccepted, log_error, log_warning, prompt_sync};

/// Select candidate build paths after configuration and model dispatch.
/// The disk worker checks whether discovery can actually reach the path.
pub fn candidate(state: &ServerState, path: &Path) -> bool {
    vlie_lsp_disk_changes::is_build_file(path)
        || state
            .roots
            .iter()
            .any(|root| state.workspace.staleness.allows_file(root, path))
}

/// Read the coalesced build paths off the writer, with the shared disk-only
/// admission. Its delivery gate checks the connection, workspace and watch
/// generation and the captured trust policy before installing any result.
pub fn changed(state: &mut ServerState, paths: Vec<PathBuf>) {
    if paths.is_empty() || state.roots.is_empty() {
        return;
    }
    let roots = state.roots.clone();
    let check = state.workspace.build_prompts.start(
        state.connection_id,
        paths.clone(),
        roots.clone(),
        state.workspace.watch.generation(),
    );
    check_paths(state, check, paths, &roots);
}

fn check_paths(state: &mut ServerState, check: u64, paths: Vec<PathBuf>, roots: &[PathBuf]) {
    let memberships: Vec<_> = roots
        .iter()
        .map(|root| {
            (
                root.clone(),
                state.workspace.staleness.inputs(root).cloned(),
            )
        })
        .collect();
    let watch_generation = state.workspace.watch.generation();
    let trust = state.folder_trust_probe();
    let policy = state.client_trust;
    let work = move || {
        paths
            .into_iter()
            .filter_map(|reported| {
                read_observation(
                    &memberships,
                    |root| trust.is_trusted(root),
                    policy,
                    reported,
                )
            })
            .collect::<Vec<_>>()
    };
    let job = crate::executor::on_disk(state, roots, work, move |state, observations| {
        install(state, check, observations);
        Ok(())
    });
    let client = state.client.clone();
    let workspace = state.workspace.rebuilds.identity();
    vlie_runtime::context::spawn(async move {
        if let Err(error) = job.await {
            if error.code != async_lsp::ErrorCode::CONTENT_MODIFIED {
                log_error(
                    &client,
                    format!("build input check failed: {}", error.message),
                );
            }
            let _ = client.emit(Abandoned {
                check,
                workspace,
                watch_generation,
            });
        }
    });
}

struct Recheck {
    check: u64,
    workspace: Arc<()>,
    watch_generation: u64,
}

/// The new watch generation can admit live reports interrupted by indexing.
/// Send them to their original connections, which still own trust policy.
pub fn replay(state: &mut ServerState) {
    let identity = state.workspace.rebuilds.identity();
    let watch_generation = state.workspace.watch.generation();
    let mut abandoned = Vec::new();
    for (check, connection) in state.workspace.build_prompts.replays() {
        if state
            .workspace
            .clients
            .get(&connection)
            .is_none_or(|client| {
                client
                    .client
                    .emit(Recheck {
                        check,
                        workspace: identity.clone(),
                        watch_generation,
                    })
                    .is_err()
            })
        {
            abandoned.push(check);
        }
    }
    for check in abandoned {
        state.workspace.build_prompts.finish(check);
    }
}

struct Abandoned {
    check: u64,
    workspace: Arc<()>,
    watch_generation: u64,
}

/// Release checks that could not return a result through disk admission.
pub(super) fn register(router: &mut Router<ServerState>) {
    router
        .event::<Abandoned>(|state, abandoned| {
            if Arc::ptr_eq(&abandoned.workspace, &state.workspace.rebuilds.identity()) {
                state
                    .workspace
                    .build_prompts
                    .abandon(abandoned.check, abandoned.watch_generation);
            }
            ControlFlow::Continue(())
        })
        .event::<Recheck>(|state, recheck| {
            if Arc::ptr_eq(&recheck.workspace, &state.workspace.rebuilds.identity())
                && recheck.watch_generation == state.workspace.watch.generation()
                && let Some((paths, roots)) = state.workspace.build_prompts.resume(
                    recheck.check,
                    state.connection_id,
                    recheck.watch_generation,
                )
            {
                check_paths(state, recheck.check, paths, &roots);
            }
            ControlFlow::Continue(())
        });
}

/// Install the build-input observations that survived disk admission.
pub fn install(state: &mut ServerState, check: u64, observations: Vec<Observation>) {
    for observation in observations {
        if !state.workspace.build_prompts.accepts(check, &observation)
            || !state.roots.contains(&observation.root)
        {
            continue;
        }
        match observation.outcome {
            Outcome::Refused(message) => {
                log_error(&state.client, message);
                continue;
            }
            Outcome::Read(BuildInput::Unreadable) => log_warning(
                &state.client,
                format!(
                    "could not read build input {}",
                    observation.reported.display()
                ),
            ),
            Outcome::Read(BuildInput::NotRegular) => log_warning(
                &state.client,
                format!(
                    "build input {} is not a regular file",
                    observation.reported.display()
                ),
            ),
            Outcome::Read(_) => {}
        }
        let current = state
            .workspace
            .staleness
            .inputs(&observation.root)
            .map(Arc::as_ref);
        if !state
            .workspace
            .build_prompts
            .observe(check, &observation, current)
        {
            continue;
        }
        #[cfg(feature = "test-utils")]
        {
            state.workspace.build_prompt_effects += 1;
        }
        let accepted = SyncAccepted(observation.root);
        match state.settings.sync {
            SyncMode::Automatic => {
                let _ = state.client.emit(accepted);
            }
            SyncMode::Ask => {
                let name = observation
                    .reported
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                prompt_sync(
                    state,
                    format!("{name} changed. Sync the project model?"),
                    accepted,
                );
            }
        }
    }
    state.workspace.build_prompts.finish(check);
    tracing::trace!(counts = ?state.workspace.build_prompts.counts(), "build input observations");
}
