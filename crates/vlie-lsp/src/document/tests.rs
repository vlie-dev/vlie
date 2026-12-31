// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{TextDocumentContentChangeEvent, TextDocumentIdentifier, Uri};

use super::*;

fn close(state: &mut ServerState, uri: gen_lsp_types::Uri) {
    state.did_close(DidCloseTextDocumentParams {
        text_document: TextDocumentIdentifier { uri },
    });
}

#[test]
fn an_extracted_copy_names_its_document_path() {
    let root = Path::new("/cache/vlie/library");
    let copy = root.join("0a1b/java/util/Map.java");
    assert_eq!(
        extracted_document_path(root, &copy).as_deref(),
        Some("0a1b/java/util/Map.java")
    );
    assert_eq!(extracted_document_path(root, Path::new("/w/A.java")), None);
    assert_eq!(extracted_document_path(root, root), None);
}

/// A closed library document, by its `vlie-lib` URI or as an extracted
/// copy, drops its semantic tokens, though it was never in `open`.
#[test]
fn a_closed_library_document_forgets_its_semantic_tokens() {
    let mut state = ServerState::for_test();
    state.library_root = PathBuf::from("/cache/vlie/library");
    let library = uri::library("0a1b/java/lang/String.java");
    let copy = uri::from_path(&state.library_root.join("0a1b/java/lang/String.java"));
    state.semantic.store(&library, Vec::new());
    state.semantic.store(&copy, Vec::new());
    close(&mut state, library);
    close(&mut state, copy);
    assert_eq!(state.semantic.len(), 0);
}

/// A library document served or tokenized under one spelling of its
/// `vlie-lib` URI is forgotten when closed under the other.
#[test]
fn a_library_document_closes_under_either_spelling() {
    let written = Uri::from("vlie-lib:///0a1b/java/lang/String.java");
    let omitted = Uri::from("vlie-lib:/0a1b/java/lang/String.java");
    for (opened, closed) in [(&written, &omitted), (&omitted, &written)] {
        let mut state = ServerState::for_test();
        state.semantic.store(opened, Vec::new());
        let path = uri::library_path(opened).unwrap();
        state.library.serve(path, 1);
        close(&mut state, closed.clone());
        assert_eq!(state.semantic.len(), 0, "{opened:?}");
        assert_eq!(state.library.len(), 0, "{opened:?}");
    }
}

fn open(state: &mut ServerState, path: &str, text: &str) {
    state.did_open(DidOpenTextDocumentParams {
        text_document: gen_lsp_types::TextDocumentItem {
            uri: uri::from_path(Path::new(path)),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: text.to_owned(),
        },
    });
}

/// Opening and closing a document start collections; a duplicate unchanged
/// open starts none.
#[tokio::test]
async fn document_open_and_close_collect_usages() {
    const KIND: &str = "usage collection";
    let mut state = ServerState::for_test();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    crate::usages::collect(&mut state);
    let started = state.workspace.jobs.started(KIND);

    open(&mut state, "/w/New.java", "class New {}\n");
    assert_eq!(state.workspace.jobs.started(KIND), started + 1);
    assert!(state.workspace.usages.is_running());

    open(&mut state, "/w/New.java", "class New {}\n");
    assert_eq!(state.workspace.jobs.started(KIND), started + 1);

    close(&mut state, uri::from_path(Path::new("/w/New.java")));
    assert_eq!(state.workspace.jobs.started(KIND), started + 2);
    assert!(state.workspace.usages.is_running());
}

/// REQ-8271: opening a file with the exact decoded text clears its Salsa
/// undecodable record, and closing it restores the record from disk even
/// when the decoded text is identical.
#[tokio::test]
async fn did_open_clears_and_did_close_restores_undecodable_for_identical_text() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("BadBytes.java");
    std::fs::write(&path, b"class BadBytes { /* \xFF */ }\n").unwrap();

    let mut state = ServerState::for_test();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        tmp.path(),
    );
    let file = state.workspace.vfs.lookup(&path).unwrap();
    let disk_sf = state.workspace.db.lookup_file(file).unwrap();
    let initial_undecodable = disk_sf.undecodable(&state.workspace.db);
    assert!(
        initial_undecodable.is_some(),
        "bootstrap must record undecodable disk bytes"
    );
    let decoded_text = disk_sf.content(&state.workspace.db).to_string();
    assert!(decoded_text.contains('\u{FFFD}'));

    let doc_uri = uri::from_path(&path);
    state.did_open(DidOpenTextDocumentParams {
        text_document: gen_lsp_types::TextDocumentItem {
            uri: doc_uri.clone(),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: decoded_text.clone(),
        },
    });
    let after_open = state.workspace.db.lookup_file(file).unwrap();
    assert_eq!(
        after_open.content(&state.workspace.db).as_ref(),
        decoded_text
    );
    assert_eq!(
        after_open.undecodable(&state.workspace.db),
        None,
        "didOpen must clear undecodable even when decoded text is identical"
    );

    close(&mut state, doc_uri);
    let after_close = state.workspace.db.lookup_file(file).unwrap();
    assert_eq!(
        after_close.content(&state.workspace.db).as_ref(),
        decoded_text
    );
    assert_eq!(
        after_close.undecodable(&state.workspace.db),
        initial_undecodable,
        "didClose must restore undecodable from disk even when decoded text is identical"
    );
}

/// Opening a lazy file whose disk bytes contain undecodable sequences with the
/// identical decoded text clears undecodable, transitions the input to loaded,
/// and marks the open as mutated so cross-file/document refresh runs.
#[tokio::test]
async fn did_open_on_lazy_file_with_identical_decoded_text_clears_undecodable_and_refreshes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = Vfs::canonical_path(&tmp.path().join("LazyBadBytes.java"));
    std::fs::write(&path, b"class LazyBadBytes { /* \xFF */ }\n").unwrap();
    let decoded_text = "class LazyBadBytes { /* \u{FFFD} */ }\n";
    let hash = vlie_common::ContentHash::of(decoded_text);

    let mut state = ServerState::for_test();
    let (disk_tx, _disk_rx) = vlie_vfs::disk_channel(8);
    let file = state
        .workspace
        .vfs
        .intern_lazy(&path, vlie_vfs::FileLanguage::Java, hash, None)
        .unwrap();
    vlie_workspace::intern_lazy_into_db(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        file,
        hash,
        disk_tx,
    )
    .unwrap();
    let ws = vlie_salsa::Workspace::new(&state.workspace.db, Arc::from([file]));
    state.workspace.db.set_workspace(ws);

    // Load the lazy file first so its cached undecodable diagnostic exists.
    let lazy_sf = state.workspace.db.lookup_file(file).unwrap();
    let initial_undecodable = lazy_sf.undecodable(&state.workspace.db);
    assert!(initial_undecodable.is_some());
    assert!(lazy_sf.text(&state.workspace.db).is_lazy());

    let doc_uri = uri::from_path(&path);
    state.did_open(DidOpenTextDocumentParams {
        text_document: gen_lsp_types::TextDocumentItem {
            uri: doc_uri.clone(),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: decoded_text.to_string(),
        },
    });
    let after_open = state.workspace.db.lookup_file(file).unwrap();
    assert!(!after_open.text(&state.workspace.db).is_lazy());
    assert_eq!(after_open.undecodable(&state.workspace.db), None);
    assert_eq!(
        after_open.content(&state.workspace.db).as_ref(),
        decoded_text
    );

    close(&mut state, doc_uri);
    let after_close = state.workspace.db.lookup_file(file).unwrap();
    assert_eq!(
        after_close.undecodable(&state.workspace.db),
        initial_undecodable
    );
}

