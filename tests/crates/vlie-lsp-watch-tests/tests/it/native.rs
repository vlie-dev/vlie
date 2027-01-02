// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The server's own watcher: when it runs, what it covers, and how it
//! follows the configuration and the build, isolated behind [`MockWatchRuntime`].

use vlie_lsp_watch::ConfigWatch;
use vlie_lsp_watch::session_watch::{DiskChanged, Watch, classify_events};
use vlie_vfs::{ChangeKind, RawFileEvent, ScanTrigger};

use crate::support::{
    Editor, Event, Project, declaring, extensions, mock_watch, names, paths, project,
};

/// Start `watch` over the folder of `project` for connection 1.
fn start(watch: &mut Watch, project: &Project, editor: &Editor, config: ConfigWatch) {
    watch.start_coverage(1, &editor.client, &project.roots(), config);
}

/// REQ-8633: the watcher runs before anything walks the folders, and its
/// reports carry the generation it was started under.
#[tokio::test]
async fn the_watcher_reports_before_the_scanner_starts() {
    let project = project();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    let trigger = ScanTrigger::new();
    watch.set_trigger(trigger.clone());
    watch.invalidate();
    assert!(!watch.has_coverage());
    start(&mut watch, &project, &editor, ConfigWatch::default());
    assert!(watch.has_coverage());
    assert!(runtime.is_native_active());
    assert!(!runtime.is_scanner_active());

    let source = project.root.join("A.java");
    assert!(runtime.emit_native(&source, ChangeKind::Created));
    let Event::Disk(DiskChanged { generation, events }) = editor.event().await else {
        panic!("only the watcher runs");
    };
    assert_eq!(generation, watch.generation());
    assert_eq!(events[0].path, source);
    assert!(!trigger.scan_now(), "the scanner waits for the scan");
    editor.sent_nothing().await;
}

/// The watcher passes on what can change a result and nothing else, including
/// `ChangeKind::Deleted` events on removed dot-named directories.
#[tokio::test]
async fn the_watcher_passes_on_covered_paths_only() {
    let project = project();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    let import = project.write("shared/lombok.properties", "");
    start(
        &mut watch,
        &project,
        &editor,
        extensions(&[], std::slice::from_ref(&import))
            .with_projects(&project.roots(), std::iter::empty()),
    );
    let ignored = [
        project.root.join("notes.txt"),
        project.root.join(".git/A.java"),
        project.base.join("shared/Beside.java"),
    ];
    for path in &ignored {
        assert!(!runtime.emit_native(path, ChangeKind::Created), "{path:?}");
    }
    assert!(runtime.emit_native(&import, ChangeKind::Modified));
    editor.reported(&import).await;

    // A removed dot-named directory inside the folder survives `Deleted`.
    let removed_dot_dir = project.root.join("com.example");
    assert!(!runtime.emit_native(&removed_dot_dir, ChangeKind::Modified));
    assert!(runtime.emit_native(&removed_dot_dir, ChangeKind::Deleted));
    let seen = editor.reported(&removed_dot_dir).await;
    assert_eq!(seen[0].kind, ChangeKind::Deleted);

    let last = project.root.join("Last.kt");
    assert!(runtime.emit_native(&last, ChangeKind::Created));
    let seen = editor.reported(&last).await;
    for path in &ignored {
        assert!(!paths(&seen).contains(path.as_path()), "{path:?}");
    }
}

/// An extension that indexing loads adds names to what the running watcher
/// passes on, without another generation (REQ-1497).
#[tokio::test]
async fn a_new_configuration_name_reaches_the_running_watcher() {
    let project = project();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    let config = || ConfigWatch::default().with_projects(&project.roots(), std::iter::empty());
    start(&mut watch, &project, &editor, config());
    let generation = watch.generation();
    let mut named = config();
    named.set_names(names(&["own.config"]));
    watch.refresh_config(&project.roots(), &editor.client, named);
    assert!(
        watch
            .configuration()
            .covers(&project.root.join("own.config"))
    );
    let own = project.root.join("own.config");
    assert!(runtime.emit_native(&own, ChangeKind::Created));
    editor.reported(&own).await;
    assert_eq!(watch.generation(), generation);
}

