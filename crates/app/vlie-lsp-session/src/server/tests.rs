// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, TextDocumentContentChangeEvent,
    TextDocumentIdentifier, TextDocumentItem,
};

use super::indexing::{Classpath, Scan};
use super::*;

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

/// REQ-3681: each advertised option is applied by the initialization handler.
#[tokio::test]
async fn initialization_options_match_the_handler() {
    use serde_json::json;
    use vlie_sync_dispatch::TrustPolicy;

    let root = tempfile::tempdir().unwrap();
    for (input, jobs, telemetry, trust) in [
        (json!({}), None, false, TrustPolicy::UserList),
        (
            json!({"jobs": 3, "telemetry": true, "trusted": true}),
            Some(3),
            true,
            TrustPolicy::ClientTrusted,
        ),
        (
            json!({"jobs": 1, "telemetry": false, "trusted": false}),
            Some(1),
            false,
            TrustPolicy::ClientUntrusted,
        ),
        (
            json!({"jobs": "invalid", "telemetry": 1, "trusted": "true", "unknown": true}),
            None,
            false,
            TrustPolicy::UserList,
        ),
        (
            json!({"jobs": -1, "telemetry": true, "trusted": false}),
            None,
            true,
            TrustPolicy::ClientUntrusted,
        ),
        (json!({"jobs": 0}), Some(0), false, TrustPolicy::UserList),
        (json!(null), None, false, TrustPolicy::UserList),
    ] {
        let params: InitializeParams = serde_json::from_value(json!({
            "processId": null, "rootUri": null, "capabilities": {},
            "initializationOptions": input,
        }))
        .unwrap();
        let mut state = ServerState::for_test();
        state.set_trust_config_dir(Some(root.path().join("config")));
        let result = state.initialize(&params).unwrap();
        let experimental = result.capabilities.experimental.unwrap();
        assert_eq!(
            experimental["vlie"]["protocol"],
            json!(crate::protocol::EDITOR_PROTOCOL)
        );
        assert_eq!(
            experimental["vlie"]["initializationOptions"],
            json!(["jobs", "telemetry", "trusted"])
        );
        assert_eq!(state.requested_jobs, jobs);
        if let Some(jobs) = jobs {
            let expected = if jobs == 0 {
                vlie_analysis::Jobs::auto()
            } else {
                vlie_analysis::Jobs::pool(jobs)
            };
            // The pool is fixed; this is the session's diagnostic job limit.
            assert_eq!(crate::delivery::analysis_jobs(&state), expected);
        }
        assert_eq!(state.window.telemetry_enabled(), telemetry);
        assert_eq!(state.client_trust, trust);
        assert_eq!(
            state.is_folder_trusted(root.path()),
            trust == TrustPolicy::ClientTrusted
        );
    }
}