/// REQ-8799: a failed disk reload on `didClose` (such as a permission error
/// or non-file read failure) must not remove the live file from Salsa or
/// overwrite it with stale cached or empty text.
#[tokio::test]
async fn did_close_preserves_live_file_when_disk_reload_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Live.java");
    std::fs::write(&path, "class Live { int stale; }\n").unwrap();

    let mut state = ServerState::for_test();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        tmp.path(),
    );
    let file = state.workspace.vfs.lookup(&path).unwrap();

    let doc_uri = uri::from_path(&path);
    let edited = "class Live { int edited; }\n";
    state.did_open(DidOpenTextDocumentParams {
        text_document: gen_lsp_types::TextDocumentItem {
            uri: doc_uri.clone(),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: edited.to_owned(),
        },
    });

    // Replace the file with a directory so reading fails with a non-NotFound error.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    close(&mut state, doc_uri);
    assert!(!state.workspace.vfs.is_deleted(file));
    let kept = state
        .workspace
        .db
        .lookup_file(file)
        .expect("failed reload must not delete live file from Salsa");
    assert_eq!(
        kept.content(&state.workspace.db).as_ref(),
        edited,
        "failed reload must not silently install stale or empty text"
    );
    assert!(
        state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .contains(&file)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn did_close_preserves_live_file_on_permission_error() {
    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode(PathBuf, u32);
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(self.1));
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("locked");
    std::fs::create_dir(&dir).unwrap();
    let loaded_path = dir.join("Loaded.java");
    let lazy_path = dir.join("Lazy.java");
    std::fs::write(&loaded_path, "class Loaded { int stale; }\n").unwrap();
    std::fs::write(&lazy_path, "class Lazy { int disk; }\n").unwrap();

    let mut state = ServerState::for_test();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        tmp.path(),
    );
    let loaded_id = state.workspace.vfs.lookup(&loaded_path).unwrap();

    // Also register a file whose VFS entry is still Lazy (never loaded from disk).
    let fresh_path = dir.join("Fresh.java");
    let fresh_uri = uri::from_path(&fresh_path);
    let loaded_uri = uri::from_path(&loaded_path);
    let edited_loaded = "class Loaded { int edited; }\n";
    let edited_fresh = "class Fresh { int unsaved; }\n";
    for (doc_uri, text) in [(&loaded_uri, edited_loaded), (&fresh_uri, edited_fresh)] {
        state.did_open(DidOpenTextDocumentParams {
            text_document: gen_lsp_types::TextDocumentItem {
                uri: doc_uri.clone(),
                language_id: gen_lsp_types::LanguageKind::Java,
                version: 1,
                text: text.to_owned(),
            },
        });
    }
    let fresh_id = state.workspace.vfs.lookup(&fresh_path).unwrap();

    let _dir_guard = RestoreMode(dir.clone(), 0o755);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::metadata(&loaded_path).is_err() {
        close(&mut state, loaded_uri);
        close(&mut state, fresh_uri);
        for (id, expected) in [(loaded_id, edited_loaded), (fresh_id, edited_fresh)] {
            assert!(!state.workspace.vfs.is_deleted(id));
            let kept = state
                .workspace
                .db
                .lookup_file(id)
                .expect("permission error must not delete live file from Salsa");
            assert_eq!(kept.content(&state.workspace.db).as_ref(), expected);
        }
    }
    drop(_dir_guard);
}

/// REQ-9856: `reapply_open_documents` reconciles `Workspace::files` for a
/// new file opened before indexing finishes (even if saved after discovery
/// while still open) and for every compilation view of an open document.
#[tokio::test]
async fn reapply_open_documents_reconciles_workspace_files_for_all_views() {
    use salsa::Setter;

    let tmp = tempfile::tempdir().unwrap();
    let existing_path = tmp.path().join("Existing.java");
    std::fs::write(&existing_path, "class Existing {}\n").unwrap();

    let mut state = ServerState::for_test();
    let missed_path = tmp.path().join("Missed.java");
    let missed_text = "class Missed { int broken = ; }\n";
    open(&mut state, missed_path.to_str().unwrap(), missed_text);
    let missed_id = state.workspace.vfs.lookup(&missed_path).unwrap();
    assert!(state.workspace.db.workspace().is_none());
    assert!(state.workspace.db.lookup_file(missed_id).is_some());

    // Discovery runs before Missed.java exists on disk; then it is saved
    // while still open before the scan is installed.
    let reader = state.workspace.vfs.disk_reader();
    let discovered = vlie_workspace::discover_workspace(tmp.path(), &reader);
    std::fs::write(&missed_path, missed_text).unwrap();
    let scan = discovered.read(&reader, || {});
    state.workspace.layout = vlie_workspace::apply_workspace_scan(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        scan,
    )
    .layout;

    assert!(
        !state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .contains(&missed_id),
        "scan alone missed the newly opened file"
    );

    // Also add a secondary compilation view missing from Workspace::files.
    let secondary = state.workspace.vfs.add_view(missed_id);
    let path = vlie_common::logical_path(state.workspace.vfs.file_path(missed_id));
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::create(
            secondary,
            Arc::from(missed_text),
            Language::Java,
            path,
            Durability::LOW,
        )],
    );
    let ws = state.workspace.db.workspace().unwrap();
    let without_open: Arc<[FileId]> = ws
        .files(&state.workspace.db)
        .iter()
        .copied()
        .filter(|&id| id != missed_id && id != secondary)
        .collect();
    ws.set_files(&mut state.workspace.db).to(without_open);

    state.reapply_open_documents();
    let files = state
        .workspace
        .db
        .workspace()
        .unwrap()
        .files(&state.workspace.db);
    assert!(files.contains(&missed_id));
    assert!(files.contains(&secondary));
}

