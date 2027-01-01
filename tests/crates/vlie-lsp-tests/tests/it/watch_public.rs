// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::watch::{
    RecoveredExtensions, begin, disk_changed, indexed, install_recovered_extensions,
    is_extension_config, is_extension_config_ancestor, replay_buffered, snapshot_requested,
    start_scanner,
};
use vlie_lsp_session::workspace::files_changed;
use vlie_lsp_tests::state::closed_state;
use vlie_lsp_watch::session_watch::{
    DiskChanged, MAX_BUFFERED_EVENTS, ScannerSnapshotRequested, Watch,
};
use vlie_vfs::{ChangeKind, RawFileEvent};

/// REQ-9862: a batch the watcher or the scanner buffered while a folder
/// was removed carries the generation before the reload, so it never
/// reaches the new database; the same batch of the current generation
/// does.
#[tokio::test]
async fn a_batch_buffered_across_a_folder_removal_is_dropped() {
    let kept = tempfile::tempdir().unwrap();
    let removed = tempfile::tempdir().unwrap();
    let kept_root = kept.path().canonicalize().unwrap();
    let removed_root = removed.path().canonicalize().unwrap();
    let mut state = closed_state();
    state.roots = vec![kept_root.clone(), removed_root.clone()];
    let stale = state.workspace.watch.generation();

    // The folder goes, and the reload starts the next generation.
    state.roots.retain(|root| *root != removed_root);
    state.reload();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &kept_root,
    );
    assert_ne!(state.workspace.watch.generation(), stale);

    let source = removed_root.join("Gone.java");
    std::fs::write(&source, "class Gone {}").unwrap();
    let batch = |generation| DiskChanged {
        generation,
        events: vec![RawFileEvent {
            path: source.clone(),
            kind: ChangeKind::Created,
        }],
    };
    let before = state.workspace.internal_changes;
    disk_changed(&mut state, batch(stale));
    assert_eq!(state.workspace.internal_changes, before);
    assert!(state.workspace.vfs.lookup(&source).is_none());

    let kept_source = kept_root.join("Kept.java");
    std::fs::write(&kept_source, "class Kept {}").unwrap();
    let current = state.workspace.watch.generation();
    disk_changed(
        &mut state,
        DiskChanged {
            generation: current,
            events: vec![RawFileEvent {
                path: kept_source.clone(),
                kind: ChangeKind::Created,
            }],
        },
    );
    // The arrival is taken, and waits for the membership discovery to
    // place it.
    assert_eq!(state.workspace.internal_changes, before + 1);
    assert!(state.workspace.vfs.lookup(&kept_source).is_some());
}

/// REQ-8633: indexing starts the server's own watcher before it walks
/// the folders, and a batch of the current generation that arrives while
/// the scan is in flight waits instead of applying, while one of an
/// earlier generation is still dropped.
#[tokio::test]
async fn the_watcher_starts_before_the_walk_and_its_batches_wait() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut state = closed_state();
    state.roots = vec![root.clone()];
    assert!(!state.workspace.watch.native_running());
    begin(&mut state);
    assert!(
        state.workspace.watch.native_running(),
        "the watcher runs before any walk"
    );
    assert!(
        !state.workspace.watch.scanner_running(),
        "the scanner waits for the scan"
    );

    let stale = state.workspace.watch.generation();
    state.workspace.watch.invalidate();
    state.workspace.scanning_sources = true;
    let source = root.join("Late.java");
    std::fs::write(&source, "class Late {}").unwrap();
    let batch = |generation| DiskChanged {
        generation,
        events: vec![RawFileEvent {
            path: source.clone(),
            kind: ChangeKind::Created,
        }],
    };
    disk_changed(&mut state, batch(stale));
    assert_eq!(state.workspace.watch.buffered_len(), 0);
    let current = state.workspace.watch.generation();
    disk_changed(&mut state, batch(current));
    assert_eq!(state.workspace.watch.buffered_len(), 1);
    assert!(state.workspace.vfs.lookup(&source).is_none());
}