/// An import whose directory is missing is followed as its directories
/// arrive, by each refresh that finds more of them.
#[tokio::test]
async fn a_missing_import_is_followed_to_the_file_itself() {
    let project = project();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    let import = project.base.join("shared/conf/lombok.properties");
    let plan = || {
        extensions(&[], std::slice::from_ref(&import))
            .with_projects(&project.roots(), std::iter::empty())
    };
    start(&mut watch, &project, &editor, plan());
    let shared = project.base.join("shared");
    assert!(runtime.watched_files().contains(&shared));
    std::fs::create_dir_all(import.parent().unwrap()).unwrap();
    assert!(runtime.emit_native(&shared, ChangeKind::Created));
    editor.reported(&shared).await;
    watch.refresh_config(&project.roots(), &editor.client, plan());
    assert!(runtime.watched_files().contains(&import));
    assert!(runtime.emit_native(&import, ChangeKind::Created));
    editor.reported(&import).await;
}

/// REQ-1132: a file of any name that a build reads is reported from the
/// moment the inputs name it, outside the folders and inside.
#[tokio::test]
async fn declared_build_inputs_are_reported() {
    let project = project();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    start(&mut watch, &project, &editor, ConfigWatch::default());
    let outside = project.base.join("versions.list");
    let inside = project.root.join("local.list");
    let inputs = vec![declaring(&project.root, &[&outside, &inside])];
    let roots = project.roots();
    assert!(watch.watch_inputs(&roots, &editor.client, inputs.clone()));
    assert!(
        !watch.watch_inputs(&roots, &editor.client, inputs),
        "the same inputs cover the same places"
    );
    for path in [outside, inside] {
        assert!(runtime.emit_native(&path, ChangeKind::Modified), "{path:?}");
        editor.reported(&path).await;
    }
    assert!(watch.watch_inputs(&roots, &editor.client, Vec::new()));
}

/// A build outside the folders that is removed and put back is a new tree
/// under the same name, so the watcher has to reinstall its recursive watch.
#[tokio::test]
async fn a_replaced_external_build_is_watched_again() {
    let project = project();
    let roots = project.roots();
    project.write("app/settings.gradle", "includeBuild '../shared'\n");
    project.write("shared/settings.gradle", "");
    let shared = project.base.join("shared");
    let inputs = vec![declaring(&project.root, &[])];
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    start(&mut watch, &project, &editor, ConfigWatch::default());
    watch.watch_inputs(&roots, &editor.client, inputs.clone());
    let starts_before = runtime.native_start_count();
    assert!(runtime.watched_trees().contains(&shared));

    assert!(runtime.emit_native(&shared, ChangeKind::Deleted));
    assert!(runtime.emit_native(&shared, ChangeKind::Created));
    let mut replaced = false;
    while !replaced {
        let Event::Disk(changed) = editor.event().await else {
            panic!("only the watcher runs");
        };
        replaced = changed
            .events
            .iter()
            .any(|event| event.path == shared && event.kind == ChangeKind::Created);
        classify_events(&mut watch, &roots, changed).unwrap();
    }
    assert!(
        !watch.watch_inputs(&roots, &editor.client, inputs),
        "the places are the same"
    );
    assert_eq!(
        runtime.native_start_count(),
        starts_before + 1,
        "native watcher must reinstall after external tree replacement"
    );
    let script = shared.join("build.gradle");
    assert!(runtime.emit_native(&script, ChangeKind::Created));
    editor.reported(&script).await;
}

/// A new generation starts from what the disk and the plan hold then: a
/// folder that left is watched no more.
#[tokio::test]
async fn a_removed_folder_is_no_longer_watched() {
    let project = project();
    let other = project.base.join("other");
    std::fs::create_dir(&other).unwrap();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    watch.start_coverage(
        1,
        &editor.client,
        &[project.root.clone(), other.clone()],
        ConfigWatch::default(),
    );
    let before = other.join("Before.java");
    assert!(runtime.emit_native(&before, ChangeKind::Created));
    editor.reported(&before).await;
    watch.invalidate();
    start(&mut watch, &project, &editor, ConfigWatch::default());
    let gone = other.join("Gone.java");
    assert!(!runtime.emit_native(&gone, ChangeKind::Created));
    let kept = project.root.join("Kept.java");
    assert!(runtime.emit_native(&kept, ChangeKind::Created));
    let seen = editor.reported(&kept).await;
    assert!(!paths(&seen).contains(gone.as_path()), "{seen:?}");
}

