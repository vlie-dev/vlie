// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the server learns of changes on disk (SPC-0140, SPC-0266): the
//! client's watchers or the server's own, the background scanner, and the
//! extensions' configuration watch.
//!
//! Everything the server's own watcher and scanner report carries the
//! watch generation it was started under. A reload replaces the database
//! and starts a new generation, so a batch the old watcher or scanner had
//! buffered, such as one debounced across a folder's removal, is dropped
//! rather than applied to the new database (REQ-9862).
//!
//! Native watching starts before indexing walks the folders, and remains
//! active until the client confirms current coverage. The changes reported
//! while the walk and the scan are in flight wait
//! in a buffer, and the server replays them once the scan is installed, in
//! the order they arrived (REQ-8633). Event loss and watch handoffs recover
//! all covered inputs as well as source membership. A reload or later
//! indexing drops the buffer because the scan reads after those changes.

use crate::router::Router;
use crate::server::ServerState;
use crate::workspace::files_changed;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;
use vlie_lsp_watch::{
    ConfigWatch,
    session_watch::{self, DiskChanged, ScannerSnapshotRequested, TrustCheck, WatchReply},
};
use vlie_sync_dispatch::BuildInputs;
use vlie_vfs::{RawFileEvent, Vfs};

/// Start native coverage before indexing walks the workspace.
pub fn begin(state: &mut ServerState) {
    state.workspace.watch.invalidate();
    state.workspace.build_prompts.pause();
    crate::window::build_sync::replay(state);
    let mut config = config_watch(state);
    if state.project_config().is_none() {
        config.set_names(vlie_workspace_extensions::ConfigNames::bundled());
    }
    state
        .workspace
        .watch
        .start_coverage(state.connection_id, &state.client, &state.roots, config);
}

/// Start the scanner once indexing has installed what it read.
pub fn indexed(state: &mut ServerState) {
    refresh_config_watch(state);
    start_scanner(state);
}

/// Update configuration watch coverage through the actual watch owner.
pub fn refresh_config_watch(state: &mut ServerState) {
    let config = config_watch(state);
    state
        .workspace
        .watch
        .refresh_config(&state.roots, &state.client, config);
}

/// Resume scanner and trust monitoring for the installed database.
pub fn start_scanner(state: &mut ServerState) {
    state
        .workspace
        .watch
        .start_scanner(&state.roots, &state.client, &state.workspace.vfs);
    if state.client_trust == vlie_sync_dispatch::TrustPolicy::UserList
        && state.project_config().is_some()
        && let Some(root) = state.roots.first().cloned()
    {
        let config_dir = state.trust_config_dir();
        state
            .workspace
            .watch
            .start_trust_checks(root, config_dir, &state.client);
    }
}

/// Replay changes after indexing, or recover all coverage after event loss.
pub fn replay_buffered(state: &mut ServerState) {
    let (events, lost) = state.workspace.watch.take_buffered();
    if lost {
        recover(state);
    } else {
        files_changed(state, events.into_iter().map(|e| (e.path, e.kind)));
    }
}

/// Hold changes while indexing reads the workspace.
pub fn buffer_changes(state: &mut ServerState, events: Vec<RawFileEvent>) {
    state.workspace.watch.buffer(events);
}

/// Restore the state that could have changed without a report. Source and
/// build discovery run on disk jobs. Configuration reload uses the same
/// effective configuration and baseline mechanism as individual events.
fn recover(state: &mut ServerState) {
    if state.workspace.scanning_sources {
        state.workspace.watch.record_loss();
        return;
    }
    if state.reload_project_configs(|_| true) {
        crate::delivery::configuration_changed(state);
    }
    refresh_config_watch(state);
    recover_extension_config(state);
    let roots = state.roots.clone();
    crate::staleness::refresh(state, roots.clone());
    crate::disk_sync::sync_paths(
        state,
        roots.into_iter().map(|root| {
            let kind = if root.exists() {
                vlie_vfs::ChangeKind::Created
            } else {
                vlie_vfs::ChangeKind::Deleted
            };
            (root, kind)
        }),
    );
}

/// Route current watch reports to the workspace's change dispatcher.
pub fn disk_changed(state: &mut ServerState, changed: DiskChanged) {
    let Some((lost, events)) =
        session_watch::classify_events(&mut state.workspace.watch, &state.roots, changed)
    else {
        return;
    };
    if lost {
        recover(state);
    }
    files_changed(
        state,
        events.into_iter().map(|event| (event.path, event.kind)),
    );
}

/// Reply to the scanner of the current watch generation.
pub fn snapshot_requested(state: &ServerState, requested: ScannerSnapshotRequested) {
    session_watch::snapshot_requested(&state.workspace.watch, &state.workspace.vfs, requested);
}

/// Cover current build inputs.
pub fn watch_inputs(state: &mut ServerState, inputs: Vec<Arc<BuildInputs>>) -> bool {
    state
        .workspace
        .watch
        .watch_inputs(&state.roots, &state.client, inputs)
}

/// Process a client handoff answer and recover coverage if needed.
pub fn registration_finished(state: &mut ServerState, reply: WatchReply) {
    if session_watch::registration_finished(&mut state.workspace.watch, &state.roots, reply) {
        recover(state);
    }
}

/// Register the handlers of the server's own watcher and scanner.
pub fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<Option<RecoveredExtensions>>(router, install_recovered_extensions);
    router.event::<WatchReply>(|state, reply| {
        registration_finished(state, reply);
        ControlFlow::Continue(())
    });
    router
        .event::<TrustCheck>(|state, check| {
            if check.generation == state.workspace.watch.generation()
                && state.refresh_extension_trust()
            {
                crate::delivery::configuration_changed(state);
            }
            ControlFlow::Continue(())
        })
        .event::<DiskChanged>(|state, changed| {
            disk_changed(state, changed);
            ControlFlow::Continue(())
        })
        .event::<ScannerSnapshotRequested>(|state, requested| {
            snapshot_requested(state, requested);
            ControlFlow::Continue(())
        });
}

