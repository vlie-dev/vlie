// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::Path;
use std::time::Duration;

use crate::support::state::closed_state;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::watch::{
    RecoveredExtensions, begin, disk_changed, indexed, install_recovered_extensions,
    is_extension_config, is_extension_config_ancestor, replay_buffered, start_scanner,
};
use vlie_lsp_session::workspace::files_changed;
use vlie_lsp_watch::session_watch::{DiskChanged, TrustCheck};
use vlie_lsp_watch::{InputWatch, NativeTargets};
use vlie_test_mocks::lsp::Wire;
use vlie_vfs::{ChangeKind, Debouncer, RawFileEvent, ScanTrigger};

/// A server whose main loop passes the events `E` of its watch to the test.
fn reporting_state<E: Send + 'static>() -> (ServerState, UnboundedReceiver<E>, Wire) {
    let (sender, events) = unbounded_channel();
    let mut router = async_lsp::router::Router::new(());
    router.event::<E>(move |(), event| {
        let _ = sender.send(event);
        ControlFlow::Continue(())
    });
    let (client, wire) = Wire::capture_with(router);
    (ServerState::new(client), events, wire)
}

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
    let (mut state, mut reports, _wire) = reporting_state::<DiskChanged>();
    state.roots = vec![root.clone()];
    let short = Duration::from_millis(1);
    let trigger = ScanTrigger::new();
    let watch = &mut state.workspace.watch;
    watch.set_debouncer(Debouncer::new(short, 0, short, short));
    watch.set_trigger(trigger.clone());
    begin(&mut state);
    assert!(!trigger.scan_now(), "the scanner waits for the scan");
    let seen = root.join("Seen.java");
    std::fs::write(&seen, "class Seen {}").unwrap();
    let watching = async {
        while let Some(report) = reports.recv().await {
            if report.events.iter().any(|event| event.path == seen) {
                return;
            }
        }
        panic!("the main loop ended");
    };
    tokio::time::timeout(Duration::from_secs(30), watching)
        .await
        .expect("the watcher runs before any walk");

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
    assert!(state.workspace.watch.take_buffered().0.is_empty());
    let current = state.workspace.watch.generation();
    disk_changed(&mut state, batch(current));
    assert!(state.workspace.vfs.lookup(&source).is_none());
    let (waiting, lost) = state.workspace.watch.take_buffered();
    assert!(!lost);
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].path, source);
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
    assert!(!state.workspace.watch.take_buffered().1);
    assert_eq!(state.workspace.staleness.started(), 1);
    assert_eq!(
        crate::support::state::jobs_started(&state, "extension configuration recovery"),
        1
    );
    assert_eq!(crate::support::state::jobs_started(&state, "rescan"), 1);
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
        assert!(config.covers_native_event(&state.roots, &imported, ChangeKind::Modified));
        assert!(config.covers_native_event(&state.roots, &alias.join("new"), ChangeKind::Created));
        assert!(!config.covers_native_event(
            &state.roots,
            &alias.join("news"),
            ChangeKind::Created
        ));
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
    let targets = |state: &ServerState| {
        let config = state.workspace.watch.configuration();
        NativeTargets::of(&state.roots, &config, &InputWatch::default()).files
    };
    assert!(targets(&state).contains(&outside));
    std::fs::create_dir_all(imported.parent().unwrap()).unwrap();
    files_changed(&mut state, [(outside, ChangeKind::Created)]);
    assert!(targets(&state).contains(&imported));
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
        concat!(
            "[extension]\nid = \"own\"\nversion = \"1.0.0\"\napi = \">=1.5, <2.0\"\n",
            "kinds = [\"plugin\"]\ndescription = \"own\"\n\n[plugin]\nentry = \"own.star\"\n",
            "config = [\"own.config\"]\n\n[enable]\nprocessor = \"own.Processor\"\n",
        ),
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
    let generation = state.workspace.watch.generation();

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
    assert_eq!(
        state.workspace.watch.generation(),
        generation,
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

/// Changing user trust while the workspace is idle is noticed by the monitor
/// of the installed database, which pauses while indexing replaces it.
#[tokio::test(start_paused = true)]
async fn trust_monitor_resumes_when_indexing_leaves_the_previous_database() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let (mut state, mut checks, _wire) = reporting_state::<TrustCheck>();
    state.set_trust_config_dir(Some(config.path().to_path_buf()));
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));
    vlie_sync_dispatch::trust_workspace_in(root.path(), Some(config.path())).unwrap();
    begin(&mut state);
    indexed(&mut state);
    let check = checks.recv().await.unwrap();
    assert_eq!(check.generation, state.workspace.watch.generation());

    // Indexing stops the old monitor. An unsuccessful scan keeps the
    // installed inputs and restarts the scanner and monitor.
    begin(&mut state);
    let pause = Duration::from_secs(3);
    tokio::time::sleep(pause).await;
    while checks.try_recv().is_ok() {}
    tokio::time::sleep(pause).await;
    assert!(checks.try_recv().is_err(), "indexing paused the monitor");
    start_scanner(&mut state);
    let check = checks.recv().await.unwrap();
    assert_eq!(check.generation, state.workspace.watch.generation());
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

