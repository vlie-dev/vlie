// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, TextDocumentContentChangeEvent,
    TextDocumentIdentifier, TextDocumentItem,
};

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

/// REQ-9817: a reload gives the files new ids, so it counts as an
/// internal change, and it forgets the declaration hashes kept under
/// the old ids.
#[tokio::test]
async fn a_reload_is_an_internal_change_that_forgets_old_file_ids() {
    let mut state = ServerState::for_test();
    open(&mut state, Path::new("/w/A.java"), "class A {}\n");
    assert!(state.refresh.tracks_declarations());
    let before = state.internal_changes;
    state.reload();
    assert!(state.internal_changes > before);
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
    let held: Vec<_> = (0..=crate::guard::MAX_OUTSTANDING_SNAPSHOTS)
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
        source.reparse_base(&state.db).is_none(),
        "the same slice recorded a reparse base"
    );
    assert_eq!(source.content(&state.db).as_ref(), "class A {}\n");
    let next = state.snapshots.breach(std::time::Instant::now());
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
    let (main_loop, socket) = async_lsp::MainLoop::new_server(|socket| {
        let filter = Arc::new(crate::capabilities::CapabilityFilter::new());
        let client = Client::new(socket, filter.clone());
        let mut router = Router::new(ServerState::new(client), filter);
        crate::executor::register(&mut router);
        crate::executor::on_job::<Scanned>(&mut router, ServerState::scanned);
        router
            .event::<Reindex>(|state, Reindex { panics, answer }| {
                state.rebuilds.reloaded();
                let progress = Progress::unreported(state.client.clone());
                state.indexing = Some(progress.clone());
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
                let building = state.rebuilds.is_building();
                let later = rename(state);
                tokio::spawn(async move {
                    let _ = answer.send((building, later.await));
                });
                ControlFlow::Continue(())
            });
        router
    });
    let loop_task = tokio::spawn(async move {
        let _ = main_loop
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
        socket.emit(Reindex { panics, answer }).unwrap();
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
        socket.emit(Rename(answer)).unwrap();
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
    state.indexing = Some(progress.clone());
    state.scanning_sources = true;
    let reader = state.vfs.disk_reader();
    let scan = vlie_workspace::scan_workspace(tmp.path(), &reader);

    let saved_text = "class Saved { int saved; }\n";
    std::fs::write(&saved, saved_text).unwrap();
    state.did_close(close_params(&saved));
    std::fs::remove_file(&deleted).unwrap();
    state.did_close(close_params(&deleted));

    state.scanned(Scanned::Done(Scan {
        progress,
        files: 2,
        started: std::time::Instant::now(),
        roots: state.roots.clone(),
        scans: vec![(tmp.path().to_path_buf(), scan)],
        stores: vec![None],
    }));

    let saved_file = state.vfs.lookup(&saved).unwrap();
    assert_eq!(state.vfs.content(saved_file).as_ref(), saved_text);
    let source = state.db.lookup_file(saved_file).unwrap();
    assert_eq!(source.content(&state.db).as_ref(), saved_text);

    let deleted_file = state.vfs.lookup(&deleted).unwrap();
    assert!(state.vfs.is_deleted(deleted_file));
    assert!(state.db.lookup_file(deleted_file).is_none());
    let listed = vlie_salsa::Db::workspace(&state.db)
        .unwrap()
        .files(&state.db);
    assert!(listed.contains(&saved_file));
    assert!(!listed.contains(&deleted_file));
    assert!(state.synced_while_indexing.is_empty());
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
    state.indexing = Some(progress.clone());
    state.scanning_sources = true;
    let reader = state.vfs.disk_reader();
    let scan = vlie_workspace::scan_workspace(&root, &reader);

    // The disk changes after the scan read it, and the watcher reports it.
    let edited_text = "class Edited { int edited; }\n";
    std::fs::write(&edited, edited_text).unwrap();
    std::fs::write(&created, "class Created {}\n").unwrap();
    std::fs::remove_file(&deleted).unwrap();
    let before = state.internal_changes;
    crate::workspace::files_changed(
        &mut state,
        [
            (edited.clone(), ChangeKind::Modified),
            (created.clone(), ChangeKind::Created),
            (deleted.clone(), ChangeKind::Deleted),
        ],
    );
    // Nothing is applied while the scan is in flight.
    assert_eq!(state.internal_changes, before);
    assert!(state.vfs.lookup(&created).is_none());

    state.scanned(Scanned::Done(Scan {
        progress,
        files: 2,
        started: std::time::Instant::now(),
        roots: state.roots.clone(),
        scans: vec![(root, scan)],
        stores: vec![None],
    }));

    let edited_file = state.vfs.lookup(&edited).unwrap();
    assert_eq!(state.vfs.content(edited_file).as_ref(), edited_text);
    let source = state.db.lookup_file(edited_file).unwrap();
    assert_eq!(source.content(&state.db).as_ref(), edited_text);

    let created_file = state.vfs.lookup(&created).unwrap();
    assert!(state.db.lookup_file(created_file).is_some());

    let deleted_file = state.vfs.lookup(&deleted).unwrap();
    assert!(state.vfs.is_deleted(deleted_file));
    assert!(state.db.lookup_file(deleted_file).is_none());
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
    state.scanning_sources = true;
    crate::workspace::files_changed(
        &mut state,
        [(created.clone(), vlie_vfs::ChangeKind::Created)],
    );
    state.reload();
    assert!(!state.scanning_sources);
    crate::workspace::replay_buffered(&mut state);
    assert!(state.vfs.lookup(&created).is_none());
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
        state.db.set_availability(AvailabilityLevel::FullSemantic);
        let progress = Progress::unreported(state.client.clone());
        state.indexing = Some(progress.clone());
        state.scanning_sources = true;
        crate::watch::begin(&mut state);
        assert!(!state.watch.scanner_running());

        std::fs::write(&created, "class Created {}\n").unwrap();
        crate::workspace::files_changed(
            &mut state,
            [(created.clone(), vlie_vfs::ChangeKind::Created)],
        );
        assert!(state.vfs.lookup(&created).is_none());

        state.scanning_sources = false;
        if fail {
            state.failed_index(&progress, "failed".into());
        } else {
            state.cancelled_scan(&progress);
        }
        assert!(state.vfs.lookup(&created).is_some(), "fail={fail}");
        assert!(state.watch.scanner_running(), "fail={fail}");
    }
}

