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

mod file_ops;
mod settings;

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;

use gen_lsp_types::{
    DeleteFilesParams, DidChangeConfigurationNotification, DidChangeWatchedFilesNotification,
    DidChangeWorkspaceFoldersNotification, DidCreateFilesNotification, DidDeleteFilesNotification,
    DidRenameFilesNotification, FileChangeType, RenameFilesParams, Uri, WillCreateFilesRequest,
    WillDeleteFilesRequest, WillRenameFilesRequest, WorkspaceOptions,
};
use serde_json::{Value, json};
use vlie_common::ContentHash;
use vlie_vfs::{ChangeKind, FileDurability, RawFileEvent, ValidatedChange, Vfs};

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;
use crate::window::{self, SyncAccepted};

pub(crate) use self::file_ops::FileOpsGuard;
use self::file_ops::{SeedFinished, file_moves, moved_files_edit, seed_created_files, will_create};
use self::settings::{ConfigurationRegistered, SettingsArrived, apply_settings};
pub use self::settings::{
    EditorSettings, SETTINGS, Setting, SettingKind, SyncMode, request_configuration,
    settings_schema,
};

/// The workspace capabilities the `initialize` result advertises: folder
/// change notifications, and the file operations for Java and Kotlin files
/// and for directories. `willCreate` is advertised only when
/// `advertise_will_create` is set (for clients without `workspace.applyEdit`
/// that declare the `create` resource operation).
pub fn options(advertise_will_create: bool) -> WorkspaceOptions {
    let filters = json!([
        {"pattern": {"glob": "**/*.{java,kt,kts}", "matches": "file"}},
        {"pattern": {"glob": "**/*", "matches": "folder"}}
    ]);
    let mut file_ops = serde_json::Map::from_iter([
        ("didCreate".to_owned(), json!({"filters": filters})),
        ("didRename".to_owned(), json!({"filters": filters})),
        ("didDelete".to_owned(), json!({"filters": filters})),
        ("willRename".to_owned(), json!({"filters": filters})),
        ("willDelete".to_owned(), json!({"filters": filters})),
    ]);
    if advertise_will_create {
        file_ops.insert(
            "willCreate".to_owned(),
            json!({"filters": [{"pattern": {"glob": "**/*.{java,kt,kts}", "matches": "file"}}]}),
        );
    }
    serde_json::from_value(json!({
        "workspaceFolders": {"supported": true, "changeNotifications": true},
        "fileOperations": file_ops
    }))
    .unwrap_or_default()
}

/// The deepest workspace folder among `roots` that holds `path`.
pub(crate) fn folder_holding(roots: &[PathBuf], path: &Path) -> Option<PathBuf> {
    let canonical_path = Vfs::canonical_path(path);
    roots
        .iter()
        .filter_map(|root| {
            let canonical_root = Vfs::canonical_path(root);
            canonical_path
                .starts_with(&canonical_root)
                .then_some((canonical_root.components().count(), root))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, root)| root.clone())
}

pub(crate) use crate::watch::{begin as begin_watching, replay_buffered};