fn first_indent_width(state: &ServerState, file: &Path) -> usize {
    usize::from(
        state.workspace.project_configs[0]
            .1
            .format
            .resolve(vlie_core::Language::Java, file, Default::default())
            .indent_width,
    )
}

/// A `client/registerCapability` reply arriving after a reload superseded its
/// coverage revision is unregistered before the current revision registers.
#[tokio::test]
async fn registration_reply_after_reload_unregisters_stale_watchers_and_recovers_coverage() {
    use serde_json::json;
    use vlie_lsp_session::watch::registration_finished;
    use vlie_lsp_watch::session_watch::WatchReply;

    let base = tempfile::tempdir().unwrap();
    let (first_dir, second_dir) = (base.path().join("first"), base.path().join("second"));
    std::fs::create_dir(&first_dir).unwrap();
    std::fs::create_dir(&second_dir).unwrap();
    let (first, second) = (
        first_dir.canonicalize().unwrap(),
        second_dir.canonicalize().unwrap(),
    );
    let config_path = base.path().join(".vlie.toml");
    std::fs::write(&config_path, "[format]\nindent_width = 2\n").unwrap();

    let (mut state, mut replies, mut wire) = reporting_state::<WatchReply>();
    state
        .client
        .filter()
        .set_client(json!({"workspace": {"didChangeWatchedFiles": {
            "dynamicRegistration": true, "relativePatternSupport": true,
        }}}));
    state.roots = vec![first.clone()];
    assert!(state.reload_project_configs(|_| true));
    begin(&mut state);
    let first_reg = wire
        .until(|m| m["method"] == "client/registerCapability")
        .await;
    assert_eq!(
        first_reg["params"]["registrations"][0]["id"],
        "vlie:watched-files"
    );

    // Reload with a second root before the client answers the first registration.
    state.roots = vec![first.clone(), second];
    assert!(state.reload_project_configs(|_| true));
    begin(&mut state);
    wire.send(json!({"jsonrpc": "2.0", "id": first_reg["id"], "result": null}))
        .await;
    let stale = replies.recv().await.unwrap();
    registration_finished(&mut state, stale);

    let unreg = wire
        .until(|m| m["method"] == "client/unregisterCapability")
        .await;
    assert_eq!(
        unreg["params"]["unregisterations"][0]["id"],
        "vlie:watched-files"
    );
    wire.send(json!({"jsonrpc": "2.0", "id": unreg["id"], "result": null}))
        .await;
    let removed = replies.recv().await.unwrap();
    registration_finished(&mut state, removed);

    let second_reg = wire
        .until(|m| m["method"] == "client/registerCapability")
        .await;
    let watchers =
        second_reg["params"]["registrations"][0]["registerOptions"]["watchers"].to_string();
    assert!(watchers.contains("first") && watchers.contains("second"));
    std::fs::write(&config_path, "[format]\nindent_width = 6\n").unwrap();
    let staleness_before = state.workspace.staleness.started();
    wire.send(json!({"jsonrpc": "2.0", "id": second_reg["id"], "result": null}))
        .await;
    let confirmed = replies.recv().await.unwrap();
    registration_finished(&mut state, confirmed);

    assert_eq!(first_indent_width(&state, &first.join("A.java")), 6);
    assert_eq!(state.workspace.staleness.started(), staleness_before + 1);
}