fn close_params(path: &Path) -> gen_lsp_types::DidCloseTextDocumentParams {
    gen_lsp_types::DidCloseTextDocumentParams {
        text_document: gen_lsp_types::TextDocumentIdentifier {
            uri: uri::from_path(path),
        },
    }
}

/// A state whose classpath holds the stub fixtures' jars, copied so the
/// archive indexes the prefetch builds belong to this test alone.
fn state_with_classpath(dir: &Path) -> ServerState {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
    let jars: Vec<vlie_salsa::JarEntry> = ["java-fixtures.jar", "kotlin-fixtures.jar"]
        .into_iter()
        .map(|name| {
            let copy = dir.join(name);
            std::fs::copy(fixtures.join(name), &copy).unwrap();
            vlie_salsa::JarEntry::new(copy, [0; 16])
        })
        .collect();
    let mut state = ServerState::for_test();
    let classpath = vlie_salsa::ClasspathInput::new(&state.db, Arc::from(jars.as_slice()));
    state.db.set_classpath(classpath);
    state
}

/// REQ-3120, REQ-3121: an installed classpath is warmed in the background,
/// and each reload's classpath replaces the warming of the one before it.
#[tokio::test]
async fn an_installed_classpath_is_warmed_and_each_install_replaces_the_warming() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut state = state_with_classpath(dir.path());
    assert!(state.classpath_prefetch.is_none());
    for _ in 0..3 {
        state.warm_classpath();
        assert!(
            state.classpath_prefetch.is_some(),
            "every install holds the current warming"
        );
    }
    state.classpath_prefetch.take().unwrap().join();
}

/// A reload cancels the warming of the classpath it replaces, and the
/// shutdown request cancels it without waiting on it.
#[tokio::test]
async fn a_reload_and_the_shutdown_request_cancel_the_warming() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut state = state_with_classpath(dir.path());
    let cancelled = |state: &ServerState| {
        state
            .classpath_prefetch
            .as_ref()
            .is_some_and(vlie_stubs::Prefetch::is_cancelled)
    };
    state.warm_classpath();
    state.reload();
    assert!(cancelled(&state), "kept for the next install to wait out");

    state.warm_classpath();
    assert!(!cancelled(&state));
    drop(state.flush_workspace_stores());
    assert!(cancelled(&state));
}
