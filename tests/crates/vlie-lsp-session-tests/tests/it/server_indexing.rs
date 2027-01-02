// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{DidOpenTextDocumentParams, TextDocumentItem};

use std::future::Future;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vlie_lsp_delivery::window::Progress;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::{router::Router, uri};
use vlie_lsp_workspace_indexing::{Classpath, Scan};
use vlie_lsp_workspace_indexing::{ClasspathResult, Scanned};
use vlie_salsa::AvailabilityLevel;
use vlie_vfs::Vfs;

fn open(state: &mut ServerState, path: &Path, text: &str) {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(path),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: text.to_owned(),
        },
    });
}

/// REQ-9865, REQ-9866: a cancelled or failed indexing scan clears
/// `building` and fails waiting `willRenameFiles` requests explicitly
/// instead of draining them against an empty database or hanging, and a
/// rename asked after it fails the same way.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_or_failed_scan_fails_waiting_renames_explicitly() {
    use tokio::sync::oneshot;
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

    type Answer = Result<Option<gen_lsp_types::WorkspaceEdit>, async_lsp::ResponseError>;

    /// Start a reload's indexing whose scan is cancelled, or panics when
    /// `panics`, with a rename waiting for it.
    struct Reindex {
        panics: bool,
        answer: oneshot::Sender<Answer>,
    }
    /// Ask a rename once the indexing ended, with whether it still builds.
    struct Rename(oneshot::Sender<(bool, Answer)>);

    fn rename(state: &mut ServerState) -> impl Future<Output = Answer> + use<> {
        vlie_lsp_session::executor::on_snapshot_to_completion::<
            gen_lsp_types::WillRenameFilesRequest,
            Option<gen_lsp_types::WorkspaceEdit>,
            _,
            _,
        >(state, |_| |_| None)
    }

    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp_session::transport::Session::new(|client| {
        let filter = client.filter().clone();
        let mut router = Router::new(ServerState::new(client), filter);
        vlie_lsp_session::executor::register(&mut router);
        vlie_lsp_session::executor::on_job::<Scanned>(&mut router, ServerState::scanned);
        router
            .event::<Reindex>(|state, Reindex { panics, answer }| {
                state.workspace.rebuilds.reloaded();
                let progress = Progress::unreported(state.client.clone());
                state.workspace.indexing = Some(progress.clone());
                let waiting = rename(state);
                tokio::spawn(async move {
                    let _ = answer.send(waiting.await);
                });
                let failed = progress.clone();
                vlie_lsp_session::executor::spawn_disk_job(
                    state,
                    "indexing",
                    move || {
                        assert!(!panics, "disk scan panic");
                        Scanned::Cancelled(progress)
                    },
                    move |message| Scanned::Failed {
                        progress: failed,
                        message,
                    },
                );
                ControlFlow::Continue(())
            })
            .event::<Rename>(|state, Rename(answer)| {
                let building = state.workspace.rebuilds.is_building();
                let later = rename(state);
                tokio::spawn(async move {
                    let _ = answer.send((building, later.await));
                });
                ControlFlow::Continue(())
            });
        router
    });
    let loop_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    let patience = std::time::Duration::from_secs(10);

    for (panics, code) in [
        (false, async_lsp::ErrorCode::REQUEST_FAILED),
        (true, async_lsp::ErrorCode::INTERNAL_ERROR),
    ] {
        let (answer, waited) = oneshot::channel();
        client.emit(Reindex { panics, answer }).unwrap();
        let waited = tokio::time::timeout(patience, waited)
            .await
            .expect("the waiting rename hung")
            .unwrap();
        let Err(error) = waited else {
            panic!("the waiting rename answered {waited:?} without an index");
        };
        assert_eq!(error.code, code, "{}", error.message);
        if panics {
            assert!(
                error.message.contains("disk scan panic"),
                "{}",
                error.message
            );
        }

        let (answer, later) = oneshot::channel();
        client.emit(Rename(answer)).unwrap();
        let (building, later) = tokio::time::timeout(patience, later)
            .await
            .expect("the later rename hung")
            .unwrap();
        assert!(!building, "the ended scan left the index building");
        let Err(error) = later else {
            panic!("a rename after the scan answered {later:?} without an index");
        };
        assert_eq!(error.code, code, "{}", error.message);
    }
    drop(client_io);
    let _ = loop_task.await;
}