/// Buffer overflow during indexing and root-rescan loss events while idle both
/// recover external project configs, extension configs, and external build inputs.
#[tokio::test]
async fn overflow_and_event_loss_recover_external_configs_and_external_build_inputs() {
    use std::sync::Arc;
    use vlie_lsp_session::watch::{buffer_changes, watch_inputs};

    let base = tempfile::tempdir().unwrap();
    let base_path = base.path().canonicalize().unwrap();
    let (root, shared) = (base_path.join("app"), base_path.join("shared"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&shared).unwrap();
    let (ext_config, ext_build) = (base_path.join(".vlie.toml"), shared.join("common.gradle"));
    std::fs::write(&ext_config, "[format]\nindent_width = 2\n").unwrap();
    std::fs::write(&ext_build, "ext.v = 1\n").unwrap();
    std::fs::write(
        shared.join("lombok.properties"),
        "lombok.log.fieldName = LOG\n",
    )
    .unwrap();
    std::fs::write(
        root.join("build.gradle"),
        "apply from: '../shared/common.gradle'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("lombok.config"),
        "import ../shared/lombok.properties\n",
    )
    .unwrap();

    let mut state = closed_state();
    state.roots = vec![root.clone()];
    assert!(state.reload_project_configs(|_| true));
    begin(&mut state);
    let inputs = Arc::new(vlie_sync_dispatch::check_model(&root, None).1);
    assert!(watch_inputs(&mut state, vec![inputs.clone()]));
    let targets = NativeTargets::of(
        &state.roots,
        &state.workspace.watch.configuration(),
        &InputWatch::of(&state.roots, &[inputs]),
    );
    assert!(targets.files.contains(&ext_build));

    state.workspace.scanning_sources = true;
    let burst: Vec<_> = (0..65_538)
        .map(|i| RawFileEvent {
            path: root.join(format!("B{i}.java")),
            kind: ChangeKind::Modified,
        })
        .collect();
    buffer_changes(&mut state, burst);
    std::fs::write(&ext_config, "[format]\nindent_width = 8\n").unwrap();
    std::fs::write(&ext_build, "ext.v = 2\n").unwrap();
    state.workspace.scanning_sources = false;
    replay_buffered(&mut state);

    let probe = root.join("A.java");
    assert_eq!(first_indent_width(&state, &probe), 8);
    assert_eq!(state.workspace.staleness.started(), 1);
    let ext_jobs = crate::support::state::jobs_started(&state, "extension configuration recovery");
    assert_eq!(ext_jobs, 1);
    assert_eq!(crate::support::state::jobs_started(&state, "rescan"), 1);

    std::fs::write(&ext_config, "[format]\nindent_width = 4\n").unwrap();
    let generation = state.workspace.watch.generation();
    let events = vec![RawFileEvent {
        path: root,
        kind: ChangeKind::Created,
    }];
    disk_changed(&mut state, DiskChanged { generation, events });
    assert_eq!(first_indent_width(&state, &probe), 4);
    assert_eq!(state.workspace.staleness.started(), 2);
}

/// Disconnecting the watching editor connection from a shared multi-connection
/// workspace rehomes watch registration onto a surviving peer connection.
#[tokio::test]
async fn watch_ownership_hands_off_when_watching_connection_disconnects() {
    use crate::support::wire::ServeWire as _;
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};
    use std::sync::Arc;
    use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
    use vlie_lsp_session::session::{SessionEndpoint, WorkspaceActor};

    enum HasSource {}
    impl Request for HasSource {
        type Params = Value;
        type Result = (usize, bool);
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/hasHandoffFile");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let handoff = root.join("Handoff.java");
    let actor = WorkspaceActor::new().unwrap();
    let connect = |actor: Arc<WorkspaceActor>, target: std::path::PathBuf| {
        let pool = vlie_analysis::Jobs::pool(2);
        let scheduler = vlie_lsp_scheduling::priority::scheduler(pool).unwrap();
        Wire::with_server(move |server_io| async move {
            let (read, write) = tokio::io::split(server_io);
            let _ = vlie_lsp_session::serve_scheduled(
                futures::io::BufReader::new(read.compat()),
                write.compat_write(),
                &scheduler,
                move |router| {
                    router.request::<HasSource, _>(move |state, _| {
                        let vfs = &state.workspace.vfs;
                        let loaded = vfs
                            .lookup(&target)
                            .is_some_and(|id| state.workspace.db.lookup_file(id).is_some());
                        std::future::ready(Ok((state.workspace.clients.len(), loaded)))
                    });
                },
                move |state, _| {
                    state.set_workspace_cache_dir(crate::workspace_cache_dir());
                    let endpoint = SessionEndpoint::new(|_, _, _| Ok(()));
                    endpoint.set_actor(actor);
                    endpoint.attach(state);
                },
            )
            .await;
        })
    };
    let init_params = json!({
        "processId": null, "rootUri": vlie_lsp_session::uri::from_path(&root).0,
        "trace": "messages", "capabilities": {"workspace": {"didChangeWatchedFiles": {
            "dynamicRegistration": true, "relativePatternSupport": true,
        }}},
    });
    let is_watch_reg = |m: &Value| {
        m["method"] == "client/registerCapability"
            && m["params"]["registrations"][0]["id"] == "vlie:watched-files"
    };
    let is_indexed = |m: &Value| {
        m["method"] == "$/logTrace"
            && m["params"]["message"]
                .as_str()
                .is_some_and(|t| t.starts_with("indexed "))
    };
    let mut first = connect(actor.clone(), handoff.clone());
    first.initialize_with(init_params.clone()).await;
    let first_reg = first.until(is_watch_reg).await;
    first
        .send(json!({"jsonrpc": "2.0", "id": first_reg["id"], "result": null}))
        .await;
    first.until(is_indexed).await;

    let mut second = connect(actor, handoff.clone());
    second.initialize_with(init_params).await;
    second
        .send_request(1, "test/hasHandoffFile", Value::Null)
        .await;
    assert_eq!(second.response(1).await["result"], json!([2, false]));
    assert!(
        !second
            .seen()
            .iter()
            .any(|m| m["method"] == "client/registerCapability")
    );

    drop(first);
    let second_reg = second.until(is_watch_reg).await;
    second
        .send(json!({"jsonrpc": "2.0", "id": second_reg["id"], "result": null}))
        .await;
    second.until(is_indexed).await;

    std::fs::write(&handoff, "class Handoff {}\n").unwrap();
    let uri = vlie_lsp_session::uri::from_path(&handoff).0;
    let changes = json!({"changes": [{"uri": uri, "type": 1}]});
    second
        .notify("workspace/didChangeWatchedFiles", changes)
        .await;
    second
        .send_request(2, "test/hasHandoffFile", Value::Null)
        .await;
    assert_eq!(second.response(2).await["result"], json!([1, true]));
}