#[test]
fn buffered_changes_coalesce_across_reports_and_reset_on_discard() {
    let mut watch = Watch::default();
    let root = PathBuf::from("/w");
    let java = root.join("A.java");
    let kotlin = root.join("B.kt");
    let event = |path: &Path, kind| RawFileEvent {
        path: path.to_path_buf(),
        kind,
    };

    watch.buffer(vec![event(&java, ChangeKind::Created)]);
    watch.buffer(vec![event(&kotlin, ChangeKind::Modified)]);
    watch.buffer(vec![
        event(&java, ChangeKind::Modified),
        event(&kotlin, ChangeKind::Deleted),
        event(&kotlin, ChangeKind::Created),
    ]);
    let events = watch.take_buffered().0;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].path, java);
    assert_eq!(events[0].kind, ChangeKind::Created);
    assert_eq!(events[1].path, kotlin);
    assert_eq!(events[1].kind, ChangeKind::Created);
    assert_eq!(watch.buffered_len(), 0);

    watch.buffer(vec![event(&java, ChangeKind::Created)]);
    watch.discard_buffered();
    watch.buffer(vec![event(&java, ChangeKind::Modified)]);
    let events = watch.take_buffered().0;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].path, java);
    assert_eq!(events[0].kind, ChangeKind::Modified);
}

/// A buffer past its bound records full coverage loss.
#[test]
fn watch_coverage_full_buffer_preserves_loss() {
    let mut watch = Watch::default();
    let events: Vec<_> = (0..=MAX_BUFFERED_EVENTS)
        .map(|i| RawFileEvent {
            path: PathBuf::from(format!("/w/a/F{i}.java")),
            kind: ChangeKind::Created,
        })
        .collect();
    watch.buffer(events);
    assert!(watch.buffered_loss());
    assert_eq!(watch.buffered_len(), 0);
    watch.buffer(vec![RawFileEvent {
        path: PathBuf::from("/w/a/Later.kt"),
        kind: ChangeKind::Created,
    }]);
    assert!(watch.buffered_loss());
    assert_eq!(watch.buffered_len(), 0);
}

/// Loss while indexing rereads an external project configuration and
/// baseline even when no path from outside the root survived the buffer.
#[tokio::test]
async fn watch_coverage_overflow_rereads_external_configuration() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("app");
    std::fs::create_dir(&root).unwrap();
    let config = base.path().join(".vlie.toml");
    let baseline = base.path().join("baseline.jsonl");
    std::fs::write(&config, "[lint]\nbaseline = \"baseline.jsonl\"\n").unwrap();
    std::fs::write(
        &baseline,
        "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"old\"}\n",
    )
    .unwrap();
    let mut state = closed_state();
    state.roots = vec![root];
    assert!(state.reload_project_configs(|_| true));
    let handle = state.workspace.db.diagnostics_configs()[0].1;
    assert!(
        handle
            .baseline(&state.workspace.db)
            .unwrap()
            .as_ref()
            .clone()
            .suppress(Path::new("A.java"), "J08001", "old")
    );
    std::fs::write(
        &baseline,
        "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"new\"}\n",
    )
    .unwrap();
    state.workspace.watch.record_loss();
    replay_buffered(&mut state);
    assert!(
        handle
            .baseline(&state.workspace.db)
            .unwrap()
            .as_ref()
            .clone()
            .suppress(Path::new("A.java"), "J08001", "new")
    );
    assert!(!state.workspace.watch.buffered_loss());
    assert_eq!(state.workspace.staleness.started(), 1);
    assert_eq!(
        state
            .workspace
            .jobs
            .started("extension configuration recovery"),
        1
    );
    assert_eq!(state.workspace.jobs.started("rescan"), 1);
}