/// REQ-8799, REQ-8800: a scan that read the workspace before a document
/// was saved and closed, and before another was deleted and closed,
/// lands with the saved text and without the deleted file, though it
/// read both as they were.
#[tokio::test]
async fn a_scan_read_before_a_close_lands_with_the_disk_the_close_saw() {
    let tmp = tempfile::tempdir().unwrap();
    let saved = tmp.path().join("Saved.java");
    let deleted = tmp.path().join("Deleted.java");
    std::fs::write(&saved, "class Saved { int old; }\n").unwrap();
    std::fs::write(&deleted, "class Deleted {}\n").unwrap();

    let mut state = crate::support::state::closed_state();
    state.roots = vec![tmp.path().to_path_buf()];
    open(&mut state, &saved, "class Saved { int edited; }\n");
    open(&mut state, &deleted, "class Deleted {}\n");

    // The scan reads the workspace, and is held before it lands.
    let progress = Progress::unreported(state.client.clone());
    state.workspace.indexing = Some(progress.clone());
    state.workspace.scanning_sources = true;
    let reader = state.workspace.vfs.disk_reader();
    let scan = vlie_workspace::scan_workspace(tmp.path(), &reader);

    let saved_text = "class Saved { int saved; }\n";
    std::fs::write(&saved, saved_text).unwrap();
    state.did_close(close_params(&saved));
    std::fs::remove_file(&deleted).unwrap();
    state.did_close(close_params(&deleted));

    state.scanned(Scanned::Done(Scan {
        fingerprints: Vec::new(),
        progress,
        files: 2,
        started: std::time::Instant::now(),
        roots: state.roots.clone(),
        scans: vec![(
            tmp.path().to_path_buf(),
            vlie_lsp_workspace_indexing::FolderScan::Plain(Box::new(scan)),
        )],
        stores: vec![None],
    }));

    let saved_file = state.workspace.vfs.lookup(&saved).unwrap();
    assert_eq!(state.workspace.vfs.content(saved_file).as_ref(), saved_text);
    let source = state.workspace.db.lookup_file(saved_file).unwrap();
    assert_eq!(source.content(&state.workspace.db).as_ref(), saved_text);

    let deleted_file = state.workspace.vfs.lookup(&deleted).unwrap();
    assert!(state.workspace.vfs.is_deleted(deleted_file));
    assert!(state.workspace.db.lookup_file(deleted_file).is_none());
    let listed = vlie_salsa::Db::workspace(&state.workspace.db)
        .unwrap()
        .files(&state.workspace.db);
    assert!(listed.contains(&saved_file));
    assert!(!listed.contains(&deleted_file));
    assert!(state.workspace.synced_while_indexing.is_empty());
}