/// Take `changes`, each a path and what happened to it, from the client's
/// watchers or the server's own, or hold them while indexing reads the
/// workspace: a build file asks to sync, the
/// configuration reloads, and a source or a directory of sources syncs.
pub(crate) fn files_changed(
    state: &mut ServerState,
    changes: impl IntoIterator<Item = (PathBuf, ChangeKind)>,
) {
    let applied = vlie_common::isolation::catch(std::panic::AssertUnwindSafe(|| {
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
    for vlie_vfs::RawFileEvent { path, kind } in vlie_vfs::coalesce(events) {
        // Checked whatever the sync setting and the trust say, so the model's
        // staleness shows until a sync (REQ-1132).
        changed.push(path.clone());
        if crate::staleness::is_published_model(&path) {
            continue;
        }
        if crate::disk_sync::is_build_file(&path) {
            let Some(root) = folder_holding(&state.roots, &path) else {
                continue;
            };
            if !state.is_folder_trusted(&root) {
                crate::sync::log_refusal(state, &root);
                continue;
            }
            // A sync runs when the user asks, or at once when they opted
            // into it (REQ-9824).
            match state.settings.sync {
                SyncMode::Automatic => {
                    let _ = state.client.emit(SyncAccepted(root));
                }
                SyncMode::Ask => {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    window::ask_to_sync(state, path, ContentHash::of(&text));
                }
            }
            continue;
        }
        if path
            .file_name()
            .is_some_and(|name| name == vlie_project::CONFIG_FILE_NAME)
            || is_user_config(&path)
        {
            if kind == ChangeKind::Deleted {
                state.format_configs.observe_daemon(&path, false);
            }
            let changed = state.reload_project_configs(|root| config_reaches(&path, root));
            crate::watch::refresh_config_watch(state);
            if changed {
                crate::delivery::configuration_changed(state);
            }
            continue;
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
            crate::watch::reload_extension_config(state);
            continue;
        }
        if crate::watch::is_extension_config_ancestor(state, &path) {
            crate::watch::reload_extension_config(state);
            if folder_holding(&state.roots, &path).is_none()
                && folder_holding(&state.workspace.source_roots, &path).is_none()
            {
                continue;
            }
        }
        // A watcher reports a created or deleted directory as one event
        // for the directory (BUG-0940).
        sources.push((path, kind));
    }
    crate::disk_sync::sync_paths(state, sources);
    crate::staleness::changed(state, changed.iter().map(PathBuf::as_path));
}

/// A notification from the editor must settle before later requests
/// compute their results, even if indexing or a directory walk is in flight.
fn file_operations_changed(
    state: &mut ServerState,
    changes: impl IntoIterator<Item = (PathBuf, ChangeKind)>,
) {
    state.workspace.membership.begin_file_operations();
    files_changed(state, changes);
}

/// A changed configuration can affect a folder only if it lies on the
/// folder's ancestor chain and no nearer configuration shadows it. This
/// includes deletion, when the nearest remaining config may be farther up.
fn config_reaches(path: &Path, root: &Path) -> bool {
    if is_user_config(path) {
        return vlie_project::find_config_file(root).is_none_or(|file| is_user_config(&file));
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
        if directory.join(vlie_project::CONFIG_FILE_NAME).is_file() {
            return false;
        }
    }
    false
}

fn is_user_config(path: &Path) -> bool {
    vlie_project::config::user_config_path().is_some_and(|user| {
        path.file_name() == user.file_name()
            && path
                .parent()
                .zip(user.parent())
                .is_some_and(|(left, right)| {
                    Vfs::canonical_path(left) == Vfs::canonical_path(right)
                })
    })
}

/// Bring source files in line with disk using the same admission and decoding
/// rules as the native watcher (REQ-1085, REQ-1089, REQ-1090).
fn sync_sources(state: &mut ServerState, events: &[RawFileEvent]) {
    let mut validated = state
        .workspace
        .vfs
        .validate_disk_events(events, |_| FileDurability::Medium);
    // The scan may have changed compilation membership between the original
    // event and this reread, even if the VFS already contains the disk text.
    let mut reported: rustc_hash::FxHashSet<_> =
        validated.changes.iter().map(|change| change.file).collect();
    let unread: rustc_hash::FxHashSet<_> = validated.unread.iter().collect();
    let reader = state.workspace.vfs.disk_reader();
    for event in events {
        let Some(file) = state.workspace.vfs.lookup(&event.path) else {
            continue;
        };
        let canonical = state.workspace.vfs.file_path(file);
        if reported.contains(&file)
            || unread.contains(&canonical.to_path_buf())
            || event.kind == ChangeKind::Deleted
            || !reader.admits_path(canonical)
            || state.workspace.vfs.has_overlay(file)
            || state.workspace.vfs.is_deleted(file)
            || !state.missing_from_db_or_workspace(&state.workspace.vfs.ids_of(file))
        {
            continue;
        }
        if let Some(content) = state.workspace.vfs.disk_content(file) {
            reported.insert(file);
            validated.changes.push(ValidatedChange {
                file,
                new_content: content,
                new_hash: state.workspace.vfs.content_hash(file),
                kind: ChangeKind::Created,
                language: state.workspace.vfs.language(file),
                path: vlie_common::logical_path(state.workspace.vfs.file_path(file)),
                durability: FileDurability::Medium,
                undecodable: state.workspace.vfs.undecodable(file),
            });
        }
    }
    crate::disk_sync::record_unread(state, &mut validated);
    let mut changes = validated.changes;
    for change in &mut changes {
        if change.kind != ChangeKind::Deleted
            && state.missing_from_db_or_workspace(&state.workspace.vfs.ids_of(change.file))
        {
            change.kind = ChangeKind::Created;
        }
        let path = state.workspace.vfs.file_path(change.file).to_path_buf();
        state.synced_from_disk(&path);
    }
    let summary = if changes.iter().any(|change| {
        change.kind == ChangeKind::Created && state.workspace.db.lookup_file(change.file).is_none()
    }) {
        state.internal_change();
        state.before_db_mutation(Update::Disk);
        vlie_workspace::apply_validated_changes(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            &state.workspace.layout,
            changes,
        )
    } else {
        let pending = vlie_workspace::PendingChanges::prepare(
            &state.workspace.db,
            &state.workspace.vfs,
            changes,
        );
        if !pending.writes(&state.workspace.db) {
            return;
        }
        state.internal_change();
        state.before_db_mutation(Update::Disk);
        pending.apply(
            &mut state.workspace.db,
            &state.workspace.vfs,
            &state.workspace.layout,
        )
    };
    state
        .workspace
        .usages
        .retire(&state.workspace.db, &state.workspace.vfs, &summary);
    for file in summary.added {
        state.workspace.usages.track(&state.workspace.vfs, file);
    }
    state.refresh_published_sibling_bases();
    crate::delivery::files_changed(state);
}

#[cfg(test)]
pub(crate) fn sync_source(state: &mut ServerState, path: &Path, kind: ChangeKind) {
    sync_sources(
        state,
        &[RawFileEvent {
            path: path.to_path_buf(),
            kind,
        }],
    );
}

/// Read every source a close or a disk change brought up to date while
/// indexing read the workspace from the disk again, unless the editor holds
/// it open, because installing the scan put back the read it made before:
/// a file saved and closed gets its saved text, and one deleted leaves the
/// workspace again (REQ-8799, REQ-8800).
pub(crate) fn resync_after_indexing(state: &mut ServerState) {
    let mut paths: Vec<PathBuf> = state.workspace.synced_while_indexing.drain().collect();
    paths.sort();
    let events: Vec<_> = paths
        .into_iter()
        .filter(|path| crate::disk_sync::is_source(path))
        .map(|path| {
            // A path whose existence can't be read is left as the scan read it,
            // because a failed read never deletes a live file (REQ-8799).
            let kind = match path.try_exists() {
                Ok(false) => ChangeKind::Deleted,
                Ok(true) | Err(_) => ChangeKind::Modified,
            };
            RawFileEvent { path, kind }
        })
        .collect();
    sync_sources(state, &events);
}

fn path_of(uri: &Uri) -> Option<PathBuf> {
    uri::to_path(uri)
}

/// Register the workspace handlers.
pub fn register(router: &mut Router<ServerState>) {
    router
        .notification::<DidChangeWorkspaceFoldersNotification>(|state, params| {
            let removed: Vec<PathBuf> = params
                .event
                .removed
                .iter()
                .filter_map(|f| path_of(&f.uri))
                .collect();
            let mut local = state
                .connection_roots
                .clone()
                .unwrap_or_else(|| state.roots.clone());
            local.retain(|root| !removed.contains(root));
            for root in &removed {
                crate::sync::remove_folder(state, root);
            }
            let kept = local.len();
            for folder in &params.event.added {
                if let Some(path) = path_of(&folder.uri)
                    && !local.contains(&path)
                {
                    local.push(path);
                }
            }
            state.connection_roots = Some(local.clone());
            state.roots = local;
            if let Err(refused) = state.publish_roots() {
                // The folders it had stay, without the ones asked for.
                state.roots.truncate(kept);
                state.connection_roots = Some(state.roots.clone());
                crate::window::show_warning(&state.client, refused.to_string());
                if let Err(refused) = state.publish_roots() {
                    tracing::warn!("{refused}");
                }
            } else {
                let added = state.roots[kept..].to_vec();
                state.syncs.queue_first_syncs(added);
            }
            // An empty folder notification also requests a reload
            // (including newly available source attachments).
            if !state.register_connection() {
                state.reload();
            }
            request_configuration(state);
            ControlFlow::Continue(())
        })
        .notification::<DidChangeConfigurationNotification>(|state, params| {
            if state.client.filter().negotiated().configuration {
                request_configuration(state);
            } else {
                let section = params.settings.get("vlie").cloned().unwrap_or(Value::Null);
                apply_settings(state, EditorSettings::from_sections(&[section]));
            }
            ControlFlow::Continue(())
        })
        .event::<ConfigurationRegistered>(|state, _| {
            state.configuration_registration_pending = false;
            request_configuration(state);
            ControlFlow::Continue(())
        })
        .event::<SettingsArrived>(|state, SettingsArrived { request, sections }| {
            // An answer to an earlier request may describe other folders,
            // and the latest one is still to come.
            if request != state.configuration_requests {
                return ControlFlow::Continue(());
            }
            if let Some(sections) = sections {
                apply_settings(state, EditorSettings::from_sections(&sections));
            }
            // Whether a first sync starts at once depends on `vlie.sync`.
            crate::sync::offer_first_syncs(state);
            ControlFlow::Continue(())
        })
        .event::<SeedFinished>(|state, SeedFinished(paths)| {
            state.file_ops.finish_did_create(&paths);
            ControlFlow::Continue(())
        })
        .notification::<DidCreateFilesNotification>(|state, params| {
            let uris: Vec<Uri> = params.files.into_iter().map(|file| file.uri).collect();
            file_operations_changed(
                state,
                uris.iter()
                    .filter_map(|uri| path_of(uri).map(|path| (path, ChangeKind::Created))),
            );
            seed_created_files(state, &uris);
            ControlFlow::Continue(())
        })
        .notification::<DidDeleteFilesNotification>(|state, params: DeleteFilesParams| {
            let paths: Vec<_> = params
                .files
                .iter()
                .filter_map(|file| path_of(&file.uri))
                .collect();
            for path in &paths {
                state.file_ops.clear_deleted(&Vfs::canonical_path(path));
            }
            file_operations_changed(
                state,
                paths.into_iter().map(|path| (path, ChangeKind::Deleted)),
            );
            ControlFlow::Continue(())
        })
        .notification::<DidRenameFilesNotification>(|state, params: RenameFilesParams| {
            let changes: Vec<_> = params
                .files
                .iter()
                .filter_map(|file| {
                    Some([
                        (path_of(&file.old_uri)?, ChangeKind::Deleted),
                        (path_of(&file.new_uri)?, ChangeKind::Created),
                    ])
                })
                .flatten()
                .collect();
            for (path, kind) in &changes {
                if *kind == ChangeKind::Deleted {
                    state.file_ops.clear_deleted(&Vfs::canonical_path(path));
                }
            }
            file_operations_changed(state, changes);
            ControlFlow::Continue(())
        })
        .notification::<DidChangeWatchedFilesNotification>(|state, params| {
            let changes = params.changes.into_iter().filter_map(|change| {
                let kind = match change.kind {
                    FileChangeType::Created => ChangeKind::Created,
                    FileChangeType::Deleted => ChangeKind::Deleted,
                    FileChangeType::Changed => ChangeKind::Modified,
                    _ => return None,
                };
                path_of(&change.uri).map(|path| (path, kind))
            });
            files_changed(state, changes);
            ControlFlow::Continue(())
        })
        .request::<WillCreateFilesRequest, _>(|state, params| {
            std::future::ready(Ok(will_create(state, params)))
        })
        // A renamed or moved file renames its type or changes its package
        // (REQ-9865, REQ-9866); an edit that can't be made whole is none,
        // and the move goes ahead. The client applies the edit once, as the
        // file moves, so a change during the run runs it again, and a
        // failure answers an error instead of an empty edit. Each run reads
        // the moved files and the edit context from the workspace as it
        // stands then, so a run after a reload names the files by their new
        // ids, once the workspace is indexed again.
        .request::<WillRenameFilesRequest, _>(|state, params| {
            crate::executor::on_snapshot_to_completion::<WillRenameFilesRequest, _, _, _>(
                state,
                move |state: &ServerState| {
                    let moves = file_moves(state, &params).unwrap_or_default();
                    let cx = crate::edits::EditContext::of(state);
                    let configs = state.format_configs.clone();
                    move |db: &vlie_salsa::VlieDatabase| moved_files_edit(db, &moves, &cx, &configs)
                },
            )
        })
        // Deleting a file needs no edit of other files (REQ-9869).
        .request::<WillDeleteFilesRequest, _>(|_, _| std::future::ready(Ok(None)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_belongs_to_its_deepest_folder() {
        let roots = [PathBuf::from("/w"), PathBuf::from("/w/app")];
        assert_eq!(
            folder_holding(&roots, Path::new("/w/app/build.gradle")),
            Some(PathBuf::from("/w/app"))
        );
        assert_eq!(
            folder_holding(&roots, Path::new("/w/pom.xml")),
            Some(PathBuf::from("/w"))
        );
        assert_eq!(folder_holding(&roots, Path::new("/x/pom.xml")), None);
    }

    #[tokio::test]
    async fn review_sync_after_indexing_obeys_disk_admission_for_both_languages() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = ServerState::for_test();
        state.workspace.vfs = Vfs::new().with_max_file_size(32);
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root,
        );
        std::fs::create_dir(root.join(".git")).unwrap();
        let paths = [
            root.join("Big.java"),
            root.join("Big.kt"),
            root.join(".git/Hidden.java"),
            root.join(".git/Hidden.kt"),
        ];
        for path in &paths[..2] {
            std::fs::write(path, " ".repeat(64)).unwrap();
        }
        for path in &paths[2..] {
            std::fs::write(path, "class Hidden {}").unwrap();
        }
        state
            .workspace
            .synced_while_indexing
            .extend(paths.iter().cloned());
        resync_after_indexing(&mut state);
        for path in &paths {
            assert!(
                state.workspace.vfs.lookup(path).is_none(),
                "oversized or excluded file {path:?} was interned"
            );
        }
    }

    #[tokio::test]
    async fn review_sync_unknown_watch_kind_does_not_change_the_document() {
        use async_lsp::LspService;
        let dir = tempfile::tempdir().unwrap();
        let java = dir.path().join("A.java");
        let kotlin = dir.path().join("B.kt");
        for (path, text) in [(&java, "class A {}"), (&kotlin, "class B")] {
            std::fs::write(path, text).unwrap();
        }
        let mut state = ServerState::for_test();
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            dir.path(),
        );
        let filter = state.client().filter().clone();
        let mut router = Router::new(state, filter);
        register(&mut router);
        for path in [&java, &kotlin] {
            std::fs::write(path, "class Changed {}").unwrap();
        }
        let change = |kind| {
            serde_json::from_value(json!({
                "method": "workspace/didChangeWatchedFiles",
                "params": {"changes": [
                    {"uri": uri::from_path(&java), "type": kind},
                    {"uri": uri::from_path(&kotlin), "type": kind}
                ]}
            }))
            .unwrap()
        };
        let _ = router.notify(change(99));
        let state = router.state();
        for (path, expected) in [(&java, "class A {}"), (&kotlin, "class B")] {
            let file = state.workspace.vfs.lookup(path).unwrap();
            assert_eq!(
                state
                    .workspace
                    .db
                    .lookup_file(file)
                    .unwrap()
                    .content(&state.workspace.db)
                    .as_ref(),
                expected
            );
        }
        let _ = router.notify(change(2));
        let state = router.state();
        for path in [&java, &kotlin] {
            let file = state.workspace.vfs.lookup(path).unwrap();
            assert_eq!(
                state
                    .workspace
                    .db
                    .lookup_file(file)
                    .unwrap()
                    .content(&state.workspace.db)
                    .as_ref(),
                "class Changed {}"
            );
        }
    }

    /// File operations use the same validated, batched pipeline as
    /// watcher notifications, even before a watcher reports the paths.
    #[tokio::test]
    async fn file_operations_share_disk_validation() {
        use async_lsp::LspService;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let a = root.join("A.java");
        let b = root.join("B.java");
        let c = root.join("C.java");
        let kt = root.join("K.kt");
        std::fs::write(&a, "class A {}").unwrap();
        std::fs::write(&b, "class B {}").unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![root.to_path_buf()];
        state.workspace.vfs = Vfs::new().with_max_file_size(32);
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root,
        );
        let filter = state.client().filter().clone();
        let mut router = Router::new(state, filter);
        register(&mut router);
        let uri = |path: &Path| uri::from_path(path);
        std::fs::rename(&b, &c).unwrap();
        std::fs::rename(&a, &b).unwrap();
        let before = router.state().workspace.internal_changes;
        let renamed = serde_json::from_value(json!({
            "method": "workspace/didRenameFiles",
            "params": {"files": [
                {"oldUri": uri(&b), "newUri": uri(&c)},
                {"oldUri": uri(&a), "newUri": uri(&b)}
            ]}
        }))
        .unwrap();
        let _ = router.notify(renamed);
        let state = router.state();
        assert_eq!(state.workspace.internal_changes, before + 1);
        for (path, text) in [(&b, "class A {}"), (&c, "class B {}")] {
            let file = state.workspace.vfs.lookup(path).unwrap();
            let input = state.workspace.db.lookup_file(file).unwrap();
            assert_eq!(input.content(&state.workspace.db).as_ref(), text);
        }
        // Both languages obey the reader's size limit, including paths
        // named directly by the editor rather than by a watch.
        std::fs::write(&a, " ".repeat(64)).unwrap();
        std::fs::write(&kt, " ".repeat(64)).unwrap();
        let created = serde_json::from_value(json!({
            "method": "workspace/didCreateFiles",
            "params": {"files": [{"uri": uri(&a)}, {"uri": uri(&kt)}]}
        }))
        .unwrap();
        let _ = router.notify(created);
        let vfs = &router.state().workspace.vfs;
        assert!(vfs.lookup(&a).is_none_or(|file| vfs.is_deleted(file)));
        assert!(vfs.lookup(&kt).is_none());
    }

    #[tokio::test]
    async fn resync_after_indexing_preserves_another_connections_overlay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("A.kt");
        let java = dir.path().join("B.java");
        std::fs::write(&path, "class A").unwrap();
        std::fs::write(&java, "class B {}").unwrap();
        let mut state = ServerState::for_test();
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            dir.path(),
        );
        let file = state.workspace.vfs.lookup(&path).unwrap();
        let editor: Arc<str> = Arc::from("class A { val editor = 1 }");
        state.workspace.vfs.set_overlay(file, editor.clone());
        state.set_text(file, &editor, salsa::Durability::LOW);
        assert!(state.open.is_empty());
        std::fs::remove_file(&path).unwrap();
        sync_source(&mut state, &path, ChangeKind::Deleted);
        let source = state.workspace.db.lookup_file(file).unwrap();
        assert_eq!(source.content(&state.workspace.db), &editor);

        // A post-indexing batch must keep the overlay while rereading
        // another closed source from disk.
        std::fs::write(&java, "class B { int disk; }").unwrap();
        state
            .workspace
            .synced_while_indexing
            .extend([path, java.clone()]);
        resync_after_indexing(&mut state);
        assert!(state.workspace.synced_while_indexing.is_empty());
        let source = state.workspace.db.lookup_file(file).unwrap();
        assert_eq!(source.content(&state.workspace.db), &editor);
        let java_file = state.workspace.vfs.lookup(&java).unwrap();
        let java_input = state.workspace.db.lookup_file(java_file).unwrap();
        assert_eq!(
            java_input.content(&state.workspace.db).as_ref(),
            "class B { int disk; }"
        );
    }

    #[tokio::test]
    async fn file_operations_that_unwind_release_waiting_requests() {
        let mut state = ServerState::for_test();
        state.workspace.membership.begin_file_operations();
        let wait = state
            .workspace
            .membership
            .wait_for_file_operations()
            .unwrap();
        let failed = vlie_common::isolation::catch(std::panic::AssertUnwindSafe(|| {
            files_changed(&mut state, std::iter::from_fn(|| panic!("report failed")));
        }));
        assert!(failed.is_err());
        assert!(wait.ready().await.is_err());
        assert!(
            state
                .workspace
                .membership
                .wait_for_file_operations()
                .is_none()
        );
    }

    /// REQ-9950: unrelated and unchanged events cause no database write;
    /// the nearer nested config shadows a change to its parent.
    #[tokio::test]
    async fn only_folders_reached_by_a_changed_config_are_updated() {
        let workspace = tempfile::tempdir().unwrap();
        let first = workspace.path().join("first");
        let nested = first.join("nested");
        let second = workspace.path().join("second");
        for root in [&nested, &second] {
            std::fs::create_dir_all(root).unwrap();
        }
        let root_config = first.join(".vlie.toml");
        let nested_config = nested.join(".vlie.toml");
        std::fs::write(&root_config, "[lint.rules]\nJ50001 = \"warning\"\n").unwrap();
        std::fs::write(&nested_config, "[lint.rules]\nJ50001 = \"off\"\n").unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![first, second.clone(), nested];
        assert!(state.reload_project_configs(|_| true));
        let before = state.workspace.db.diagnostics_configs().to_vec();
        let changes = state.workspace.internal_changes;
        files_changed(&mut state, [(root_config.clone(), ChangeKind::Modified)]);
        assert_eq!(state.workspace.internal_changes, changes);
        let unrelated = second.join("subdir/.vlie.toml");
        std::fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
        std::fs::write(&unrelated, "[lint]\nenabled = false\n").unwrap();
        files_changed(&mut state, [(unrelated, ChangeKind::Created)]);
        assert_eq!(state.workspace.internal_changes, changes);
        std::fs::write(&root_config, "[lint.rules]\nJ50001 = \"error\"\n").unwrap();
        files_changed(&mut state, [(root_config, ChangeKind::Modified)]);
        let after = state.workspace.db.diagnostics_configs();
        assert!(after[0].1 != before[0].1, "the first config did not change");
        assert!(after[1..] == before[1..], "an unaffected config changed");
        assert_eq!(state.workspace.internal_changes, changes + 1);
    }

    #[tokio::test]
    async fn user_configuration_reload_respects_project_shadowing() {
        // A separate process isolates the user root from other tests in a
        // cargo test process. Nextest also runs this child with the chosen root.
        const CHILD: &str = "VLIE_TEST_USER_CONFIG_RELOAD_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "workspace::tests::user_configuration_reload_respects_project_shadowing",
                ])
                .env(CHILD, "1")
                .env("XDG_CONFIG_HOME", home.path())
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&result.stdout);
            assert!(
                result.status.success() && stdout.contains("1 passed"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        let user = vlie_project::config::user_config_path().unwrap();
        std::fs::create_dir_all(user.parent().unwrap()).unwrap();
        std::fs::write(&user, "[format]\nindent_width = 2\n").unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let first = workspace.path().join("first");
        let second = workspace.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join(".vlie.toml"), "[format]\nindent_width = 3\n").unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![first, second];
        assert!(state.reload_project_configs(|_| true));
        let widths = |state: &ServerState| {
            state
                .workspace
                .project_configs
                .iter()
                .map(|(root, config)| {
                    config
                        .format
                        .resolve(
                            vlie_common::Language::Java,
                            &root.join("A.java"),
                            Default::default(),
                        )
                        .indent_width
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(widths(&state), [2, 3]);
        std::fs::write(&user, "[format]\nindent_width = 5\n").unwrap();
        files_changed(&mut state, [(user.clone(), ChangeKind::Modified)]);
        assert_eq!(widths(&state), [5, 3]);
        std::fs::remove_file(&user).unwrap();
        files_changed(&mut state, [(user, ChangeKind::Deleted)]);
        assert_eq!(
            widths(&state),
            [vlie_project::FormatSettings::default().indent_width, 3]
        );
    }

    /// A client may name a workspace through a symlink. Its ancestor
    /// configuration applies to files stored under the canonical VFS root.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_symlinked_workspace_uses_the_clients_config_ancestors() {
        let workspace = tempfile::tempdir().unwrap();
        let physical = workspace.path().join("physical/project");
        let logical = workspace.path().join("logical/project");
        std::fs::create_dir_all(&physical).unwrap();
        std::fs::create_dir_all(logical.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&physical, &logical).unwrap();
        let config = logical.parent().unwrap().join(".vlie.toml");
        std::fs::write(&config, "[lint.rules]\nJ50001 = \"off\"\n").unwrap();
        let first = workspace.path().join("first");
        std::fs::create_dir_all(&first).unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![first, logical];
        assert!(state.reload_project_configs(|_| true));
        let file = Vfs::canonical_path(&physical.join("A.java"));
        let kind = vlie_common::DiagnosticKind::UnusedImport;
        let level = |state: &ServerState| {
            vlie_salsa::diagnostics_config_for_path(&state.workspace.db, &file)
                .unwrap()
                .resolve_severity(&state.workspace.db, kind, kind.default_severity())
        };
        assert_eq!(level(&state), None);
        std::fs::write(&config, "[lint.rules]\nJ50001 = \"warning\"\n").unwrap();
        files_changed(&mut state, [(config, ChangeKind::Modified)]);
        assert_eq!(level(&state), Some(vlie_common::Severity::Warning));
    }

    #[test]
    fn build_files_and_sources_are_told_apart() {
        assert!(crate::disk_sync::is_build_file(Path::new(
            "/w/app/build.gradle.kts"
        )));
        assert!(crate::disk_sync::is_build_file(Path::new("/w/pom.xml")));
        assert!(crate::disk_sync::is_build_file(Path::new(
            "/w/MODULE.bazel"
        )));
        assert!(crate::disk_sync::is_build_file(Path::new(
            "/w/app/BUILD.bazel"
        )));
        assert!(!crate::disk_sync::is_build_file(Path::new("/w/App.java")));
        assert!(crate::disk_sync::is_source(Path::new("/w/App.kt")));
    }

    /// REQ-8796: a duplicate Modified event for an unchanged closed file
    /// writes nothing across its views, advances no `internal_changes`,
    /// records no snapshot-guard breach at 17 snapshots, and leaves a queued
    /// request's snapshot intact so it completes without cancellation.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_duplicate_modified_event_neither_breaches_nor_cancels_a_queued_request() {
        use salsa::Setter;
        use vlie_salsa::Db;

        let workspace = tempfile::tempdir().unwrap();
        let path = workspace.path().join("A.java");
        std::fs::write(&path, "class A {}\n").unwrap();

        let mut state = ServerState::for_test();
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            workspace.path(),
        );
        let primary = state.workspace.vfs.lookup(&path).unwrap();
        let view = state.workspace.vfs.add_view(primary);
        vlie_salsa::apply_vfs_changes(
            &mut state.workspace.db,
            &[vlie_salsa::VfsChange::create(
                view,
                Arc::from("class A {}\n"),
                vlie_common::Language::Java,
                path.to_string_lossy().as_ref().into(),
                salsa::Durability::MEDIUM,
            )],
        );
        let input = state.workspace.db.workspace().unwrap();
        let mut files = input.files(&state.workspace.db).to_vec();
        files.push(view);
        input.set_files(&mut state.workspace.db).to(files.into());

        let (runtime, release) = crate::executor::tests::occupied();
        let held: Vec<_> = (0..crate::guard::MAX_OUTSTANDING_SNAPSHOTS)
            .map(|_| state.snapshot())
            .collect();
        let queued = crate::executor::start_on(
            &runtime,
            state.snapshot(),
            move |db: &vlie_salsa::VlieDatabase| {
                db.lookup_file(primary).unwrap().content(db).to_string()
            },
            &mut state.workspace.snapshots,
            crate::executor::Lease::default(),
        );
        assert_eq!(state.workspace.db.outstanding_snapshots(), 17);

        let internal_before = state.workspace.internal_changes;
        sync_source(&mut state, &path, ChangeKind::Modified);

        assert_eq!(
            state.workspace.internal_changes, internal_before,
            "an unchanged closed file must not advance internal_changes"
        );
        let _ = release.send(());
        let outcome = queued.await;
        assert!(
            matches!(outcome, crate::executor::Run::Done(ref text) if text == "class A {}\n"),
            "a duplicate Modified event must not shed or cancel a queued request"
        );
        let next = state.workspace.snapshots.breach(std::time::Instant::now());
        assert_eq!(
            next.breaches_in_window, 1,
            "a duplicate Modified event must not trip the snapshot guard"
        );
        drop(held);
        drop(runtime);
    }

    #[cfg(unix)]
    #[test]
    fn folder_holding_matches_files_reached_through_a_workspace_alias() {
        use std::os::unix::fs::symlink;

        let real = tempfile::tempdir().unwrap();
        let inner = real.path().join("inner");
        let file = inner.join("src/App.java");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "class App {}").unwrap();
        let missing = inner.join("src/test/java/Missing.java");

        let alias_parent = tempfile::tempdir().unwrap();
        let outer_alias = alias_parent.path().join("outer-alias");
        let inner_alias = alias_parent.path().join("inner-alias");
        symlink(real.path(), &outer_alias).unwrap();
        symlink(&inner, &inner_alias).unwrap();

        // Single aliased root matches canonical file path and missing descendant.
        let single = vec![outer_alias.clone()];
        assert_eq!(folder_holding(&single, &file), Some(outer_alias.clone()));
        assert_eq!(folder_holding(&single, &missing), Some(outer_alias));

        // Overlapping real outer root + aliased deeper root must choose the deeper root
        // for both existing and missing files under the deeper folder.
        let overlapping = vec![real.path().canonicalize().unwrap(), inner_alias.clone()];
        assert_eq!(
            folder_holding(&overlapping, &file),
            Some(inner_alias.clone()),
            "an aliased deeper folder must win over an outer real folder"
        );
        assert_eq!(
            folder_holding(&overlapping, &missing),
            Some(inner_alias),
            "a missing file under an aliased deeper folder must still select that folder"
        );
        assert_eq!(
            folder_holding(&overlapping, &real.path().join("pom.xml")),
            Some(real.path().canonicalize().unwrap())
        );
    }

    #[cfg(windows)]
    #[test]
    fn folder_holding_matches_overlapping_verbatim_and_ordinary_windows_roots() {
        let strip_verbatim = |path: &Path| -> PathBuf {
            let text = path.to_string_lossy();
            PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
        };
        let tmp = tempfile::tempdir().unwrap();
        let verbatim_outer = tmp.path().canonicalize().unwrap();
        let ordinary_outer = strip_verbatim(&verbatim_outer);
        let verbatim_inner = verbatim_outer.join("inner");
        let ordinary_inner = ordinary_outer.join("inner");
        let file = ordinary_inner.join("src/App.java");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "class App {}").unwrap();
        let missing = verbatim_inner.join("src/test/java/Missing.java");

        let roots = vec![ordinary_outer.clone(), verbatim_inner.clone()];
        assert_eq!(folder_holding(&roots, &file), Some(verbatim_inner.clone()));
        assert_eq!(folder_holding(&roots, &missing), Some(verbatim_inner));
        assert_eq!(
            folder_holding(&roots, &verbatim_outer.join("pom.xml")),
            Some(ordinary_outer)
        );
    }
}