/// Both file and ancestor notifications can use a symlink spelling of
/// an external import while discovery records its canonical native path.
#[cfg(unix)]
#[tokio::test]
async fn watch_coverage_import_notifications_follow_symlink_aliases() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("app");
    let real = base.path().join("real");
    let alias = base.path().join("alias");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    std::fs::write(
        root.join("lombok.config"),
        "import ../real/new/lombok.properties\n",
    )
    .unwrap();
    let mut state = closed_state();
    state.roots = vec![root];
    state.reload_project_configs(|_| true);
    // Even before watching starts, the database owns canonical imports.
    let imported = alias.join("new/lombok.properties");
    assert!(is_extension_config(&state, &imported));
    assert!(is_extension_config_ancestor(&state, &alias.join("new")));
    begin(&mut state);
    assert!(is_extension_config(&state, &imported));
    assert!(is_extension_config_ancestor(&state, &alias.join("new")));
    assert!(!is_extension_config_ancestor(&state, &alias.join("news")));
    {
        let config = state.workspace.watch.configuration();
        assert!(config.covers_native_event(&state.roots, &imported));
        assert!(config.covers_native_event(&state.roots, &alias.join("new")));
        assert!(!config.covers_native_event(&state.roots, &alias.join("news")));
    }
    std::fs::create_dir(real.join("new")).unwrap();
    files_changed(&mut state, [(alias.join("new"), ChangeKind::Created)]);
    std::fs::write(&imported, "lombok.addLombokGeneratedAnnotation = true\n").unwrap();
    files_changed(&mut state, [(imported.clone(), ChangeKind::Created)]);
    let input = state.workspace.db.extension_config_files().unwrap();
    assert_eq!(input.imported(&state.workspace.db).len(), 1);
    std::fs::remove_file(&imported).unwrap();
    files_changed(&mut state, [(imported, ChangeKind::Deleted)]);
    assert!(input.imported(&state.workspace.db).is_empty());
}

/// A recovery read from disk may still be in flight when project
/// settings load a fresh extension configuration with the same names.
#[tokio::test]
async fn watch_coverage_project_configuration_supersedes_recovery() {
    let root = tempfile::tempdir().unwrap();
    let settings = root.path().join(".vlie.toml");
    let lombok = root.path().join("lombok.config");
    std::fs::write(&settings, "[analysis]\nmemo_scale = 1\n").unwrap();
    std::fs::write(&lombok, "lombok.addLombokGeneratedAnnotation = false\n").unwrap();
    let mut state = closed_state();
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));
    let names = vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db);
    let result = RecoveredExtensions::read(
        root.path(),
        state.workspace.watch.generation(),
        state.workspace.watch.extension_revision(),
        names,
    );
    std::fs::write(&settings, "[analysis]\nmemo_scale = 2\n").unwrap();
    let latest = "lombok.addLombokGeneratedAnnotation = true\n";
    std::fs::write(&lombok, latest).unwrap();
    assert!(state.reload_project_configs(|_| true));
    assert_eq!(result.generation(), state.workspace.watch.generation());
    assert_eq!(
        *result.names(),
        vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db)
    );
    let input = state.workspace.db.extension_config_files().unwrap();
    assert_eq!(input.files(&state.workspace.db)[0].text.as_ref(), latest);
    install_recovered_extensions(&mut state, Some(result));
    assert_eq!(input.files(&state.workspace.db)[0].text.as_ref(), latest);
}

/// An absent imported file stays covered as its parent is created and
/// as the file itself is created, deleted, and recreated.
#[tokio::test]
async fn watch_coverage_missing_external_import_tracks_ancestor() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path().canonicalize().unwrap();
    let root = base.join("app");
    std::fs::create_dir(&root).unwrap();
    let outside = base.join("shared");
    let imported = outside.join("config/lombok.properties");
    std::fs::write(
        root.join("lombok.config"),
        "import ../shared/config/lombok.properties\n",
    )
    .unwrap();
    let mut state = closed_state();
    state.roots = vec![root];
    state.reload_project_configs(|_| true);
    begin(&mut state);
    assert!(is_extension_config(&state, &imported));
    assert!(
        vlie_lsp_watch::extension_config_watchers(
            &state.roots,
            false,
            &state.workspace.watch.configuration()
        )
        .iter()
        .any(|pattern| pattern.to_string().contains("shared"))
    );
    assert!(
        state
            .workspace
            .watch
            .native_targets()
            .unwrap()
            .files
            .contains(&outside)
    );
    std::fs::create_dir_all(imported.parent().unwrap()).unwrap();
    files_changed(&mut state, [(outside, ChangeKind::Created)]);
    assert!(
        state
            .workspace
            .watch
            .native_targets()
            .unwrap()
            .files
            .contains(&imported)
    );
    std::fs::write(&imported, "lombok.addLombokGeneratedAnnotation = true\n").unwrap();
    files_changed(&mut state, [(imported.clone(), ChangeKind::Created)]);
    let input = state.workspace.db.extension_config_files().unwrap();
    assert_eq!(input.imported(&state.workspace.db).len(), 1);
    std::fs::remove_file(&imported).unwrap();
    files_changed(&mut state, [(imported.clone(), ChangeKind::Deleted)]);
    assert!(input.imported(&state.workspace.db).is_empty());
    assert!(is_extension_config(&state, &imported));
}