/// REQ-8799: closing a document whose disk file exceeds the VFS size limit
/// removes the overlay, clears the VFS hash, installs empty text in Salsa,
/// keeps the file in the workspace, and recovers its text once the file
/// shrinks back under the limit.
#[tokio::test]
async fn did_close_too_large_installs_empty_text_and_recovers_when_shrunk() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Big.java");
    std::fs::write(&path, "class Big { int a; }\n").unwrap();

    let mut state = ServerState::for_test();
    state.workspace.vfs = vlie_vfs::Vfs::new().with_max_file_size(64);
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        tmp.path(),
    );
    let file = state.workspace.vfs.lookup(&path).unwrap();
    let doc_uri = uri::from_path(&path);

    open(&mut state, path.to_str().unwrap(), "class Big { int b; }\n");
    assert!(state.workspace.vfs.has_overlay(file));

    let huge = format!("class Big {{ /* {} */ }}\n", "x".repeat(128));
    std::fs::write(&path, &huge).unwrap();
    close(&mut state, doc_uri.clone());

    assert!(!state.workspace.vfs.has_overlay(file));
    assert!(!state.workspace.vfs.is_deleted(file));
    assert!(state.workspace.vfs.content_hash(file).is_unknown());
    assert_eq!(state.workspace.vfs.content(file).as_ref(), "");
    let source = state.workspace.db.lookup_file(file).unwrap();
    assert_eq!(source.content(&state.workspace.db).as_ref(), "");
    assert!(
        state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .contains(&file)
    );

    let shrunk = "class Big { int ok; }\n";
    std::fs::write(&path, shrunk).unwrap();
    open(&mut state, path.to_str().unwrap(), "class Big { int c; }\n");
    close(&mut state, doc_uri);
    assert_eq!(
        state.workspace.vfs.content_hash(file),
        vlie_common::ContentHash::of(shrunk)
    );
    assert_eq!(state.workspace.vfs.content(file).as_ref(), shrunk);
    assert_eq!(source.content(&state.workspace.db).as_ref(), shrunk);
}

/// REQ-1033, REQ-8799: an edit holds a document's text at LOW in every
/// compilation view, and closing it onto the same text saved to disk writes
/// it again at MEDIUM in every view, as an internal change.
#[tokio::test]
async fn closing_a_saved_document_holds_every_view_at_medium() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Saved.java");
    std::fs::write(&path, "class Saved {}\n").unwrap();

    let mut state = ServerState::for_test();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        tmp.path(),
    );
    let file = state.workspace.vfs.lookup(&path).unwrap();
    let view = state.workspace.vfs.add_view(file);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::create(
            view,
            state.workspace.vfs.content(file),
            Language::Java,
            vlie_common::logical_path(state.workspace.vfs.file_path(file)),
            Durability::MEDIUM,
        )],
    );
    let durabilities = |state: &ServerState| {
        [file, view].map(|id| state.workspace.db.file_durability(id).unwrap())
    };
    assert_eq!(durabilities(&state), [Durability::MEDIUM; 2]);

    let edited = "class Saved { int edited; }\n";
    open(&mut state, path.to_str().unwrap(), edited);
    assert_eq!(durabilities(&state), [Durability::LOW; 2]);

    std::fs::write(&path, edited).unwrap();
    let before = state.workspace.internal_changes;
    close(&mut state, uri::from_path(&path));
    assert_eq!(durabilities(&state), [Durability::MEDIUM; 2]);
    assert!(state.workspace.internal_changes > before);
    for id in [file, view] {
        let source = state.workspace.db.lookup_file(id).unwrap();
        assert_eq!(source.content(&state.workspace.db).as_ref(), edited);
    }
}

/// REQ-8797: closing a document whose text and durability already match the
/// disk while a job holds a snapshot cancels nothing, so a publish a
/// `didOpen` started, which no debounce starts again, still delivers; the
/// close leaves its sweep to the idle ticker.
#[tokio::test]
async fn closing_an_unchanged_document_cancels_no_running_job() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Unchanged.java");
    let text = "class Unchanged {}\n";
    std::fs::write(&path, text).unwrap();

    let mut state = ServerState::for_test();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        tmp.path(),
    );
    open(&mut state, path.to_str().unwrap(), text);

    // A job's snapshot, held on another thread as a running publish holds
    // one, which a write or a sweep on the main loop would cancel.
    let snapshot = state.workspace.db.clone();
    let (closed, wait) = std::sync::mpsc::channel::<()>();
    let job = std::thread::spawn(move || {
        loop {
            let revision_cancelled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                salsa::Database::unwind_if_revision_cancelled(&snapshot);
            }))
            .is_err();
            if revision_cancelled {
                return true;
            }
            if wait.try_recv().is_ok() {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    });
    let before = state.workspace.internal_changes;
    close(&mut state, uri::from_path(&path));
    let _ = closed.send(());
    assert!(
        !job.join().unwrap(),
        "closing an unchanged document must cancel no snapshot"
    );
    assert_eq!(state.workspace.internal_changes, before);
}

fn partial(start: u32, end: u32, text: &str) -> TextDocumentContentChangeEvent {
    let at = |character| gen_lsp_types::Position { line: 0, character };
    let range = gen_lsp_types::Range {
        start: at(start),
        end: at(end),
    };
    TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
        gen_lsp_types::TextDocumentContentChangePartial::new(range, None, text.to_owned()),
    )
}

/// A malformed range in the middle of one notification cannot apply either
/// its valid prefix or its invalid suffix. A full open resynchronizes it.
#[tokio::test]
async fn review_sync_reversed_range_rejects_the_whole_notification() {
    use crate::guard::tests::Wire;
    use serde_json::json;

    let mut wire = Wire::serve(|_| {});
    wire.initialize_full(json!({"textDocument": {"diagnostic": {}}}))
        .await;
    for (uri, language, text) in [
        ("file:///review/A.java", "java", "class A {}"),
        ("file:///review/B.kt", "kotlin", "class B"),
    ] {
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": uri, "languageId": language, "version": 1, "text": text
            }}),
        )
        .await;
        wire.notify("textDocument/didChange", json!({
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [
                {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "text": "//prefix"},
                {"range": {"start": {"line": 0, "character": 5}, "end": {"line": 0, "character": 1}}, "text": "invalid"}
            ]
        })).await;
        wire.send_request(
            110,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
        assert_eq!(wire.response(110).await["error"]["code"], -32801);
        wire.until(|message| {
            message["method"] == "window/logMessage"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.contains("reversed range"))
        })
        .await;
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": uri, "languageId": language, "version": 3, "text": text
            }}),
        )
        .await;
        wire.send_request(
            111,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
        assert_ne!(wire.response(111).await["error"]["code"], -32801);
    }
}