/// REQ-8633: files edited, created and deleted on disk after the scan read
/// the workspace, and reported while it is in flight, wait in a buffer and
/// apply once the scan lands, so the scan's older reads never undo them.
#[tokio::test]
async fn changes_reported_while_the_scan_runs_apply_after_it_lands() {
    use vlie_vfs::ChangeKind;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let edited = root.join("Edited.java");
    let deleted = root.join("Deleted.java");
    let created = root.join("Created.java");
    std::fs::write(&edited, "class Edited { int old; }\n").unwrap();
    std::fs::write(&deleted, "class Deleted {}\n").unwrap();

    let mut state = crate::support::state::closed_state();
    state.roots = vec![root.clone()];
    let progress = Progress::unreported(state.client.clone());
    state.workspace.indexing = Some(progress.clone());
    state.workspace.scanning_sources = true;
    let reader = state.workspace.vfs.disk_reader();
    let scan = vlie_workspace::scan_workspace(&root, &reader);

    // The disk changes after the scan read it, and the watcher reports it.
    let edited_text = "class Edited { int edited; }\n";
    std::fs::write(&edited, edited_text).unwrap();
    std::fs::write(&created, "class Created {}\n").unwrap();
    std::fs::remove_file(&deleted).unwrap();
    let before = state.workspace.internal_changes;
    vlie_lsp_session::workspace::files_changed(
        &mut state,
        [
            (edited.clone(), ChangeKind::Modified),
            (created.clone(), ChangeKind::Created),
            (deleted.clone(), ChangeKind::Deleted),
        ],
    );
    // Nothing is applied while the scan is in flight.
    assert_eq!(state.workspace.internal_changes, before);
    assert!(state.workspace.vfs.lookup(&created).is_none());

    state.scanned(Scanned::Done(Scan {
        fingerprints: Vec::new(),
        progress,
        files: 2,
        started: std::time::Instant::now(),
        roots: state.roots.clone(),
        scans: vec![(
            root,
            vlie_lsp_workspace_indexing::FolderScan::Plain(Box::new(scan)),
        )],
        stores: vec![None],
    }));

    let edited_file = state.workspace.vfs.lookup(&edited).unwrap();
    assert_eq!(
        state.workspace.vfs.content(edited_file).as_ref(),
        edited_text
    );
    let source = state.workspace.db.lookup_file(edited_file).unwrap();
    assert_eq!(source.content(&state.workspace.db).as_ref(), edited_text);

    let created_file = state.workspace.vfs.lookup(&created).unwrap();
    assert!(state.workspace.db.lookup_file(created_file).is_some());

    let deleted_file = state.workspace.vfs.lookup(&deleted).unwrap();
    assert!(state.workspace.vfs.is_deleted(deleted_file));
    assert!(state.workspace.db.lookup_file(deleted_file).is_none());
}

/// REQ-8633: a later indexing or a reload drops what was buffered for the
/// scan it supersedes, because the scan that follows reads the disk after
/// those changes.
#[tokio::test]
async fn a_superseded_scan_drops_its_buffered_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let created = tmp.path().join("Created.java");
    std::fs::write(&created, "class Created {}\n").unwrap();

    let mut state = crate::support::state::closed_state();
    state.roots = vec![tmp.path().to_path_buf()];
    state.workspace.scanning_sources = true;
    vlie_lsp_session::workspace::files_changed(
        &mut state,
        [(created.clone(), vlie_vfs::ChangeKind::Created)],
    );
    state.reload();
    assert!(!state.workspace.scanning_sources);
    vlie_lsp_session::workspace::replay_buffered(&mut state);
    assert!(state.workspace.vfs.lookup(&created).is_none());
}

/// REQ-8633, REQ-1095: a scan that ends without installing, because it was
/// cancelled over a database that is fully indexed or because it failed,
/// leaves that database, so what the watchers reported meanwhile applies to
/// it and the scanner the indexing stopped runs again.
#[tokio::test]
async fn a_scan_that_installs_nothing_still_applies_what_the_watchers_reported() {
    for fail in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let created = root.join("Created.java");
        let mut state = crate::support::state::closed_state();
        state.roots = vec![root];
        state
            .workspace
            .db
            .set_availability(AvailabilityLevel::FullSemantic);
        let progress = Progress::unreported(state.client.clone());
        state.workspace.indexing = Some(progress.clone());
        state.workspace.scanning_sources = true;
        let trigger = vlie_vfs::ScanTrigger::new();
        state.workspace.watch.set_trigger(trigger.clone());
        vlie_lsp_session::watch::begin(&mut state);
        assert!(!trigger.scan_now());

        std::fs::write(&created, "class Created {}\n").unwrap();
        vlie_lsp_session::workspace::files_changed(
            &mut state,
            [(created.clone(), vlie_vfs::ChangeKind::Created)],
        );
        assert!(state.workspace.vfs.lookup(&created).is_none());

        state.workspace.scanning_sources = false;
        if fail {
            state.failed_index(&progress, "failed".into());
        } else {
            state.cancelled_scan(&progress);
        }
        assert!(
            state.workspace.vfs.lookup(&created).is_some(),
            "fail={fail}"
        );
        assert!(trigger.scan_now(), "fail={fail}");
    }
}

