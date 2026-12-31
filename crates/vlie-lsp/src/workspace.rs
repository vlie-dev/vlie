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
mod protocol;
mod replay;
mod settings;

use std::path::{Path, PathBuf};

use gen_lsp_types::WorkspaceOptions;
use serde_json::json;
use vlie_project::folder_holding;
use vlie_vfs::{ChangeKind, Vfs};

use crate::server::ServerState;
use crate::window::build_sync;

pub(crate) use self::file_ops::FileOpsGuard;
pub use self::protocol::register;
pub(crate) use self::replay::resync_after_indexing;
#[cfg(test)]
pub(crate) use self::replay::sync_source;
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
    let mut reload_extensions = false;
    let user_config = vlie_project::config::user_config_path().and_then(|user| {
        let name = user.file_name()?.to_os_string();
        let parent = Vfs::canonical_path(user.parent()?);
        Some((name, parent))
    });
    let mut build_paths = Vec::new();
    for vlie_vfs::RawFileEvent { path, kind } in vlie_vfs::coalesce(events) {
        // Checked whatever the sync setting and the trust say, so the model's
        // staleness shows until a sync (REQ-1132).
        changed.push(path.clone());
        if crate::staleness::is_published_model(&path) {
            continue;
        }
        if path
            .file_name()
            .is_some_and(|name| name == vlie_project::CONFIG_FILE_NAME)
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
        if crate::disk_sync::is_build_file(&path) {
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
fn config_reaches(
    path: &Path,
    root: &Path,
    user_config: Option<&(std::ffi::OsString, PathBuf)>,
) -> bool {
    if matches_user_config(path, user_config) {
        return vlie_project::find_config_file(root)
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
        if directory.join(vlie_project::CONFIG_FILE_NAME).is_file() {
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

#[cfg(test)]
mod tests {
    use super::*;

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
        files_changed(&mut state, [(user.clone(), ChangeKind::Deleted)]);
        assert_eq!(
            widths(&state),
            [vlie_project::FormatSettings::default().indent_width, 3]
        );
        // Without its directory, a watcher reports only the directory, which
        // can come with the file already in it.
        let directory = user.parent().unwrap();
        std::fs::remove_dir(directory).unwrap();
        crate::watch::refresh_config_watch(&mut state);
        std::fs::create_dir(directory).unwrap();
        std::fs::write(&user, "[format]\nindent_width = 7\n").unwrap();
        let directory = Vfs::canonical_path(directory);
        files_changed(&mut state, [(directory, ChangeKind::Created)]);
        assert_eq!(widths(&state), [7, 3]);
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