#[tokio::test]
async fn review_sync_invalid_batch_leaves_version_and_text_untouched() {
    let mut state = ServerState::for_test();
    let path = Path::new("/w/A.java");
    open(&mut state, "/w/A.java", "class A {}");
    state.did_change(DidChangeTextDocumentParams {
        text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
            text_document_identifier: TextDocumentIdentifier {
                uri: uri::from_path(path),
            },
            version: 2,
        },
        content_changes: vec![partial(0, 0, "//"), partial(5, 1, "bad")],
    });
    let document = &state.open[path];
    assert_eq!(document.version, 1);
    let source = state.workspace.db.lookup_file(document.file).unwrap();
    assert_eq!(source.content(&state.workspace.db).as_ref(), "class A {}");
}

/// REQ-8019: every pair and triple of small changes, in any order and
/// overlap, reduces to an edit that turns the original into the text the
/// changes give one by one, with no unchanged character at either end.
#[test]
fn a_batch_of_changes_reduces_to_one_edit() {
    const ORIGINAL: &str = "abcdef";
    let mut choices = Vec::new();
    for start in 0..=6 {
        for end in start..=6 {
            for text in ["", "x", "cd"] {
                choices.push((start, end, text));
            }
        }
    }
    let check = |batch: &[(u32, u32, &str)]| {
        let mut expected = ORIGINAL.to_owned();
        for &(start, end, text) in batch {
            let end = (end as usize).min(expected.len());
            expected.replace_range((start as usize).min(end)..end, text);
        }
        let changes = batch.iter().map(|&(s, e, t)| partial(s, e, t)).collect();
        match coalesce_changes(Encoding::Utf8, ORIGINAL, changes).unwrap() {
            ContentUpdate::Edit { range, inserted } => {
                let range = range.start as usize..range.end as usize;
                let replaced = &ORIGINAL[range.clone()];
                let first = replaced.chars().next().zip(inserted.chars().next());
                let last = replaced.chars().last().zip(inserted.chars().last());
                assert!(first.is_none_or(|(a, b)| a != b), "{batch:?}");
                assert!(last.is_none_or(|(a, b)| a != b), "{batch:?}");
                let mut edited = ORIGINAL.to_owned();
                edited.replace_range(range, &inserted);
                assert_eq!(edited, expected, "{batch:?}");
                assert_ne!(expected, ORIGINAL, "{batch:?}");
            }
            ContentUpdate::Replace(text) => {
                assert_eq!(text, expected, "{batch:?}");
                assert_eq!(expected, ORIGINAL, "{batch:?}");
            }
        }
    };
    for &first in &choices {
        for &second in &choices {
            check(&[first, second]);
            for &third in choices.iter().step_by(7) {
                check(&[first, second, third]);
            }
        }
    }
}

/// REQ-8019: the edit runs from the first changed byte to the last, whatever
/// order and overlap the changes come in.
#[test]
fn the_coalesced_edit_spans_only_changed_bytes() {
    let edit = |range, inserted: &str| ContentUpdate::Edit {
        range,
        inserted: inserted.to_owned(),
    };
    let cases = [
        // Overlapping.
        (
            vec![partial(1, 3, "XY"), partial(2, 4, "Z")],
            edit(1..4, "XZ"),
        ),
        // The later change comes earlier in the text.
        (
            vec![partial(4, 5, "E"), partial(1, 2, "B")],
            edit(1..5, "BcdE"),
        ),
        // An unchanged replacement far from the change.
        (
            vec![partial(0, 1, "a"), partial(4, 5, "E")],
            edit(4..5, "E"),
        ),
        // A reverted change before the one that stays.
        (
            vec![partial(0, 1, "z"), partial(4, 5, "E"), partial(0, 1, "a")],
            edit(4..5, "E"),
        ),
        // One change with unchanged ends.
        (vec![partial(1, 4, "bXd")], edit(2..3, "X")),
    ];
    for (changes, expected) in cases {
        let update = coalesce_changes(Encoding::Utf8, "abcdef", changes.clone()).unwrap();
        assert_eq!(update, expected, "{changes:?}");
    }
}

/// REQ-8796: a batch that leaves the text as it was, and an empty one, write
/// no input and keep the reparse base, but take the notification's version.
#[tokio::test]
async fn an_unchanged_or_empty_batch_writes_nothing() {
    let mut state = ServerState::for_test();
    let path = Path::new("/w/A.java");
    open(&mut state, "/w/A.java", "class A {}\n");
    let change = |state: &mut ServerState, version, content_changes| {
        state.did_change(DidChangeTextDocumentParams {
            text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                text_document_identifier: TextDocumentIdentifier {
                    uri: uri::from_path(path),
                },
                version,
            },
            content_changes,
        });
    };
    change(&mut state, 2, vec![partial(9, 9, " ")]);
    let file = state.open[path].file;
    let source = state.workspace.db.lookup_file(file).unwrap();
    let base = source.reparse_base(&state.workspace.db);
    assert!(base.is_some(), "the edit records a reparse base");
    let revision = salsa::plumbing::current_revision(&state.workspace.db);
    let writes = state.workspace.db_mutations;
    let reverted = vec![partial(0, 1, "k"), partial(0, 1, "c")];
    for (version, batch) in [(3, reverted), (4, Vec::new())] {
        change(&mut state, version, batch);
        assert_eq!(
            salsa::plumbing::current_revision(&state.workspace.db),
            revision
        );
        assert_eq!(state.workspace.db_mutations, writes);
        let kept = source.reparse_base(&state.workspace.db);
        assert_eq!(
            kept.as_ref().map(Arc::as_ptr),
            base.as_ref().map(Arc::as_ptr)
        );
        assert_eq!(&**source.content(&state.workspace.db), "class A { }\n");
        assert_eq!(state.open[path].version, version);
    }
}