fn close_params(path: &Path) -> gen_lsp_types::DidCloseTextDocumentParams {
    gen_lsp_types::DidCloseTextDocumentParams {
        text_document: gen_lsp_types::TextDocumentIdentifier {
            uri: uri::from_path(path),
        },
    }
}

/// A prefetch that records what it is asked to warm and parks each worker
/// until the test lets it go, so no archive is read.
struct Warming {
    warmed: Arc<parking_lot::Mutex<Vec<(String, PathBuf)>>>,
    entered: std::sync::mpsc::Receiver<PathBuf>,
    release: std::sync::mpsc::Sender<()>,
}

impl Warming {
    /// Replace `state`'s prefetch pool with a recorded one.
    fn observe(state: &mut ServerState) -> Self {
        let warmed = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let (sender, entered) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let gate = parking_lot::Mutex::new(gate);
        let log = warmed.clone();
        state.workspace.classpath_prefetch =
            vlie_library_index::Prefetch::with_warm(move |archive| {
                let thread = std::thread::current().name().unwrap_or_default().to_owned();
                log.lock().push((thread, archive.path.clone()));
                let _ = sender.send(archive.path.clone());
                // A closed gate lets everything through.
                let _ = gate.lock().recv();
            });
        Warming {
            warmed,
            entered,
            release,
        }
    }

    /// Let every worker go, wait for the pool to drain and answer what it
    /// warmed, by thread and archive.
    fn finish(self, state: &mut ServerState) -> Vec<(String, PathBuf)> {
        drop(self.release);
        std::mem::take(&mut state.workspace.classpath_prefetch).join();
        self.warmed.lock().clone()
    }
}

/// A root whose only module depends on copies of the stub fixtures' jars,
/// named with `tag` so two roots' classpaths can be told apart.
fn root_with_dependencies(tag: &str) -> (tempfile::TempDir, Vec<PathBuf>) {
    let root = tempfile::tempdir().unwrap();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jars: Vec<PathBuf> = ["java-fixtures.jar", "kotlin-fixtures.jar"]
        .into_iter()
        .map(|name| {
            let copy = root.path().join(format!("{tag}-{name}"));
            std::fs::copy(fixtures.join(name), &copy).unwrap();
            copy
        })
        .collect();
    let dependencies: Vec<_> = jars
        .iter()
        .map(|path| {
            serde_json::json!({
                "id": path, "group": "g", "artifact": "a", "version": "1",
                "path": path, "scope": "compile", "direct": true,
            })
        })
        .collect();
    let config = serde_json::from_value(serde_json::json!({
        "version": vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION,
        "modules": [{ "id": ":a", "source_roots": [], "dependencies": dependencies }],
    }))
    .unwrap();
    vlie_sync_dispatch::write_project_config(root.path(), &config).unwrap();
    (root, jars)
}

/// Begin an indexing of `state` and answer the result its classpath job
/// would send for `root`.
fn classpath_result(state: &mut ServerState, root: &Path) -> ClasspathResult {
    let progress = Progress::unreported(state.client.clone());
    state.workspace.indexing = Some(progress.clone());
    ClasspathResult::Done(Classpath {
        progress,
        total: 0,
        started: std::time::Instant::now(),
        root: Some(root.to_path_buf()),
        classpath: vlie_workspace::scan_classpath(&[root.to_path_buf()]),
    })
}

fn installed(state: &ServerState) -> Vec<PathBuf> {
    let classpath = state.workspace.db.classpath().unwrap();
    let jars = classpath.jars(&state.workspace.db);
    jars.iter().map(|jar| jar.path.clone()).collect()
}