#[cfg(test)]
mod protocol_tests {
    //! Workspace and synchronization contracts on the actual LSP wire.

    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request, Uri};
    use serde_json::{Value, json};

    use crate::guard::tests::Wire;
    use crate::uri;

    // A read-only writer fence, exposing state reached through actual messages.
    enum Inspect {}
    impl Request for Inspect {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/syncInspect");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    fn serve() -> Wire {
        Wire::serve(|router| {
            router.request::<Inspect, _>(|state, params| {
                let document = params.as_str().map(Uri::from).and_then(|uri| uri::to_path(&uri));
                let open = document.as_ref().and_then(|path| state.open.get(path));
                let file = document.as_ref().and_then(|path| state.workspace.vfs.lookup(path));
                let source = file.and_then(|id| state.workspace.db.lookup_file(id));
                std::future::ready(Ok(json!({
                    "open": open.is_some(), "version": open.map(|doc| doc.version),
                    "interned": file.is_some(),
                    "text": source.map(|file| file.content(&state.workspace.db).to_string()),
                    "language": source.map(|file| format!("{:?}", file.language(&state.workspace.db))),
                    "roots": state.roots.iter().map(|root| uri::from_path(root)).collect::<Vec<_>>(),
                    "telemetry": state.settings.telemetry,
                    "formatOnSave": state.settings.format_on_save,
                })))
            });
        })
    }

    async fn request(wire: &mut Wire, id: i64, method: &str, params: Value) -> Value {
        wire.send_request(id, method, params).await;
        wire.response(id).await
    }

    async fn initialize(wire: &mut Wire, params: Value) -> Value {
        let reply = request(wire, 0, "initialize", params).await;
        assert!(reply.get("error").is_none(), "{reply}");
        wire.notify("initialized", json!({})).await;
        reply["result"]["capabilities"].clone()
    }

    async fn indexed(wire: &mut Wire) {
        wire.until(|message| {
            message["method"] == "$/logTrace"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("indexed "))
        })
        .await;
    }

    async fn inspect(wire: &mut Wire, uri: Option<&Uri>) -> Value {
        request(wire, -7, "test/syncInspect", json!(uri)).await["result"].clone()
    }

    #[tokio::test]
    async fn review_protocol_document_sync_versions_range_length_save_and_notebook_refusal() {
        let root = tempfile::tempdir().unwrap();
        let java = root.path().join("A.java");
        let kotlin = root.path().join("B.kt");
        std::fs::write(&java, "class DiskJava {}").unwrap();
        std::fs::write(&kotlin, "class DiskKotlin").unwrap();
        let mut wire = serve();
        let capabilities = initialize(&mut wire, json!({
            "processId":null,"rootUri":uri::from_path(root.path()),"trace":"messages",
            "capabilities":{"textDocument":{"synchronization":{"dynamicRegistration":true,
                "willSave":true,"willSaveWaitUntil":true,"didSave":true},"diagnostic":{}},
                "notebookDocument":{"synchronization":{"dynamicRegistration":true,"executionSummarySupport":true}}}
        })).await;
        assert_eq!(
            capabilities["textDocumentSync"],
            json!({
                "openClose":true,"change":2,"willSave":true,"willSaveWaitUntil":true,"save":true
            })
        );
        assert!(capabilities.get("notebookDocumentSync").is_none());
        indexed(&mut wire).await;
        wire.wait_for_usage_collection().await;
        for (id, path, language, expected_language, disk) in [
            (1, &java, "java", "Java", "class DiskJava {}"),
            (2, &kotlin, "kotlin", "Kotlin", "class DiskKotlin"),
        ] {
            let uri = uri::from_path(path);
            assert_eq!(inspect(&mut wire, Some(&uri)).await["text"], disk);
            wire.notify(
                "textDocument/didOpen",
                json!({"textDocument":{
                    "uri":uri,"languageId":language,"version":5,"text":"class A {}"
                }}),
            )
            .await;
            let opened = inspect(&mut wire, Some(&uri)).await;
            assert_eq!(opened["text"], "class A {}");
            assert_eq!(opened["version"], 5);
            assert_eq!(opened["language"], expected_language);
            // Deprecated rangeLength is not authoritative. The negotiated
            // range says to replace A only, even when it conflicts with length.
            wire.notify("textDocument/didChange", json!({"textDocument":{"uri":uri,"version":6},
                "contentChanges":[{"range":{"start":{"line":0,"character":6},"end":{"line":0,"character":7}},
                "rangeLength":999,"text":"B"}]})).await;
            let changed = inspect(&mut wire, Some(&uri)).await;
            assert_eq!(changed["version"], 6);
            assert_eq!(changed["text"], "class B {}");
            wire.notify(
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":7},
                "contentChanges":[{"text":"class C {}"}]}),
            )
            .await;
            // All save reasons are valid and independent of the stored text.
            for reason in [1, 2, 3] {
                wire.notify(
                    "textDocument/willSave",
                    json!({"textDocument":{"uri":uri},"reason":reason}),
                )
                .await;
            }
            let before_save = request(
                &mut wire,
                id,
                "textDocument/willSaveWaitUntil",
                json!({
                    "textDocument":{"uri":uri},"reason":3
                }),
            )
            .await;
            assert!(before_save.get("result").is_some());
            assert!(before_save["result"].is_null());
            wire.notify(
                "textDocument/didSave",
                json!({"textDocument":{"uri":uri},"text":"class Ignored {}"}),
            )
            .await;
            let saved = inspect(&mut wire, Some(&uri)).await;
            assert_eq!(saved["version"], 7);
            assert_eq!(saved["text"], "class C {}");
            wire.notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}))
                .await;
            let closed = inspect(&mut wire, Some(&uri)).await;
            assert_eq!(closed["open"], false);
            assert_eq!(closed["text"], disk);
        }

        // Notebook support is optional and intentionally unoffered (#746).
        // Even a well-formed unsolicited cell lifecycle adds no source overlay.
        let notebook = uri::from_path(&root.path().join("N.ipynb"));
        let cell = uri::from_path(&root.path().join("Cell.kt"));
        wire.notify("notebookDocument/didOpen", json!({"notebookDocument":{
            "uri":notebook,"notebookType":"jupyter-notebook","version":1,"metadata":{"title":"N"},
            "cells":[{"kind":2,"document":cell,"metadata":{"a":1},"executionSummary":{"executionOrder":1,"success":true}}]
        },"cellTextDocuments":[{"uri":cell,"languageId":"kotlin","version":1,"text":"class Cell"}]})).await;
        assert_eq!(inspect(&mut wire, Some(&cell)).await["interned"], false);
        wire.notify("notebookDocument/didChange", json!({"notebookDocument":{"uri":notebook,"version":2},
            "change":{"metadata":{"title":"Modified"},"cells":{"textContent":[{"document":{"uri":cell,"version":2},
                "changes":[{"text":"class Modified"}]}],"data":[{"kind":2,"document":cell,"metadata":{"updated":true}}]}}})).await;
        wire.notify(
            "notebookDocument/didSave",
            json!({"notebookDocument":{"uri":notebook}}),
        )
        .await;
        wire.notify(
            "notebookDocument/didClose",
            json!({"notebookDocument":{"uri":notebook},"cellTextDocuments":[{"uri":cell}]}),
        )
        .await;
        assert_eq!(inspect(&mut wire, Some(&cell)).await["interned"], false);
        assert!(
            wire.seen()
                .iter()
                .all(|message| message["method"] != "client/registerCapability")
        );
    }

    #[tokio::test]
    async fn review_protocol_workspace_configuration_scope_folder_order_and_null() {
        let root_a = tempfile::tempdir().unwrap();
        let root_b = tempfile::tempdir().unwrap();
        let root_c = tempfile::tempdir().unwrap();
        let a = uri::from_path(root_a.path());
        let b = uri::from_path(root_b.path());
        let c = uri::from_path(root_c.path());
        let mut wire = serve();
        let capabilities = initialize(&mut wire, json!({
            "processId":null,"trace":"messages","workspaceFolders":[{"uri":a,"name":"alpha"},{"uri":b,"name":"beta"}],
            "capabilities":{"workspace":{"configuration":true,"workspaceFolders":true}}
        })).await;
        assert_eq!(
            capabilities["workspace"]["workspaceFolders"],
            json!({"supported":true,"changeNotifications":true})
        );
        let first = wire
            .until(|m| m["method"] == "workspace/configuration")
            .await;
        assert_eq!(
            first["params"]["items"],
            json!([{"scopeUri":a,"section":"vlie"},{"scopeUri":b,"section":"vlie"}])
        );
        wire.send(json!({"jsonrpc":"2.0","id":first["id"],"result":[null,{"telemetry":true,"formatOnSave":true}]})).await;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let state = inspect(&mut wire, None).await;
                if state["telemetry"] == true && state["formatOnSave"] == true {
                    assert_eq!(state["roots"], json!([a, b]));
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("scope B applies where A returned null");
        wire.notify("workspace/didChangeWorkspaceFolders", json!({"event":{
            "removed":[{"uri":a,"name":"unrelated display name"}],"added":[{"uri":c,"name":"gamma"}]
        }})).await;
        let second = wire
            .until(|m| m["method"] == "workspace/configuration")
            .await;
        assert_eq!(
            second["params"]["items"],
            json!([{"scopeUri":b,"section":"vlie"},{"scopeUri":c,"section":"vlie"}])
        );
        wire.send(json!({"jsonrpc":"2.0","id":second["id"],"result":[{"telemetry":false},{"telemetry":true,"formatOnSave":false}]})).await;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let state = inspect(&mut wire, None).await;
                if state["telemetry"] == false && state["formatOnSave"] == false {
                    assert_eq!(state["roots"], json!([b, c]));
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("first setting wins in current folder order");
        assert!(
            wire.seen()
                .iter()
                .all(|m| m["method"] != "workspace/workspaceFolders")
        );

        let mut legacy = serve();
        initialize(&mut legacy, json!({"processId":null,"capabilities":{}})).await;
        legacy
            .notify(
                "workspace/didChangeConfiguration",
                json!({"settings":{"vlie":{"telemetry":true,"formatOnSave":true}}}),
            )
            .await;
        let state = inspect(&mut legacy, None).await;
        assert_eq!(state["telemetry"], true);
        assert_eq!(state["formatOnSave"], true);
        assert!(
            legacy
                .seen()
                .iter()
                .all(|m| m["method"] != "workspace/configuration")
        );
    }

    #[tokio::test]
    async fn review_protocol_watch_registration_relative_and_global_patterns() {
        let root = tempfile::tempdir().unwrap();
        let root_uri = uri::from_path(root.path());
        for relative in [false, true] {
            let mut wire = serve();
            initialize(&mut wire,json!({
                "processId":null,"rootUri":root_uri,"trace":"messages",
                "capabilities":{"workspace":{"didChangeWatchedFiles":{"dynamicRegistration":true,"relativePatternSupport":relative}}}
            })).await;
            let request = wire
                .until(|m| {
                    m["method"] == "client/registerCapability"
                        && m["params"]["registrations"]
                            .as_array()
                            .is_some_and(|items| {
                                items
                                    .iter()
                                    .any(|r| r["method"] == "workspace/didChangeWatchedFiles")
                            })
                })
                .await;
            let registration = request["params"]["registrations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["method"] == "workspace/didChangeWatchedFiles")
                .unwrap();
            assert_eq!(registration["id"], "vlie:watched-files");
            let watchers = registration["registerOptions"]["watchers"]
                .as_array()
                .unwrap();
            for pattern in [
                "**/*.{java,kt,kts}",
                "**/.vlie.toml",
                "**/.vlie/project.json",
            ] {
                let expected = if relative {
                    json!({"baseUri":root_uri,"pattern":pattern})
                } else {
                    json!(pattern)
                };
                let watcher = watchers
                    .iter()
                    .find(|w| w["globPattern"] == expected)
                    .unwrap_or_else(|| panic!("missing {expected}: {watchers:?}"));
                assert!(watcher.get("kind").is_none(), "default all change kinds");
            }
            wire.send(json!({"jsonrpc":"2.0","id":request["id"],"result":null}))
                .await;
        }
    }

    #[tokio::test]
    async fn review_protocol_file_operation_filters_and_unsupported_will_create() {
        for (apply_edit, document_changes, resource_create, fallback) in [
            (true, true, true, false),
            (false, false, true, false),
            (false, true, false, false),
            (false, true, true, true),
        ] {
            let root = tempfile::tempdir().unwrap();
            // A modeled source root gives willCreate its package and source level.
            let src = root.path().join("src");
            std::fs::create_dir(&src).unwrap();
            std::fs::create_dir(root.path().join(".vlie")).unwrap();
            std::fs::write(root.path().join(".vlie/project.json"), json!({"version":2,
                "model_features":vlie_project::MODEL_FEATURES,"build_files":{},"modules":[{
                    "id":":app","path":".","source_roots":[{"path":"src","kind":"source","language":"java"}],"dependencies":[]
                }]}).to_string()).unwrap();
            let path = src.join("New.java");
            let uri = uri::from_path(&path);
            let mut wire = serve();
            let capabilities = initialize(&mut wire,json!({"processId":null,"rootUri":uri::from_path(root.path()),"trace":"messages",
                "capabilities":{"workspace":{"fileOperations":{"didCreate":true,"didRename":true,"didDelete":true,
                    "willCreate":true,"willRename":true,"willDelete":true},"applyEdit":apply_edit,
                    "workspaceEdit":{"documentChanges":document_changes,"resourceOperations":if resource_create {vec!["create"]} else {vec![]}}}}
            })).await;
            let operations = &capabilities["workspace"]["fileOperations"];
            let filters = json!([{"pattern":{"glob":"**/*.{java,kt,kts}","matches":"file"}},{"pattern":{"glob":"**/*","matches":"folder"}}]);
            for operation in [
                "didCreate",
                "didRename",
                "didDelete",
                "willRename",
                "willDelete",
            ] {
                assert_eq!(operations[operation], json!({"filters":filters}));
            }
            assert_eq!(operations.get("willCreate").is_some(), fallback);
            if fallback {
                assert_eq!(
                    operations["willCreate"],
                    json!({"filters":[{"pattern":{"glob":"**/*.{java,kt,kts}","matches":"file"}}]})
                );
            }
            indexed(&mut wire).await;
            let deletion = request(
                &mut wire,
                1,
                "workspace/willDeleteFiles",
                json!({"files":[{"uri":uri}]}),
            )
            .await;
            assert_eq!(deletion.get("result"), Some(&Value::Null));
            let creation = request(
                &mut wire,
                2,
                "workspace/willCreateFiles",
                json!({"files":[{"uri":uri}]}),
            )
            .await;
            if fallback {
                let expected_range =
                    json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}});
                let edit = &creation["result"];
                assert!(edit.get("changes").is_none());
                assert!(edit.get("changeAnnotations").is_none());
                let changes = edit["documentChanges"]
                    .as_array()
                    .expect("fallback workspace edit");
                assert_eq!(changes.len(), 2);
                assert_eq!(
                    changes[0],
                    json!({"kind":"create","uri":uri,"options":{"ignoreIfExists":true}})
                );
                assert_eq!(
                    changes[1]["textDocument"],
                    json!({"uri":uri,"version":null})
                );
                assert_eq!(changes[1]["edits"][0]["range"], expected_range);
                assert!(
                    changes[1]["edits"][0]["newText"]
                        .as_str()
                        .unwrap()
                        .contains("class New")
                );
                assert_eq!(
                    request(
                        &mut wire,
                        3,
                        "workspace/willCreateFiles",
                        json!({"files":[{"uri":uri}]})
                    )
                    .await["result"],
                    Value::Null
                );
            } else {
                assert_eq!(creation.get("result"), Some(&Value::Null));
            }
            if apply_edit {
                std::fs::write(&path, "").unwrap();
                wire.notify("workspace/didCreateFiles", json!({"files":[{"uri":uri}]}))
                    .await;
                let apply = wire.until(|m| m["method"] == "workspace/applyEdit").await;
                assert_eq!(apply["params"]["label"], "Initialize new file");
                assert!(apply["params"].get("metadata").is_none());
                let edit = &apply["params"]["edit"];
                assert!(edit.get("changes").is_none());
                assert!(edit.get("changeAnnotations").is_none());
                let changes = edit["documentChanges"].as_array().unwrap();
                assert_eq!(changes.len(), 1);
                assert_eq!(
                    changes[0]["textDocument"],
                    json!({"uri":uri,"version":null})
                );
                assert_eq!(
                    changes[0]["edits"][0]["range"],
                    json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}})
                );
                assert!(
                    changes[0]["edits"][0]["newText"]
                        .as_str()
                        .unwrap()
                        .contains("class New")
                );
                wire.send(json!({"jsonrpc":"2.0","id":apply["id"],"result":{
                    "applied":false,"failureReason":"refused","failedChange":0
                }}))
                .await;
                let next_path = src.join("Next.java");
                std::fs::write(&next_path, "").unwrap();
                let next_uri = uri::from_path(&next_path);
                wire.notify(
                    "workspace/didCreateFiles",
                    json!({"files":[{"uri":next_uri}]}),
                )
                .await;
                let next = wire.until(|m| m["method"] == "workspace/applyEdit").await;
                assert_eq!(
                    next["params"]["edit"]["documentChanges"][0]["textDocument"]["uri"],
                    json!(next_uri)
                );
                wire.send(json!({"jsonrpc":"2.0","id":next["id"],"result":{"applied":true}}))
                    .await;
            }
        }
    }
}