#[tokio::test]
async fn stale_document_changes_do_not_replace_newer_text() {
    for name in ["A.java", "A.kt"] {
        let path = PathBuf::from("/w").join(name);
        let mut state = ServerState::for_test();
        open(&mut state, path.to_str().unwrap(), "class A {}");
        let change = |state: &mut ServerState, version, changes| {
            state.did_change(DidChangeTextDocumentParams {
                text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                    text_document_identifier: TextDocumentIdentifier {
                        uri: uri::from_path(&path),
                    },
                    version,
                },
                content_changes: changes,
            });
        };
        let whole = |text: &str| {
            TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                gen_lsp_types::TextDocumentContentChangeWholeDocument {
                    text: text.to_owned(),
                },
            )
        };
        change(&mut state, 3, vec![whole("class Edited {}")]);
        let file = state.open[&path].file;
        let before = state.workspace.db_mutations;
        // The capture wire has no job-result handlers. Install it after
        // the accepted edit so only the stale-change errors reach it.
        let (client, mut wire) = crate::guard::tests::Wire::capture();
        state.client = client;
        change(&mut state, 2, vec![whole("class Old {}")]);
        change(&mut state, 3, vec![partial(6, 12, "Duplicate")]);
        assert_eq!(state.open[&path].version, 3);
        assert_eq!(state.workspace.db_mutations, before);
        let source = state.workspace.db.lookup_file(file).unwrap();
        assert_eq!(
            source.content(&state.workspace.db).as_ref(),
            "class Edited {}"
        );
        for version in [2, 3] {
            let logged = wire
                .until(|message| {
                    message["method"] == "window/logMessage"
                        && message["params"]["message"]
                            .as_str()
                            .is_some_and(|text| text.contains("ignored a document change"))
                })
                .await;
            assert_eq!(logged["params"]["type"], 1);
            let message = logged["params"]["message"].as_str().unwrap();
            assert!(message.contains(&format!("version {version} (current version 3)")));
            assert!(message.contains("close and reopen the document"));
        }
    }
}

#[test]
fn an_empty_batch_or_a_whole_document_change_has_no_single_edit() {
    let empty = coalesce_changes(Encoding::Utf8, "ab", Vec::new()).unwrap();
    assert_eq!(empty, ContentUpdate::Replace("ab".to_owned()));
    let whole = TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
        gen_lsp_types::TextDocumentContentChangeWholeDocument {
            text: "cd".to_owned(),
        },
    );
    let applied = coalesce_changes(
        Encoding::Utf8,
        "ab",
        vec![partial(0, 1, "x"), whole, partial(0, 0, "y")],
    )
    .unwrap();
    assert_eq!(applied, ContentUpdate::Replace("ycd".to_owned()));
}

fn tokens_lexed() -> u64 {
    vlie_parser::counters::snapshot()
        .iter()
        .filter(|c| c.name == "tokens_lexed")
        .map(|c| c.value)
        .sum()
}