/// REQ-3120, REQ-3121: installing a classpath warms its archives in order, on
/// the job count the client asked for.
#[tokio::test]
async fn installing_a_classpath_warms_its_archives() {
    let (root, jars) = root_with_dependencies("one");
    let mut state = crate::support::state::closed_state();
    state.requested_jobs = Some(1);
    let warming = Warming::observe(&mut state);

    let result = classpath_result(&mut state, root.path());
    state.classpathed(result);

    let classpath = installed(&state);
    assert!(jars.iter().all(|jar| classpath.contains(jar)));
    let warmed = warming.finish(&mut state);
    assert!(warmed.iter().all(|(thread, _)| thread == "vlie-prefetch-0"));
    let archives: Vec<_> = warmed.into_iter().map(|(_, path)| path).collect();
    assert_eq!(archives, classpath);
}

/// REQ-3121: installs that follow each other quickly leave one pool, which
/// drops what it had queued for the classpath before.
#[tokio::test]
async fn each_install_replaces_the_warming_of_the_one_before() {
    let roots: Vec<_> = ["one", "two", "three"].map(root_with_dependencies).into();
    let mut state = crate::support::state::closed_state();
    state.requested_jobs = Some(1);
    let warming = Warming::observe(&mut state);

    let result = classpath_result(&mut state, roots[0].0.path());
    state.classpathed(result);
    let held = warming.entered.recv().unwrap();
    for (root, _) in &roots[1..] {
        let result = classpath_result(&mut state, root.path());
        state.classpathed(result);
    }

    let last = installed(&state);
    let mut warmed: Vec<_> = warming
        .finish(&mut state)
        .into_iter()
        .map(|(_, path)| path)
        .collect();
    assert_eq!(warmed.remove(0), held);
    assert_eq!(warmed, last);
}

/// A classpath read for an indexing that was superseded starts nothing.
#[tokio::test]
async fn a_superseded_classpath_is_not_warmed() {
    let (root, _) = root_with_dependencies("one");
    let mut state = crate::support::state::closed_state();
    let warming = Warming::observe(&mut state);

    let stale = classpath_result(&mut state, root.path());
    state.workspace.indexing = Some(Progress::unreported(state.client.clone()));
    state.classpathed(stale);

    assert!(warming.finish(&mut state).is_empty());
}

/// A reload cancels the warming, and a cancelled scan's classpath, which the
/// session still needs, is warmed once it is installed.
#[tokio::test]
async fn a_cancelled_scan_warms_only_the_classpath_it_installs() {
    let (root, _) = root_with_dependencies("one");
    let mut state = crate::support::state::closed_state();
    state.requested_jobs = Some(1);
    let warming = Warming::observe(&mut state);
    let result = classpath_result(&mut state, root.path());
    state.classpathed(result);
    let held = warming.entered.recv().unwrap();

    state.reload();
    assert!(state.workspace.classpath_prefetch.is_cancelled());
    let progress = Progress::unreported(state.client.clone());
    state.workspace.indexing = Some(progress.clone());
    state.cancelled_scan(&progress);
    // The scan of no root installs no source, and its classpath job is next.
    let progress = state.workspace.indexing.clone().unwrap();
    state.classpathed(ClasspathResult::Done(Classpath {
        progress,
        total: 0,
        started: std::time::Instant::now(),
        root: None,
        classpath: vlie_workspace::scan_classpath(&[]),
    }));

    let platform = installed(&state);
    let mut warmed: Vec<_> = warming
        .finish(&mut state)
        .into_iter()
        .map(|(_, path)| path)
        .collect();
    assert_eq!(warmed.remove(0), held);
    assert_eq!(warmed, platform);
}