/// REQ-1497: an extension an in-project directory adds names its own
/// configuration file, which the watchers started before indexing loaded
/// the extension don't cover until indexing ends, and then they do,
/// without restarting.
#[tokio::test]
async fn a_project_extensions_config_name_is_covered_once_indexing_loads_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let extension = root.join(".vlie/extensions/own");
    std::fs::create_dir_all(&extension).unwrap();
    std::fs::write(
        extension.join("vlie-extension.toml"),
        "[extension]\nid = \"own\"\nversion = \"1.0.0\"\napi = \">=1.5, <2.0\"\nkinds = [\"plugin\"]\ndescription = \"own\"\n\n[plugin]\nentry = \"own.star\"\nconfig = [\"own.config\"]\n\n[enable]\nprocessor = \"own.Processor\"\n",
    )
    .unwrap();
    std::fs::write(
        extension.join("own.star"),
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
    )
    .unwrap();

    let mut state = closed_state();
    state.roots = vec![root.clone()];
    begin(&mut state);
    let own = root.join("own.config");
    assert!(
        state
            .workspace
            .watch
            .configuration()
            .covers(&root.join("lombok.config"))
    );
    assert!(!state.workspace.watch.configuration().covers(&own));
    let native = state.workspace.watch.native_running();
    assert!(native);

    let vlie_workspace_extensions::ExtensionReport { refused, skipped } =
        vlie_workspace_extensions::apply_extensions(
            &mut state.workspace.db,
            &vlie_sync_dispatch::Config::default(),
            &root,
            vlie_workspace_extensions::ExtensionTrust::Trusted,
        );
    assert!(skipped.is_empty());
    assert!(refused.is_empty(), "{refused:?}");
    indexed(&mut state);
    assert!(state.workspace.watch.configuration().covers(&own));
    assert!(
        state.workspace.watch.native_running(),
        "the watcher kept running"
    );
}

#[tokio::test]
async fn changing_user_trust_reloads_extensions_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(
        other.path().join(".vlie.toml"),
        "[lint.rules]\nJ50001 = \"hint\"\n",
    )
    .unwrap();
    let extension = root.join(".vlie/extensions/own");
    std::fs::create_dir_all(&extension).unwrap();
    std::fs::write(
        extension.join("vlie-extension.toml"),
        r#"[extension]
id = "own"
version = "1.0.0"
api = ">=1.5, <2.0"
kinds = ["plugin"]
[plugin]
entry = "main.star"
config = ["own.config"]
[enable]
always = true
"#,
    )
    .unwrap();
    std::fs::write(
        extension.join("main.star"),
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])",
    )
    .unwrap();
    let mut state = closed_state();
    state.set_trust_config_dir(Some(config.path().to_path_buf()));
    state.roots = vec![root.clone(), other.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));
    let diagnostics = state.workspace.db.diagnostics_configs().to_vec();
    assert_eq!(diagnostics.len(), 2);
    let has_config = |state: &ServerState| {
        state
            .workspace
            .watch
            .configuration()
            .covers(&root.join("own.config"))
    };
    assert!(!has_config(&state));
    vlie_sync_dispatch::trust_workspace_in(&root, Some(config.path())).unwrap();
    // A configuration event wins the race with the trust monitor.
    let config_path = root.join(".vlie.toml");
    std::fs::write(&config_path, "").unwrap();
    files_changed(&mut state, [(config_path, vlie_vfs::ChangeKind::Created)]);
    assert!(has_config(&state));
    assert!(!state.refresh_extension_trust());
    assert!(
        state.workspace.db.diagnostics_configs() == diagnostics.as_slice(),
        "grant preserves the per-folder diagnostic inputs"
    );
    vlie_sync_dispatch::revoke_workspace_in(&root, Some(config.path())).unwrap();
    assert!(state.refresh_extension_trust());
    assert!(!has_config(&state));
    assert!(
        state.workspace.db.diagnostics_configs() == diagnostics.as_slice(),
        "revocation preserves the per-folder diagnostic inputs"
    );
}