/// REQ-6215: an LSP single-character ranged `didChange` updates the cached
/// token snapshot instead of re-lexing the whole file and matches a fresh lex
/// and parse, while a whole-document `didChange` clears the base and falls
/// back to a full lex.
#[tokio::test]
async fn did_change_single_character_edit_lexes_only_affected_range_and_matches_fresh() {
    use std::fmt::Write as _;

    let cases = [
        (
            "/w/Big.java",
            gen_lsp_types::LanguageKind::Java,
            Language::Java,
            {
                let mut text = String::from("class Big {\n");
                for i in 0..220 {
                    let _ = writeln!(text, "    int field{i} = {i};");
                }
                text.push_str("    int targetField = 42;\n}\n");
                text
            },
            221u32,
            18u32,
            "x",
        ),
        (
            "/w/Big.kt",
            gen_lsp_types::LanguageKind::from("kotlin"),
            Language::Kotlin,
            {
                let mut text = String::from("class Big {\n");
                for i in 0..220 {
                    let _ = writeln!(text, "    val field{i}: Int = {i}");
                }
                text.push_str("    val targetField: Int = 42\n}\n");
                text
            },
            221u32,
            18u32,
            "x",
        ),
    ];

    for (path_str, language_id, language, initial_text, edit_line, edit_col, replacement) in cases {
        let mut state = ServerState::for_test();
        let path = Path::new(path_str);
        let doc_uri = uri::from_path(path);
        state.did_open(DidOpenTextDocumentParams {
            text_document: gen_lsp_types::TextDocumentItem {
                uri: doc_uri.clone(),
                language_id,
                version: 1,
                text: initial_text.clone(),
            },
        });
        let file = state.open[path].file;
        let source = state.workspace.db.lookup_file(file).unwrap();
        let _ = (
            vlie_parser::queries::lexer_diagnostics(&state.workspace.db, source),
            vlie_parser::queries::diet_cst(&state.workspace.db, source),
            vlie_parser::queries::full_cst(&state.workspace.db, source),
        );
        let full_tokens = vlie_parser::token_cache::TokenSnapshot::lex(
            language,
            Arc::from(initial_text.as_str()),
        )
        .tokens()
        .len() as u64;
        assert!(full_tokens > 1_500, "{path_str}: {full_tokens}");

        // Single-character ranged change on `targetField` -> `targetFielx`.
        let range = gen_lsp_types::Range {
            start: gen_lsp_types::Position {
                line: edit_line,
                character: edit_col,
            },
            end: gen_lsp_types::Position {
                line: edit_line,
                character: edit_col + 1,
            },
        };
        let ranged = TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
            gen_lsp_types::TextDocumentContentChangePartial::new(
                range,
                None,
                replacement.to_owned(),
            ),
        );
        let before = tokens_lexed();
        state.did_change(DidChangeTextDocumentParams {
            text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                text_document_identifier: TextDocumentIdentifier {
                    uri: doc_uri.clone(),
                },
                version: 2,
            },
            content_changes: vec![ranged],
        });
        let lexer_diags = vlie_parser::queries::lexer_diagnostics(&state.workspace.db, source);
        let diet = vlie_parser::queries::diet_cst(&state.workspace.db, source);
        let full = vlie_parser::queries::full_cst(&state.workspace.db, source);
        let delta = tokens_lexed() - before;

        let base = source
            .reparse_base(&state.workspace.db)
            .expect("ranged didChange must keep ReparseBase");
        let base_tokens = base
            .tokens
            .as_ref()
            .expect("ranged didChange must populate ReparseBase::tokens");
        let updated_text = source.content(&state.workspace.db).clone();
        assert_eq!(
            base_tokens.content_hash,
            source.content_hash(&state.workspace.db)
        );
        assert!(
            delta < full_tokens / 10,
            "{path_str}: single-char LSP didChange lexed {delta} tokens out of {full_tokens}"
        );

        let fresh_snap =
            vlie_parser::token_cache::TokenSnapshot::lex(language, updated_text.clone());
        assert_eq!(
            base_tokens.tokens.as_ref(),
            fresh_snap.tokens(),
            "{path_str}"
        );
        assert_eq!(
            base_tokens.offsets.as_ref(),
            fresh_snap.offsets(),
            "{path_str}"
        );
        assert_eq!(lexer_diags.as_ref(), fresh_snap.diagnostics(), "{path_str}");
        assert_eq!(
            diet,
            vlie_parser::parse_text(
                source.path(&state.workspace.db),
                &updated_text,
                language,
                vlie_parser::ParseMode::Diet,
            ),
            "{path_str} diet"
        );
        assert_eq!(
            full,
            vlie_parser::parse_text(
                source.path(&state.workspace.db),
                &updated_text,
                language,
                vlie_parser::ParseMode::Full,
            ),
            "{path_str} full"
        );

        // Whole-document replacement clears ReparseBase and falls back to a full lex.
        let replaced = updated_text.replace("field0", "fieldZ");
        let whole = TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
            gen_lsp_types::TextDocumentContentChangeWholeDocument {
                text: replaced.clone(),
            },
        );
        let before = tokens_lexed();
        state.did_change(DidChangeTextDocumentParams {
            text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                text_document_identifier: TextDocumentIdentifier { uri: doc_uri },
                version: 3,
            },
            content_changes: vec![whole],
        });
        assert!(source.reparse_base(&state.workspace.db).is_none());
        let lexer_diags = vlie_parser::queries::lexer_diagnostics(&state.workspace.db, source);
        let delta = tokens_lexed() - before;
        assert!(
            delta >= full_tokens,
            "{path_str}: whole-document didChange must fall back to full lex (>= {full_tokens}), got {delta}"
        );
        let fresh_replaced =
            vlie_parser::token_cache::TokenSnapshot::lex(language, Arc::from(replaced));
        assert_eq!(
            lexer_diags.as_ref(),
            fresh_replaced.diagnostics(),
            "{path_str}"
        );
    }
}
/// If the diagnostic cache is empty when a `didChange` starts, a concurrent
/// workspace pull worker can insert a report of the old text before
/// `before_db_mutation(Update::DocumentEdit)` bumps the generation.
/// `finish_diagnostic_cache_edit` must clear that raced entry so the next pull
/// analyzes the edited text rather than serving the old report.
#[tokio::test]
async fn empty_cache_edit_clears_report_raced_before_generation_bump() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Race.java");
    std::fs::write(&path, "class Race { int f() { return 1; } }\n").unwrap();

    let mut state = ServerState::for_test();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        tmp.path(),
    );
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let file = state.workspace.vfs.lookup(&path).unwrap();
    open(
        &mut state,
        path.to_str().unwrap(),
        "class Race { int f() { return 1; } }\n",
    );

    let views = state.workspace.vfs.ids_of(file);
    let level = state.workspace.db.availability();
    assert!(state.workspace.diagnostics.lock().is_empty());

    // Step 1: edit starts while cache is empty -> capture returns `None`.
    let pull_gen = state.workspace.diagnostics.lock().generation();
    let before = state.capture_surfaces_for_edit(&views);
    assert!(before.is_none());

    // Step 2: concurrent workspace pull worker inserts old-text report using
    // the pre-edit generation before `before_db_mutation` runs.
    let sf = state.workspace.db.lookup_file(file).unwrap();
    let old_report = vlie_analysis::UnitReport {
        unit: sf,
        diagnostics: Arc::from([]),
        elapsed: std::time::Duration::ZERO,
        partial: false,
        capped: false,
    };
    let (prepared_id, prepared) = vlie_service::diagnostics::DiagnosticCache::prepare_report(
        &state.workspace.db,
        &old_report,
    );
    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .insert_prepared_if_generation(pull_gen, prepared_id, prepared, level)
    );
    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .get(file, level)
            .is_some()
    );

    // Step 3: edit applies `Update::DocumentEdit` and finishes invalidation.
    let edited: Arc<str> = Arc::from("class Race { int f() { return 1 } }\n");
    assert!(state.set_edited_text(file, &edited, Durability::LOW));
    state.finish_diagnostic_cache_edit(&views, before.as_deref());

    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .get(file, level)
            .is_none(),
        "raced report of pre-edit text must be cleared after edit"
    );
}

/// REQ-9883: a ranged edit followed by a syntax answer must not spend time
/// checking declarations for refresh requests that the client cannot receive.
#[tokio::test]
async fn keystroke_without_refresh_support_skips_declaration_hash() {
    use crate::idle::tests::log_queries;
    use vlie_service::document::SyntaxDocument;

    let cases = [
        (
            "/w/A.java",
            "java",
            "class A {\n    int f() {\n        return 1;\n    }\n}\n",
        ),
        (
            "/w/A.kt",
            "kotlin",
            "class A {\n    fun f(): Int {\n        return 1\n    }\n}\n",
        ),
    ];
    let mut redundant = Vec::new();
    for (path, language, original) in cases {
        let mut state = ServerState::for_test();
        // Like `bench lsp`, the client pulls diagnostics but advertises no
        // workspace refresh support.
        state.client.filter().set_client(serde_json::json!({
            "textDocument": {"diagnostic": {}}
        }));
        state
            .delivery
            .configure(state.client.filter(), state.encoding);
        let logs = log_queries(&mut state);
        let path = Path::new(path);
        let doc_uri = uri::from_path(path);
        state.did_open(DidOpenTextDocumentParams {
            text_document: gen_lsp_types::TextDocumentItem {
                uri: doc_uri.clone(),
                language_id: gen_lsp_types::LanguageKind::from(language),
                version: 1,
                text: original.to_owned(),
            },
        });
        let file = state.open[path].file;
        let source = state.workspace.db.lookup_file(file).unwrap();
        let document = SyntaxDocument::File(source);
        let before = vlie_service::folding_ranges(&state.workspace.db, &document);
        assert_eq!(before.len(), 2, "{language}: class and method folds");
        *logs.lock() = Some(Vec::new());

        let at = gen_lsp_types::Position::new(2, 0);
        let range = gen_lsp_types::Range::new(at, at);
        state.did_change(DidChangeTextDocumentParams {
            text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                text_document_identifier: TextDocumentIdentifier { uri: doc_uri },
                version: 2,
            },
            content_changes: vec![
                TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
                    gen_lsp_types::TextDocumentContentChangePartial::new(
                        range,
                        None,
                        " ".to_owned(),
                    ),
                ),
            ],
        });
        let after = vlie_service::folding_ranges(&state.workspace.db, &document);
        assert_eq!(after.len(), before.len(), "{language}");
        for (old, new) in before.iter().zip(&after) {
            assert_eq!(old.kind, new.kind, "{language}");
            assert_eq!(old.range.start(), new.range.start(), "{language}");
            assert_eq!(
                old.range.end() + rowan::TextSize::from(1),
                new.range.end(),
                "{language}"
            );
        }
        let events = logs.lock().take().unwrap();
        if events
            .iter()
            .any(|event| event.contains("file_declaration_hash("))
        {
            redundant.push(language);
        }
    }
    assert!(
        redundant.is_empty(),
        "keystroke recomputed unused declaration hashes: {redundant:?}"
    );
}