/// The `shutdown` request cancels the warming without waiting on the archive
/// in hand, and no more starts.
#[tokio::test]
async fn the_shutdown_request_cancels_the_warming() {
    let (root, _) = root_with_dependencies("one");
    let mut state = crate::support::state::closed_state();
    state.requested_jobs = Some(1);
    let warming = Warming::observe(&mut state);
    let result = classpath_result(&mut state, root.path());
    state.classpathed(result);
    let held = warming.entered.recv().unwrap();

    drop(state.flush_workspace_stores());

    assert!(state.workspace.classpath_prefetch.is_cancelled());
    let warmed = warming.finish(&mut state);
    assert_eq!(warmed.len(), 1);
    assert_eq!(warmed[0].1, held);
}

/// A `shutdown` that arrives while the workspace is indexed is followed by
/// the classpath's install, which must not start the warming again.
#[tokio::test]
async fn a_classpath_installed_after_shutdown_is_not_warmed() {
    let (root, _) = root_with_dependencies("one");
    let mut state = crate::support::state::closed_state();
    let warming = Warming::observe(&mut state);
    let result = classpath_result(&mut state, root.path());

    drop(state.flush_workspace_stores());
    state.classpathed(result);

    assert!(!installed(&state).is_empty());
    assert!(warming.finish(&mut state).is_empty());
}

/// REQ-9944: an interrupted first scan leaves folder settings in workspace
/// order, including when a buffered event arrives from the second folder.
#[tokio::test]
async fn an_interrupted_first_scan_preserves_workspace_config_order() {
    use vlie_core::JavaVersion;
    use vlie_diagnostics::{DiagnosticKind, Severity};
    use vlie_vfs::ChangeKind;

    for failed in [false, true] {
        let workspace = tempfile::tempdir().unwrap();
        let roots = ["first", "second"].map(|name| workspace.path().join(name));
        let paths = roots.each_ref().map(|root| root.join(".vlie.toml"));
        for (root, path, java, jobs, level, extension_setting) in [
            (&roots[0], &paths[0], 17, 1, "warning", "disable"),
            (&roots[1], &paths[1], 21, 2, "off", "enable"),
        ] {
            std::fs::create_dir_all(root).unwrap();
            std::fs::write(
                path,
                format!(
                    concat!(
                        "[project]\njava_version = {}\n[analysis]\njobs = {}\n",
                        "[lint.rules]\nJ50001 = \"{}\"\n[extensions]\n{} = [\"lombok\"]\n"
                    ),
                    java, jobs, level, extension_setting
                ),
            )
            .unwrap();
        }
        let mut state = crate::support::state::closed_state();
        state.roots = roots.to_vec();
        let progress = Progress::unreported(state.client.clone());
        state.workspace.indexing = Some(progress.clone());
        state.workspace.scanning_sources = true;
        vlie_lsp_session::workspace::files_changed(
            &mut state,
            [(paths[1].clone(), ChangeKind::Modified)],
        );
        state.scanned(if failed {
            Scanned::Failed {
                progress,
                message: "scan failed".into(),
            }
        } else {
            Scanned::Cancelled(progress)
        });
        let level = |state: &ServerState, path: &Path| {
            let kind = DiagnosticKind::UnusedImport;
            vlie_salsa::diagnostics_config_for_path(&state.workspace.db, &Vfs::canonical_path(path))
                .unwrap()
                .resolve_severity(&state.workspace.db, kind, kind.default_severity())
        };
        assert_eq!(
            level(&state, &roots[0].join("A.java")),
            Some(Severity::Warning)
        );
        assert_eq!(level(&state, &roots[1].join("B.java")), None);
        assert_eq!(
            state
                .workspace
                .db
                .language_versions()
                .unwrap()
                .default(&state.workspace.db)
                .java,
            JavaVersion(17)
        );
        assert_eq!(state.project_config().unwrap().analysis.jobs, Some(1));
        let extensions = state.workspace.db.active_extensions();
        assert!(extensions.disable.contains("lombok"));
        assert!(!extensions.enable.contains("lombok"));
        std::fs::write(
            &paths[1],
            concat!(
                "[project]\njava_version = 22\n[analysis]\njobs = 3\n",
                "[lint.rules]\nJ50001 = \"hint\"\n[extensions]\nenable = [\"lombok\"]\n"
            ),
        )
        .unwrap();
        vlie_lsp_session::workspace::files_changed(
            &mut state,
            [(paths[1].clone(), ChangeKind::Modified)],
        );
        assert_eq!(
            level(&state, &roots[0].join("A.java")),
            Some(Severity::Warning)
        );
        assert_eq!(
            level(&state, &roots[1].join("B.java")),
            Some(Severity::Hint)
        );
        assert_eq!(
            state
                .workspace
                .db
                .language_versions()
                .unwrap()
                .default(&state.workspace.db)
                .java,
            JavaVersion(17)
        );
        assert_eq!(state.project_config().unwrap().analysis.jobs, Some(1));
        assert!(
            state
                .workspace
                .db
                .active_extensions()
                .disable
                .contains("lombok")
        );
        std::fs::write(
            &paths[0],
            "[project]\njava_version = 18\n[lint.rules]\nJ50001 = \"error\"\n",
        )
        .unwrap();
        vlie_lsp_session::workspace::files_changed(
            &mut state,
            [(paths[0].clone(), ChangeKind::Modified)],
        );
        assert_eq!(
            level(&state, &roots[0].join("A.java")),
            Some(Severity::Error)
        );
        assert_eq!(
            level(&state, &roots[1].join("B.java")),
            Some(Severity::Hint)
        );
        assert_eq!(
            state
                .workspace
                .db
                .language_versions()
                .unwrap()
                .default(&state.workspace.db)
                .java,
            JavaVersion(18)
        );
        assert_eq!(
            level(&state, &workspace.path().join("Outside.java")),
            Some(Severity::Error)
        );
    }
}

