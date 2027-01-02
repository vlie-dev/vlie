// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace folders, editor settings and file operations (ADR-0445,
//! SPC-0266).
//!
//! The server keeps its workspace model equal to the editor's: folders come
//! and go at runtime (REQ-9862), editor settings are read per folder and
//! applied to every later result (REQ-9863, REQ-9864), and files the editor
//! creates, renames or deletes reach the VFS before later requests run,
//! with directory reads staged off the writer (REQ-9868). A key
//! `.vlie.toml` sets wins over the editor's setting, because the project's
//! own configuration is what every editor and
//! `vlie check` share; the editor settings below are the ones `.vlie.toml`
//! has no key for.

mod protocol;
mod replay;
mod settings;

use std::path::{Path, PathBuf};

use vlie_sync_dispatch::folder_holding;
use vlie_vfs::{ChangeKind, Vfs};

use crate::server::ServerState;
use crate::window::build_sync;

pub use self::protocol::register;
pub use self::replay::resync_after_indexing;
pub use self::replay::sync_sources;
pub(crate) use self::settings::request_configuration;
pub use self::settings::{EditorSettings, SyncMode, apply_settings, settings_schema};
pub(crate) use vlie_lsp_protocol::file_ops_guard::FileOpsGuard;
pub use vlie_lsp_protocol::file_ops_guard::SeedFinished;
pub use vlie_lsp_protocol::protocol::workspace_options as options;

pub(crate) use crate::watch::begin as begin_watching;
pub use crate::watch::replay_buffered;

/// Take `changes`, each a path and what happened to it, from the client's
/// watchers or the server's own, or hold them while indexing reads the
/// workspace: a build file asks to sync, the
/// configuration reloads, and a source or a directory of sources syncs.
pub fn files_changed(
    state: &mut ServerState,
    changes: impl IntoIterator<Item = (PathBuf, ChangeKind)>,
) {
    let applied = vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(|| {
        dispatch_file_changes(state, changes);
    }));
    if let Err(payload) = applied {
        // The rejected report may have changed part of the workspace.
        // Recover from disk and release requests waiting on the operation
        // before forwarding the unwind to notification isolation.
        if state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_some()
        {
            state.reload();
        }
        std::panic::resume_unwind(payload);
    }
}

fn dispatch_file_changes(
    state: &mut ServerState,
    changes: impl IntoIterator<Item = (PathBuf, ChangeKind)>,
) {
    let events: Vec<_> = changes
        .into_iter()
        .map(|(path, kind)| vlie_vfs::RawFileEvent { path, kind })
        .collect();
    // The scan in flight reads the folders from the disk, so what changed
    // while it runs waits for the scan to land and applies after it
    // (REQ-8633).
    if state.workspace.scanning_sources {
        crate::watch::buffer_changes(state, events);
        return;
    }
    let mut sources = Vec::new();
    let mut changed = Vec::new();
    let mut reload_extensions = false;
    let user_config = vlie_sync_dispatch::config::user_config_path().and_then(|user| {
        let name = user.file_name()?.to_os_string();
        let parent = Vfs::canonical_path(user.parent()?);
        Some((name, parent))
    });
    let mut build_paths = Vec::new();
    for vlie_vfs::RawFileEvent { path, kind } in vlie_vfs::coalesce(events) {
        // Checked whatever the sync setting and the trust say, so the model's
        // staleness shows until a sync (REQ-1132).
        changed.push(path.clone());
        if vlie_lsp_watch::is_published_model(&path) {
            continue;
        }
        if path
            .file_name()
            .is_some_and(|name| name == vlie_sync_dispatch::CONFIG_FILE_NAME)
            || matches_user_config(&path, user_config.as_ref())
        {
            if kind == ChangeKind::Deleted {
                let order = state.format_configs.observation_order();
                state.format_configs.observe_daemon(&path, false, order);
            }
            let changed = state
                .reload_project_configs(|root| config_reaches(&path, root, user_config.as_ref()));
            crate::watch::refresh_config_watch(state);
            if changed {
                crate::delivery::configuration_changed(state);
            }
            continue;
        }
        if crate::watch::is_project_config_ancestor(state, &path)
            && let Some(user) = user_config.as_ref()
        {
            // The directory may already hold the configuration it was created
            // for, or have taken it along.
            let file = user.1.join(&user.0);
            let changed =
                state.reload_project_configs(|root| config_reaches(&file, root, Some(user)));
            crate::watch::refresh_config_watch(state);
            if changed {
                crate::delivery::configuration_changed(state);
            }
        }
        if state.is_baseline_path(&path) {
            if state.reload_baselines_for(&path) {
                crate::delivery::configuration_changed(state);
            }
            continue;
        }
        if state.is_baseline_ancestor(&path) {
            crate::watch::refresh_config_watch(state);
            if state.reload_baselines_under(&path) {
                crate::delivery::configuration_changed(state);
            }
        }
        if crate::watch::is_extension_config(state, &path) {
            reload_extensions = true;
            continue;
        }
        if crate::watch::is_extension_config_ancestor(state, &path) {
            reload_extensions = true;
            if folder_holding(&state.roots, &path).is_none()
                && folder_holding(&state.workspace.source_roots, &path).is_none()
            {
                continue;
            }
        }
        if build_sync::candidate(state, &path) {
            build_paths.push(path.clone());
        }
        if vlie_lsp_disk_changes::is_build_file(&path) {
            continue;
        }
        // A watcher reports a created or deleted directory as one event
        // for the directory (BUG-0940).
        sources.push((path, kind));
    }
    if reload_extensions {
        crate::watch::reload_extension_config(state);
    }
    build_sync::changed(state, build_paths);
    crate::disk_sync::sync_paths(state, sources);
    crate::staleness::changed(state, changed.iter().map(PathBuf::as_path));
}

/// A notification from the editor must settle before later requests
/// compute their results, even if indexing or a directory walk is in flight.
pub fn file_operations_changed(
    state: &mut ServerState,
    changes: impl IntoIterator<Item = (PathBuf, ChangeKind)>,
) {
    state.workspace.membership.begin_file_operations();
    files_changed(state, changes);
}

/// A changed configuration can affect a folder only if it lies on the
/// folder's ancestor chain and no nearer configuration shadows it. This
/// includes deletion, when the nearest remaining config may be farther up.
fn config_reaches(
    path: &Path,
    root: &Path,
    user_config: Option<&(std::ffi::OsString, PathBuf)>,
) -> bool {
    if matches_user_config(path, user_config) {
        return vlie_sync_dispatch::find_config_file(root)
            .is_none_or(|file| matches_user_config(&file, user_config));
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    let parent = Vfs::canonical_path(parent);
    // Walk the same lexical ancestors as `load_from`, including a client's
    // symlinked workspace path, and compare them in the VFS's canonical form.
    for directory in root.ancestors() {
        if Vfs::canonical_path(directory) == parent {
            return true;
        }
        if directory
            .join(vlie_sync_dispatch::CONFIG_FILE_NAME)
            .is_file()
        {
            return false;
        }
    }
    false
}

fn matches_user_config(path: &Path, user: Option<&(std::ffi::OsString, PathBuf)>) -> bool {
    user.is_some_and(|(name, parent)| {
        path.file_name() == Some(name.as_os_str())
            && path
                .parent()
                .is_some_and(|left| Vfs::canonical_path(left) == *parent)
    })
}