#[tokio::test]
async fn trust_monitor_resumes_when_indexing_leaves_the_previous_database() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let mut state = closed_state();
    state.set_trust_config_dir(Some(config.path().to_path_buf()));
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));
    indexed(&mut state);
    assert!(state.workspace.watch.trust_monitor_running());

    // Indexing stops the old monitor. An unsuccessful scan keeps the
    // installed inputs and restarts the scanner and monitor.
    begin(&mut state);
    assert!(!state.workspace.watch.trust_monitor_running());
    start_scanner(&mut state);
    assert!(state.workspace.watch.trust_monitor_running());
}

/// Changing `[lint.groups]` in a watched `.vlie.toml` re-resolves through
/// `reload_project_configs` and the per-folder `DiagnosticsConfig` input
/// without a restart.
#[tokio::test]
async fn lint_groups_change_reloads_per_folder_diagnostics_config() {
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let root = tempfile::tempdir().unwrap();
    let config_path = root.path().join(".vlie.toml");
    std::fs::write(&config_path, "[lint.groups]\nunused = \"warning\"\n").unwrap();

    let mut state = closed_state();
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));

    let resolve = |state: &ServerState, kind: DiagnosticKind| {
        let config = state.workspace.db.diagnostics_configs()[0].1;
        config.resolve_severity(&state.workspace.db, kind, kind.default_severity())
    };
    assert_eq!(
        resolve(&state, DiagnosticKind::UnusedImport),
        Some(Severity::Warning)
    );
    assert_eq!(
        resolve(&state, DiagnosticKind::KUnusedImport),
        Some(Severity::Warning)
    );

    std::fs::write(
        &config_path,
        "[lint.groups]\nunused = \"off\"\n\"java/unused\" = \"error\"\n",
    )
    .unwrap();
    files_changed(
        &mut state,
        [(config_path.clone(), vlie_vfs::ChangeKind::Modified)],
    );

    assert_eq!(
        resolve(&state, DiagnosticKind::UnusedImport),
        Some(Severity::Error)
    );
    assert_eq!(resolve(&state, DiagnosticKind::KUnusedImport), None);

    // An unknown group name records a one-time notice and clears it once fixed.
    let group_key = format!(
        "config-lint-groups:{}",
        vlie_vfs::Vfs::canonical_path(&config_path).display()
    );
    assert!(state.window.shown(&group_key).is_none());
    std::fs::write(&config_path, "[lint.groups]\nperfomance = \"warning\"\n").unwrap();
    files_changed(
        &mut state,
        [(config_path.clone(), vlie_vfs::ChangeKind::Modified)],
    );
    assert!(
        state.window.shown(&group_key).is_some(),
        "expected unknown-group notice to be recorded"
    );
    std::fs::write(&config_path, "[lint.groups]\nperformance = \"warning\"\n").unwrap();
    files_changed(&mut state, [(config_path, vlie_vfs::ChangeKind::Modified)]);
    assert!(
        state.window.shown(&group_key).is_none(),
        "expected unknown-group notice to clear once fixed"
    );
}

/// A scanner of an earlier generation gets no snapshot, so it stops.
#[test]
fn a_stale_scanner_gets_no_snapshot() {
    let mut state = closed_state();
    let stale = state.workspace.watch.generation();
    state.workspace.watch.invalidate();
    let (reply, answer) = std::sync::mpsc::sync_channel(1);
    snapshot_requested(
        &state,
        ScannerSnapshotRequested {
            generation: stale,
            reply,
        },
    );
    assert!(answer.recv().is_err());
    let (reply, answer) = std::sync::mpsc::sync_channel(1);
    let generation = state.workspace.watch.generation();
    snapshot_requested(&state, ScannerSnapshotRequested { generation, reply });
    assert!(answer.recv().is_ok());
}