#[tokio::test]
async fn scan_hold_cancelled_done_cleanup_and_classpath_warnings() {
    let (tmp, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(tmp.path().join("Held.java"), "class Held {}\n").unwrap();
    let dep = serde_json::json!({"id": "m", "group": "g", "artifact": "a", "version": "1",
        "path": tmp.path().join("missing.jar"), "scope": "compile", "direct": true});
    let model = serde_json::from_value(serde_json::json!({
        "version": vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION,
        "modules": [{"id": ":m", "source_roots": [], "dependencies": [dep]}],
    }))
    .unwrap();
    vlie_sync_dispatch::write_project_config(tmp.path(), &model).unwrap();
    let mut state = crate::support::state::closed_state();
    state.roots = vec![tmp.path().to_path_buf()];
    let scanner = vlie_test_mocks::lsp_indexing::HeldSourceScanner::new();
    state.set_source_scanner(
        Arc::clone(&scanner) as Arc<dyn vlie_lsp_workspace_indexing::SourceScanner>
    );
    let reader = state.workspace.vfs.disk_reader();
    let progress = Progress::unreported(state.client.clone());
    let (ws, rp) = (Arc::clone(&scanner), tmp.path().to_path_buf());
    let (cp, sp) = (cache.path().to_path_buf(), progress.clone());
    let handle = std::thread::spawn(move || {
        use vlie_lsp_workspace_indexing::SourceScanner as _;
        ws.scan(vec![rp], &reader, &cp, None, sp, std::time::Instant::now())
    });
    scanner.wait_until_held();
    scanner.release();
    progress.cancel();
    state.workspace.indexing = Some(progress);
    state.scanned(handle.join().unwrap());
    assert!(!state.workspace.rebuilds.is_ready());
    let cp_res = classpath_result(&mut state, tmp.path());
    state.classpathed(cp_res);
    assert!(
        state
            .workspace
            .workspace_warnings
            .iter()
            .any(|w| w.contains("missing.jar"))
    );
    let fail_prog = Progress::unreported(state.client.clone());
    state.workspace.indexing = Some(fail_prog.clone());
    state.classpathed(ClasspathResult::Failed {
        progress: fail_prog,
        message: "bad cp".into(),
    });
    assert!(!state.workspace.rebuilds.is_ready());
}