/// REQ-9817: a reload gives the files new ids, so it counts as an
/// internal change, and it forgets the declaration hashes kept under
/// the old ids.
#[tokio::test]
async fn a_reload_is_an_internal_change_that_forgets_old_file_ids() {
    let mut state = ServerState::for_test();
    state.client.filter().set_client(serde_json::json!({
        "workspace": {"semanticTokens": {"refreshSupport": true}}
    }));
    open(&mut state, Path::new("/w/A.java"), "class A {}\n");
    assert!(state.refresh.tracks_declarations());
    let before = state.workspace.internal_changes;
    state.reload();
    assert!(state.workspace.internal_changes > before);
    assert!(!state.refresh.tracks_declarations());
}
/// REQ-8796: a full-text change to the text the document already has,
/// or one ranged change replacing a slice with the text it holds,
/// writes nothing, so 17 live snapshots record no breach and aren't
/// waited on, and no reparse base is recorded.
#[tokio::test]
async fn the_same_text_again_records_no_breach() {
    let mut state = ServerState::for_test();
    let path = Path::new("/w/A.java");
    open(&mut state, path, "class A {}\n");
    let held: Vec<_> = (0..=vlie_lsp_scheduling::snapshots::MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    let whole = TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
        gen_lsp_types::TextDocumentContentChangeWholeDocument {
            text: "class A {}\n".to_owned(),
        },
    );
    let slice = gen_lsp_types::Range::new(
        gen_lsp_types::Position::new(0, 6),
        gen_lsp_types::Position::new(0, 7),
    );
    let ranged = TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
        gen_lsp_types::TextDocumentContentChangePartial::new(slice, None, "A".to_owned()),
    );
    for (version, change) in [(2, whole), (3, ranged)] {
        state.did_change(DidChangeTextDocumentParams {
            text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                text_document_identifier: TextDocumentIdentifier {
                    uri: uri::from_path(path),
                },
                version,
            },
            content_changes: vec![change],
        });
    }
    // A write would have waited on the held snapshots for good, so the
    // changes returning shows they wrote nothing.
    let source = state.source_file(state.open[path].file).unwrap();
    assert!(
        source.reparse_base(&state.workspace.db).is_none(),
        "the same slice recorded a reparse base"
    );
    assert_eq!(source.content(&state.workspace.db).as_ref(), "class A {}\n");
    let next = state.workspace.snapshots.breach(std::time::Instant::now());
    assert_eq!(next.breaches_in_window, 1, "the same text breached");
    drop(held);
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
        crate::executor::on_snapshot_to_completion::<
            gen_lsp_types::WillRenameFilesRequest,
            Option<gen_lsp_types::WorkspaceEdit>,
            _,
            _,
        >(state, |_| |_| None)
    }

    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = crate::transport::Session::new(|client| {
        let filter = client.filter().clone();
        let mut router = Router::new(ServerState::new(client), filter);
        crate::executor::register(&mut router);
        crate::executor::on_job::<Scanned>(&mut router, ServerState::scanned);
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
                crate::executor::spawn_disk_job(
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

    let mut state = ServerState::for_test();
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
            crate::server::indexing::FolderScan::Plain(Box::new(scan)),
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

    let mut state = ServerState::for_test();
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
    crate::workspace::files_changed(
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
            crate::server::indexing::FolderScan::Plain(Box::new(scan)),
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

    let mut state = ServerState::for_test();
    state.roots = vec![tmp.path().to_path_buf()];
    state.workspace.scanning_sources = true;
    crate::workspace::files_changed(
        &mut state,
        [(created.clone(), vlie_vfs::ChangeKind::Created)],
    );
    state.reload();
    assert!(!state.workspace.scanning_sources);
    crate::workspace::replay_buffered(&mut state);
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
        let mut state = ServerState::for_test();
        state.roots = vec![root];
        state
            .workspace
            .db
            .set_availability(AvailabilityLevel::FullSemantic);
        let progress = Progress::unreported(state.client.clone());
        state.workspace.indexing = Some(progress.clone());
        state.workspace.scanning_sources = true;
        crate::watch::begin(&mut state);
        assert!(!state.workspace.watch.scanner_running());

        std::fs::write(&created, "class Created {}\n").unwrap();
        crate::workspace::files_changed(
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
        assert!(state.workspace.watch.scanner_running(), "fail={fail}");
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
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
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
    let mut state = ServerState::for_test();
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
    let mut state = ServerState::for_test();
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
    let mut state = ServerState::for_test();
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
    let mut state = ServerState::for_test();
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
    let mut state = ServerState::for_test();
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
    let mut state = ServerState::for_test();
    let warming = Warming::observe(&mut state);
    let result = classpath_result(&mut state, root.path());

    drop(state.flush_workspace_stores());
    state.classpathed(result);

    assert!(!installed(&state).is_empty());
    assert!(warming.finish(&mut state).is_empty());
}

/// REQ-1007: cold indexing and background usage collection leave unopened
/// Java and Kotlin bodies unparsed, including when writing the cold store.
#[tokio::test(flavor = "multi_thread")]
async fn background_usage_collection_runs_no_full_parses() {
    use tokio::sync::oneshot;
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
    use vlie_salsa::Db;

    use crate::idle::test_utils::log_queries;
    use crate::idle::tests::full_parses;

    struct Begin(PathBuf);
    struct Check(oneshot::Sender<Option<usize>>);

    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("A.java"),
        "class A { int f() { return 1; } }",
    )
    .unwrap();
    std::fs::write(root.path().join("K.kt"), "class K { fun f() = 1 }").unwrap();
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = crate::transport::Session::new(|client| {
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        let logs = log_queries(&mut state);
        let mut router = Router::new(state, filter);
        register_core(&mut router);
        router.event::<Begin>(|state, Begin(root)| {
            state.roots = vec![root];
            let progress = Progress::unreported(state.client.clone());
            state.index(&progress);
            ControlFlow::Continue(())
        });
        router.event::<Check>(move |state, Check(answer)| {
            let result = state.workspace.db.completion_stats().map(|_| {
                assert_eq!(
                    state
                        .workspace
                        .db
                        .workspace()
                        .unwrap()
                        .files(&state.workspace.db)
                        .len(),
                    2
                );
                full_parses(&logs)
            });
            let _ = answer.send(result);
            ControlFlow::Continue(())
        });
        router
    });
    let task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    client.emit(Begin(root.path().to_path_buf())).unwrap();
    let parsed = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let (answer, received) = oneshot::channel();
            client.emit(Check(answer)).unwrap();
            if let Some(parsed) = received.await.unwrap() {
                break parsed;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("background collection finished");
    assert_eq!(parsed, 0, "background collection parsed unopened files");
    drop(client_io);
    task.abort();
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
        let mut state = ServerState::for_test();
        state.roots = roots.to_vec();
        let progress = Progress::unreported(state.client.clone());
        state.workspace.indexing = Some(progress.clone());
        state.workspace.scanning_sources = true;
        crate::workspace::files_changed(&mut state, [(paths[1].clone(), ChangeKind::Modified)]);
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
        crate::workspace::files_changed(&mut state, [(paths[1].clone(), ChangeKind::Modified)]);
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
        crate::workspace::files_changed(&mut state, [(paths[0].clone(), ChangeKind::Modified)]);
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

/// REQ-9959: a process that serves other sessions goes on after this one's
/// end, so the queries it left running are cancelled.
#[test]
fn the_end_of_a_session_cancels_its_queries() {
    let state = ServerState::for_test();
    let query = state.snapshot();
    drop(state);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    // AssertUnwindSafe: the snapshot is dropped by the unwind.
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        while std::time::Instant::now() < deadline {
            salsa::Database::unwind_if_revision_cancelled(&query);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }));
    let cancelled = ended.expect_err("the query ran on");
    assert!(cancelled.is::<salsa::Cancelled>());
}

/// `UriMapper::uri_in` maps database logical paths back under the client's
/// workspace folder spelling, preferring the deepest match and this
/// connection's own spelling on ties, and `to_workspace_edit` maps not-yet-
/// existing `CreateFile` targets and their initial text edits through the same
/// mapper.
#[test]
fn uri_mapper_maps_database_logical_paths_under_client_roots() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    let inner = real.join("inner");
    let src = inner.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let outer_file = real.join("Outer.java");
    let inner_file = src.join("App.java");
    std::fs::write(&outer_file, "class Outer {}\n").unwrap();
    std::fs::write(&inner_file, "class App {}\n").unwrap();

    #[cfg(unix)]
    let (client_outer, client_inner) = {
        let outer_link = dir.path().join("outer-alias");
        let inner_link = dir.path().join("inner-alias");
        std::os::unix::fs::symlink(&real, &outer_link).unwrap();
        std::os::unix::fs::symlink(&inner, &inner_link).unwrap();
        (outer_link, inner_link)
    };
    #[cfg(windows)]
    let (client_outer, client_inner) = {
        let lower_ordinary = |p: &Path| {
            let canonical = p.canonicalize().unwrap();
            let text = canonical.to_string_lossy();
            let stripped = text.strip_prefix(r"\\?\").unwrap_or(&text);
            let mut chars = stripped.chars();
            let drive = chars.next().unwrap().to_ascii_lowercase();
            PathBuf::from(format!("{drive}{}", chars.as_str()))
        };
        (lower_ordinary(&real), lower_ordinary(&inner))
    };

    let mut state = ServerState::for_test();
    // Connection roots list an outer folder and a deeper aliased folder, while
    // shared workspace roots list the canonical/other spelling first on ties.
    state.connection_roots = Some(vec![client_outer.clone(), client_inner.clone()]);
    state.roots = vec![real, inner.clone()];
    state.client.filter().set_client(serde_json::json!({
        "workspace": {
            "workspaceEdit": {
                "documentChanges": true,
                "resourceOperations": ["create", "rename", "delete"]
            }
        }
    }));

    let outer_id = state
        .workspace
        .vfs
        .intern_file(&outer_file, vlie_vfs::FileLanguage::Java);
    let inner_id = state
        .workspace
        .vfs
        .intern_file(&inner_file, vlie_vfs::FileLanguage::Java);
    vlie_salsa::apply_vfs_changes(
        &mut state.workspace.db,
        &[
            vlie_salsa::VfsChange::create(
                outer_id,
                Arc::from("class Outer {}\n"),
                vlie_core::Language::Java,
                vlie_core::logical_path(state.workspace.vfs.file_path(outer_id)),
                salsa::Durability::MEDIUM,
            ),
            vlie_salsa::VfsChange::create(
                inner_id,
                Arc::from("class App {}\n"),
                vlie_core::Language::Java,
                vlie_core::logical_path(state.workspace.vfs.file_path(inner_id)),
                salsa::Durability::MEDIUM,
            ),
        ],
    );

    let mapper = state.uri_mapper();
    // Outer file chooses `connection_roots` spelling over `state.roots` on tie.
    assert_eq!(
        mapper.source_uri(
            &state.workspace.db,
            state.workspace.db.lookup_file(outer_id).unwrap()
        ),
        uri::from_path(&client_outer.join("Outer.java"))
    );
    // Inner file chooses the deepest matching root (`client_inner`), not `client_outer`.
    assert_eq!(
        mapper.source_uri(
            &state.workspace.db,
            state.workspace.db.lookup_file(inner_id).unwrap()
        ),
        uri::from_path(&client_inner.join("src").join("App.java"))
    );

    // A not-yet-existing `CreateFile` target and its paired initial text edit
    // both map through `UriMapper::path_uri` under the deepest client root.
    let absent_canonical = Vfs::canonical_path(&inner).join("src").join("Created.java");
    let absent_logical = vlie_core::logical_path(&absent_canonical);
    let mut tx = vlie_ide_edit::transaction::RefactoringTransaction::new("create");
    tx.creates
        .push((absent_logical.to_string(), "class Created {}\n".to_owned()));
    let cx = edit_context(&state);
    let edit = crate::edits::to_workspace_edit(&state.workspace.db, &tx, &cx).unwrap();
    let expected_uri = uri::from_path(&client_inner.join("src").join("Created.java"));
    let changes = edit.document_changes.expect("documentChanges");
    assert_eq!(changes.len(), 2);
    match &changes[0] {
        gen_lsp_types::DocumentChange::CreateFile(create) => {
            assert_eq!(create.uri, expected_uri);
        }
        other => panic!("expected CreateFile, got {other:?}"),
    }
    match &changes[1] {
        gen_lsp_types::DocumentChange::TextDocumentEdit(text_edit) => {
            assert_eq!(
                text_edit.text_document.text_document_identifier.uri,
                expected_uri
            );
        }
        other => panic!("expected TextDocumentEdit, got {other:?}"),
    }
}

#[test]
fn explicit_workspace_folder_selection_takes_precedence_over_legacy_roots() {
    use serde_json::json;

    let root = tempfile::tempdir().unwrap();
    let uri = uri::from_path(root.path());
    for folders in [json!([]), serde_json::Value::Null] {
        let params: InitializeParams = serde_json::from_value(json!({
            "processId": null, "capabilities": {},
            "rootUri": uri, "workspaceFolders": folders
        }))
        .unwrap();
        assert!(initialization_roots(&params).is_empty());
    }
    let params: InitializeParams = serde_json::from_value(json!({
        "processId": null, "capabilities": {}, "rootPath": root.path()
    }))
    .unwrap();
    assert_eq!(
        initialization_roots(&params),
        vec![root.path().to_path_buf()]
    );
}

/// Reloading and tearing down an LSP `ServerState` releases workspace store
/// leases, persisted `ReaderLease` handles on `SourceFile`s, and the session's
/// library cache lease so idle environments retire cleanly.
#[tokio::test]
async fn reload_and_teardown_retire_workspace_persisted_reader_and_library_leases() {
    use vlie_salsa::Db as _;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("workspace");
    let ws_store_dir = tmp.path().join("ws-store");
    let lib_cache_dir = tmp.path().join("lib-cache");
    std::fs::create_dir_all(root.join("src")).unwrap();
    let source_path = root.join("src/A.java");
    std::fs::write(&source_path, "class A {}\n").unwrap();

    let mut state = ServerState::for_test();
    let ws_store = vlie_item_tree::persist::CheckoutStore::from_lease(
        vlie_store::Store::open_lease(&ws_store_dir, vlie_store::LeaseKind::Worktree).unwrap(),
        &root,
    );
    let ws_weak = Arc::downgrade(ws_store.shared());
    open(&mut state, &source_path, "class A {}\n");
    let file_id = state.workspace.vfs.lookup(&source_path).unwrap();
    let source = state.workspace.db.lookup_file(file_id).unwrap();
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let _ = vlie_item_tree::persist::persist(&state.workspace.db, &ws_store, &[source], &indexes);
    let presence =
        vlie_item_tree::persist::probe(&state.workspace.db, &ws_store, &[source], &indexes);
    vlie_item_tree::persist::attach(&mut state.workspace.db, &ws_store, &[source], &presence);
    state
        .workspace
        .usages
        .add_store(&root, ws_store, vec![file_id]);

    let lib_lease = vlie_library_index::open_stub_cache_at(&lib_cache_dir).unwrap();
    let lib_weak = Arc::downgrade(lib_lease.store());
    state
        .workspace
        .db
        .set_library_cache_lease(Some(Arc::new(lib_lease)));

    assert!(ws_weak.upgrade().is_some());
    assert!(lib_weak.upgrade().is_some());
    assert!(vlie_store::Store::live_reader(&ws_store_dir).is_some());
    assert!(vlie_store::Store::live_reader(&lib_cache_dir).is_some());

    // Reloading replaces the database and clears workspace usages, retiring
    // both persisted ReaderLeases, the CheckoutStore lease, and the library lease.
    state.reload();
    assert!(
        lib_weak.upgrade().is_none(),
        "reload must retire the previous library cache lease"
    );
    assert!(
        ws_weak.upgrade().is_none(),
        "reload must retire the previous workspace store and persisted reader leases"
    );
    assert!(vlie_store::Store::live_reader(&lib_cache_dir).is_none());
    assert!(vlie_store::Store::live_reader(&ws_store_dir).is_none());

    // Re-attach a fresh library lease and verify teardown/drop retires it.
    let lib_lease2 = vlie_library_index::open_stub_cache_at(&lib_cache_dir).unwrap();
    let lib_weak2 = Arc::downgrade(lib_lease2.store());
    state
        .workspace
        .db
        .set_library_cache_lease(Some(Arc::new(lib_lease2)));
    assert!(lib_weak2.upgrade().is_some());
    drop(state.flush_workspace_stores());
    drop(state);
    assert!(
        lib_weak2.upgrade().is_none(),
        "dropping ServerState must retire the library cache store"
    );
    assert!(vlie_store::Store::live_reader(&lib_cache_dir).is_none());
}