/// REQ-9883, REQ-8802: ten ranged edits in a large open document preserve
/// every fold and shift the byte ranges that cross the edit. Release
/// wall-clock budgets belong to the LSP gate.
#[tokio::test]
async fn large_document_keystrokes_preserve_folds() {
    use std::fmt::Write as _;

    use rowan::{TextRange, TextSize};
    use vlie_service::document::SyntaxDocument;

    for (path, language, header, statement, result) in [
        (
            "/w/Profile.java",
            "java",
            "int f",
            "        x += 1;\n",
            "        return x;\n",
        ),
        (
            "/w/Profile.kt",
            "kotlin",
            "fun f",
            "        x += 1\n",
            "        return x\n",
        ),
    ] {
        let mut original = String::from("class Profile {\n");
        for n in 0..200 {
            if language == "java" {
                writeln!(original, "    {header}{n}() {{\n        int x = 0;").unwrap();
            } else {
                writeln!(original, "    {header}{n}(): Int {{\n        var x = 0").unwrap();
            }
            for _ in 0..16 {
                original.push_str(statement);
            }
            original.push_str(result);
            original.push_str("    }\n");
        }
        original.push_str("}\n");
        let line = original.lines().count() / 2 + 5;
        let at =
            TextSize::of(&original[..original.match_indices('\n').nth(line - 1).unwrap().0 + 1]);
        let mut state = ServerState::for_test();
        state
            .client
            .filter()
            .set_client(serde_json::json!({"textDocument": {"diagnostic": {}}}));
        state
            .delivery
            .configure(state.client.filter(), state.encoding);
        let path = Path::new(path);
        let uri = uri::from_path(path);
        state.did_open(DidOpenTextDocumentParams {
            text_document: gen_lsp_types::TextDocumentItem {
                uri: uri.clone(),
                language_id: gen_lsp_types::LanguageKind::from(language),
                version: 1,
                text: original.clone(),
            },
        });
        let source = state
            .workspace
            .db
            .lookup_file(state.open[path].file)
            .unwrap();
        let document = SyntaxDocument::File(source);
        let baseline = vlie_service::folding_ranges(&state.workspace.db, &document);
        assert_eq!(baseline.len(), 201, "{language}");
        vlie_parser::queries::diet_cst(&state.workspace.db, source);
        for key in 0..10 {
            let insert = key % 2 == 0;
            let range = gen_lsp_types::Range::new(
                gen_lsp_types::Position::new(line as u32, 0),
                gen_lsp_types::Position::new(line as u32, if insert { 0 } else { 1 }),
            );
            let change = TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
                gen_lsp_types::TextDocumentContentChangePartial::new(
                    range,
                    None,
                    if insert { " " } else { "" }.to_owned(),
                ),
            );
            state.did_change(DidChangeTextDocumentParams {
                text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                    text_document_identifier: TextDocumentIdentifier { uri: uri.clone() },
                    version: key + 2,
                },
                content_changes: vec![change],
            });
            let parsed = vlie_parser::queries::full_cst(&state.workspace.db, source);
            let folds = vlie_service::folding_ranges(&state.workspace.db, &document);

            assert_eq!(folds.len(), baseline.len(), "{language}: {key}");
            assert_eq!(
                parsed.green().text_len(),
                TextSize::of(original.as_str()) + TextSize::from(u32::from(insert))
            );
            let shift = |offset| {
                if insert && offset >= at {
                    offset + TextSize::from(1)
                } else {
                    offset
                }
            };
            for (old, new) in baseline.iter().zip(folds) {
                assert_eq!(old.kind, new.kind, "{language}: {key}");
                assert_eq!(
                    TextRange::new(shift(old.range.start()), shift(old.range.end())),
                    new.range,
                    "{language}: {key}"
                );
            }
        }
    }
}