fn extension_config_watch(state: &ServerState) -> ConfigWatch {
    let files = state
        .workspace
        .db
        .extension_config_files()
        .map(|input| {
            vlie_workspace_extensions::ExtensionConfig {
                root: input.root(&state.workspace.db).clone(),
                files: input.files(&state.workspace.db).clone(),
                imported: input.imported(&state.workspace.db).clone(),
            }
            .watched_paths()
        })
        .unwrap_or_default();
    ConfigWatch::extensions(
        vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db),
        files,
    )
}

fn config_watch(state: &ServerState) -> ConfigWatch {
    extension_config_watch(state).with_projects(
        &state.roots,
        state.configured_baseline_paths().map(Path::to_path_buf),
    )
}

/// Whether `path` is a configuration file an extension reads, or one their
/// import lines name.
pub fn is_extension_config(state: &ServerState, path: &Path) -> bool {
    if !state.workspace.watch.has_coverage() {
        return extension_config_watch(state).covers(path);
    }
    state.workspace.watch.configuration().covers(path)
}

/// Whether a report of `path` can bring or remove the directory of a project
/// configuration, which was watched in its place.
pub(crate) fn is_project_config_ancestor(state: &ServerState, path: &Path) -> bool {
    let config = state.workspace.watch.configuration();
    config.covers_project_ancestor(path)
}

/// Whether a directory report can bring or remove an imported configuration.
pub fn is_extension_config_ancestor(state: &ServerState, path: &Path) -> bool {
    if !state.workspace.watch.has_coverage() {
        let config = extension_config_watch(state);
        return config.covers_extension_ancestor(&Vfs::canonical_path(path));
    }
    let config = state.workspace.watch.configuration();
    config.covers_extension_ancestor(&Vfs::canonical_path(path))
}

/// Read the extensions' configuration files again after one was created,
/// changed or deleted, and give the plugins the new text (REQ-1497). Only
/// the Java files whose list of files changed rerun their plugins, because
/// `vlie_def::extension_config` compares each file's list by value; a read
/// that finds what the database holds changes nothing.
pub(crate) fn reload_extension_config(state: &mut ServerState) {
    state.workspace.watch.bump_extension_revision();
    let Some(root) = state.roots.first().cloned() else {
        return;
    };
    let names = vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db);
    let config = vlie_workspace_extensions::read_extension_config(&root, &names);
    install_extension_config(state, config);
}

/// A disk read of extension configuration captured at one watch revision.
pub struct RecoveredExtensions {
    generation: u64,
    revision: u64,
    names: vlie_workspace_extensions::ConfigNames,
    config: vlie_workspace_extensions::ExtensionConfig,
}

impl RecoveredExtensions {
    /// Perform a disk read for the captured generation, revision and names.
    pub fn read(
        root: &Path,
        generation: u64,
        revision: u64,
        names: vlie_workspace_extensions::ConfigNames,
    ) -> Self {
        let config = vlie_workspace_extensions::read_extension_config(root, &names);
        Self {
            generation,
            revision,
            names,
            config,
        }
    }

    /// Watch generation the read belongs to.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Configuration names captured before the read.
    pub fn names(&self) -> &vlie_workspace_extensions::ConfigNames {
        &self.names
    }
}

fn recover_extension_config(state: &mut ServerState) {
    let Some(root) = state.roots.first().cloned() else {
        return;
    };
    let names = vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db);
    let revision = state.workspace.watch.bump_extension_revision();
    let generation = state.workspace.watch.generation();
    crate::executor::spawn_disk_job(
        state,
        "extension configuration recovery",
        move || {
            Some(RecoveredExtensions::read(
                &root, generation, revision, names,
            ))
        },
        |_| None,
    );
}

/// Install the read only if it still names the current configuration.
pub fn install_recovered_extensions(state: &mut ServerState, result: Option<RecoveredExtensions>) {
    if let Some(result) = result
        && result.generation() == state.workspace.watch.generation()
        && result.revision == state.workspace.watch.extension_revision()
        && *result.names() == vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db)
    {
        install_extension_config(state, result.config);
    }
}

fn install_extension_config(
    state: &mut ServerState,
    config: vlie_workspace_extensions::ExtensionConfig,
) {
    use salsa::Setter;
    match state.workspace.db.extension_config_files() {
        Some(input)
            if input.files(&state.workspace.db) == &config.files
                && input.imported(&state.workspace.db) == &config.imported =>
        {
            refresh_config_watch(state);
            return;
        }
        Some(input) => {
            state.internal_change();
            state.before_db_mutation(crate::guard::Update::Configuration);
            input.set_files(&mut state.workspace.db).to(config.files);
            input
                .set_imported(&mut state.workspace.db)
                .to(config.imported);
        }
        None => {
            state.internal_change();
            state.before_db_mutation(crate::guard::Update::Configuration);
            let input = vlie_salsa::ExtensionConfigFiles::builder(
                config.root,
                config.files,
                config.imported,
            )
            .durability(vlie_salsa::Durability::MEDIUM)
            .new(&state.workspace.db);
            state.workspace.db.set_extension_config_files(input);
        }
    }
    // A new import line names a file the watchers don't cover yet.
    refresh_config_watch(state);
    crate::delivery::configuration_changed(state);
}