/// While the same folders are indexed again, what their configuration led to
/// stays covered until it is read anew. Other folders start afresh.
#[tokio::test]
async fn reindexing_retains_the_configuration_of_the_same_folders() {
    let project = project();
    let editor = Editor::new();
    let (mut watch, _runtime) = mock_watch();
    let import = project.write("shared/lombok.properties", "");
    let config = extensions(&[], std::slice::from_ref(&import))
        .with_projects(&project.roots(), std::iter::empty());
    let inherited = config.project_watch_targets().clone();
    start(&mut watch, &project, &editor, config);

    watch.invalidate();
    start(&mut watch, &project, &editor, ConfigWatch::default());
    assert!(watch.configuration().covers(&import));
    assert_eq!(*watch.configuration().project_watch_targets(), inherited);

    watch.invalidate();
    let other = project.base.join("other");
    std::fs::create_dir(&other).unwrap();
    watch.start_coverage(1, &editor.client, &[other], ConfigWatch::default());
    assert!(!watch.configuration().covers(&import));
    assert!(watch.configuration().project_watch_targets().is_empty());
}

/// REQ-9822: a folder the watcher can't read is reported deterministically
/// through the runtime port, and the other folders are watched all the same.
#[tokio::test]
async fn a_folder_that_cannot_be_watched_is_logged() {
    let project = project();
    let locked = project.base.join("locked");
    std::fs::create_dir(&locked).unwrap();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    runtime.fail_watch_tree(&locked, "permission denied");
    watch.start_coverage(
        1,
        &editor.client,
        &[locked.clone(), project.root.clone()],
        ConfigWatch::default(),
    );
    let (severity, text) = editor.logged().await;
    assert_eq!(severity, 1, "{text}");
    assert!(text.contains(locked.to_str().unwrap()), "{text}");
    assert!(text.contains("permission denied"), "{text}");

    let source = project.root.join("A.java");
    assert!(runtime.emit_native(&source, ChangeKind::Created));
    editor.reported(&source).await;
}

/// Batcher and native-watcher startup failures are logged via `window/logMessage`
/// instead of panicking.
#[tokio::test]
async fn watcher_and_batcher_start_failures_are_logged() {
    let project = project();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    runtime.set_batcher_error(Some("batcher boom".to_owned()));
    start(&mut watch, &project, &editor, ConfigWatch::default());
    let (severity, text) = editor.logged().await;
    assert_eq!(severity, 1, "{text}");
    assert!(text.contains("batcher boom"), "{text}");
    assert!(!runtime.is_native_active());

    runtime.set_batcher_error(None);
    runtime.set_native_error(Some("native boom".to_owned()));
    start(&mut watch, &project, &editor, ConfigWatch::default());
    let (severity, text) = editor.logged().await;
    assert_eq!(severity, 1, "{text}");
    assert!(text.contains("native boom"), "{text}");
}

/// Without a started generation there is nothing to feed, so a change of the
/// plan is only remembered.
#[tokio::test]
async fn a_plan_changed_before_the_start_takes_effect_with_it() {
    let project = project();
    let roots = project.roots();
    let mut editor = Editor::new();
    let (mut watch, runtime) = mock_watch();
    let outside = project.base.join("versions.list");
    watch.refresh_config(&roots, &editor.client, extensions(&["own.config"], &[]));
    assert!(watch.watch_inputs(
        &roots,
        &editor.client,
        vec![declaring(&project.root, &[&outside])]
    ));
    assert!(!watch.has_coverage());
    assert!(!runtime.emit_native(&outside, ChangeKind::Modified));
    start(&mut watch, &project, &editor, ConfigWatch::default());
    let source = project.root.join("A.java");
    assert!(runtime.emit_native(&source, ChangeKind::Created));
    assert!(runtime.emit_native(&outside, ChangeKind::Modified));
    let seen: Vec<RawFileEvent> = editor.reported(&outside).await;
    assert!(paths(&seen).is_subset(&[outside.as_path(), &source].into()));
}