/// REQ-9883: typing inside a method or function body followed by a syntax
/// request (`textDocument/foldingRange`) must stay on incremental lexing and
/// body reparsing without purging the allocator or running full-file parses.
#[tokio::test(flavor = "multi_thread")]
async fn keystroke_syntax_answer_does_not_purge_or_reparse_whole_file() {
    use std::fmt::Write as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};

    const CHILD: &str = "VLIE_TEST_KEYSTROKE_WORK";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "document::tests::keystroke_syntax_answer_does_not_purge_or_reparse_whole_file",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    static PURGES: AtomicUsize = AtomicUsize::new(0);
    vlie_common::memory::set_purge(|| {
        PURGES.fetch_add(1, Ordering::SeqCst);
    });

    enum Settled {}
    impl Request for Settled {
        type Params = Value;
        type Result = bool;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/keystrokeSettled");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let parser_count = |name: &str| -> u64 {
        vlie_parser::counters::snapshot()
            .iter()
            .filter(|c| c.name == name)
            .map(|c| c.value)
            .sum()
    };

    let mut wire = crate::guard::tests::Wire::serve(|router| {
        router.request::<Settled, _>(|state, _| {
            let idle = state.workspace.db.outstanding_snapshots() == 0
                && !state.workspace.usages.is_running();
            std::future::ready(Ok(idle))
        });
    });
    wire.initialize_full(json!({"textDocument": {"diagnostic": {}}}))
        .await;

    let mut next_id = 10i64;
    for (uri, language, lang_enum, header, statement, result) in [
        (
            "file:///keystroke/Work.java",
            "java",
            Language::Java,
            "int f",
            "        x += 1;\n",
            "        return x;\n",
        ),
        (
            "file:///keystroke/Work.kt",
            "kotlin",
            Language::Kotlin,
            "fun f",
            "        x += 1\n",
            "        return x\n",
        ),
    ] {
        let mut text = String::from("class Work {\n");
        for n in 0..80 {
            if lang_enum == Language::Java {
                let _ = writeln!(text, "    {header}{n}() {{\n        int x = 0;");
            } else {
                let _ = writeln!(text, "    {header}{n}(): Int {{\n        var x = 0");
            }
            for _ in 0..10 {
                text.push_str(statement);
            }
            text.push_str(result);
            text.push_str("    }\n");
        }
        text.push_str("}\n");
        let total_tokens =
            vlie_parser::token_cache::TokenSnapshot::lex(lang_enum, Arc::from(text.as_str()))
                .tokens()
                .len() as u64;
        // Pick a statement line strictly inside a method/function body near the middle.
        let line = text
            .lines()
            .enumerate()
            .skip(text.lines().count() / 2)
            .find_map(|(idx, line)| line.starts_with("        x += 1").then_some(idx as u32))
            .expect("body line");

        wire.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": language,
                    "version": 1,
                    "text": text,
                }
            }),
        )
        .await;

        // Wait until open-time diagnostics and usage collection settle so only
        // the keystrokes themselves are counted.
        loop {
            let id = next_id;
            next_id += 1;
            wire.send_request(
                id,
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
            let answer = wire.response(id).await;
            if answer.get("result").is_some() {
                break;
            }
            assert_eq!(
                answer["error"]["code"],
                json!(crate::cancellation::SERVER_CANCELLED.0),
                "{language}: {answer}"
            );
        }
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let id = next_id;
                next_id += 1;
                wire.send_request(id, "test/keystrokeSettled", Value::Null)
                    .await;
                let answer = wire.response(id).await;
                if answer["result"] == json!(true) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("background work settled before keystrokes");

        // Warm foldingRange once before measuring keystroke work.
        let warm_id = next_id;
        next_id += 1;
        wire.send_request(
            warm_id,
            "textDocument/foldingRange",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
        let warm = wire.response(warm_id).await;
        let baseline_folds = warm["result"]
            .as_array()
            .expect("warm folding ranges")
            .len();
        assert_eq!(baseline_folds, 81, "{language}");

        let purges_before = PURGES.load(Ordering::SeqCst);
        let files_lexed_before = parser_count("files_lexed");
        let full_parses_before = parser_count("full_parses");
        let diet_parses_before = parser_count("diet_parses");
        let tokens_lexed_before = parser_count("tokens_lexed");

        for key in 0..10i32 {
            let insert = key % 2 == 0;
            let change = if insert {
                json!({
                    "range": {
                        "start": {"line": line, "character": 0},
                        "end": {"line": line, "character": 0}
                    },
                    "text": " "
                })
            } else {
                json!({
                    "range": {
                        "start": {"line": line, "character": 0},
                        "end": {"line": line, "character": 1}
                    },
                    "text": ""
                })
            };
            wire.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": key + 2},
                    "contentChanges": [change]
                }),
            )
            .await;
            let id = next_id;
            next_id += 1;
            wire.send_request(
                id,
                "textDocument/foldingRange",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
            let answer = wire.response(id).await;
            let folds = answer["result"]
                .as_array()
                .unwrap_or_else(|| panic!("{language} key {key}: {answer}"));
            assert_eq!(folds.len(), baseline_folds, "{language} key {key}");
        }

        let purges_delta = PURGES.load(Ordering::SeqCst) - purges_before;
        let files_lexed_delta = parser_count("files_lexed") - files_lexed_before;
        let full_parses_delta = parser_count("full_parses") - full_parses_before;
        let diet_parses_delta = parser_count("diet_parses") - diet_parses_before;
        let tokens_lexed_delta = parser_count("tokens_lexed") - tokens_lexed_before;

        assert_eq!(
            purges_delta, 0,
            "{language}: interactive keystroke syntax requests must not purge the allocator"
        );
        assert_eq!(
            files_lexed_delta, 0,
            "{language}: body keystrokes must not run a full-file lex"
        );
        assert_eq!(
            full_parses_delta, 0,
            "{language}: body keystrokes must not fall back to a full parse"
        );
        assert_eq!(
            diet_parses_delta, 0,
            "{language}: body keystrokes must not fall back to a full diet parse"
        );
        assert!(
            tokens_lexed_delta < total_tokens,
            "{language}: 10 body keystrokes lexed {tokens_lexed_delta} tokens (file has {total_tokens})"
        );
    }
}

#[tokio::test]
async fn did_close_overlay_switch_bumps_internal_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    let mut state = ServerState::for_test();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        dir.path(),
    );
    let file = state.workspace.vfs.lookup(&path).unwrap();
    let canonical = state.workspace.vfs.file_path(file).to_path_buf();
    let doc_uri = uri::from_path(&path);

    let other_text: Arc<str> = Arc::from("class A { int other; }");
    state.workspace.overlays.set(
        state.connection_id + 1,
        canonical,
        other_text.clone(),
        crate::session::overlays::Document {
            uri: doc_uri.clone(),
            version: 1,
            encoding: state.encoding,
        },
    );
    state.did_open(DidOpenTextDocumentParams {
        text_document: gen_lsp_types::TextDocumentItem {
            uri: doc_uri.clone(),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: "class A { int mine; }".to_owned(),
        },
    });
    let internal_before = state.workspace.internal_changes;

    close(&mut state, doc_uri);

    assert_eq!(state.workspace.internal_changes, internal_before + 1);
    assert!(state.workspace.vfs.has_overlay(file));
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(file)
            .unwrap()
            .content(&state.workspace.db),
        &other_text
    );
}

#[cfg(unix)]
#[tokio::test]
async fn did_close_one_symlink_alias_preserves_other_open_alias_overlay() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("A.java");
    let alias = dir.path().join("Alias.java");
    std::fs::write(&real, "class A {}").unwrap();
    std::os::unix::fs::symlink(&real, &alias).unwrap();

    let mut state = ServerState::for_test();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        dir.path(),
    );
    let file = state.workspace.vfs.lookup(&real).unwrap();
    let canonical = state.workspace.vfs.file_path(file).to_path_buf();
    let real_uri = uri::from_path(&real);
    let alias_uri = uri::from_path(&alias);

    for target in [&real_uri, &alias_uri] {
        state.did_open(DidOpenTextDocumentParams {
            text_document: gen_lsp_types::TextDocumentItem {
                uri: target.clone(),
                language_id: gen_lsp_types::LanguageKind::Java,
                version: 1,
                text: "class A { int edited; }".to_owned(),
            },
        });
    }

    close(&mut state, alias_uri);

    assert!(state.workspace.vfs.has_overlay(file));
    assert!(
        state
            .workspace
            .overlays
            .owned(state.connection_id, &canonical)
            .is_some()
    );
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(file)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class A { int edited; }"
    );

    close(&mut state, real_uri);

    assert!(!state.workspace.vfs.has_overlay(file));
    assert!(
        state
            .workspace
            .overlays
            .owned(state.connection_id, &canonical)
            .is_none()
    );
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(file)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        "class A {}"
    );
}
