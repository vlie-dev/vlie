// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gen_lsp_types::{
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    LanguageKind, Position, Range, TextDocumentContentChangeEvent,
    TextDocumentContentChangePartial, TextDocumentContentChangeWholeDocument,
    TextDocumentIdentifier, TextDocumentItem, Uri, VersionedTextDocumentIdentifier,
};
use salsa::Durability;
use vlie_core::{FileId, Language};
use vlie_ide_symbol_queries::archive::document_archive;
use vlie_lsp_editor_state::document::Located;
use vlie_lsp_session::document::locate;
use vlie_lsp_session::position::Encoding;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::uri;
use vlie_salsa::{
    AvailabilityLevel, Db as _, JarEntry, VfsChange, VlieDatabase, apply_vfs_changes,
};
use vlie_vfs::{FileLanguage, Vfs};

async fn wait_for_snapshots(state: &ServerState) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("background job snapshots settled");
}

fn open_doc(state: &mut ServerState, doc_uri: &Uri, lang: &str, version: i32, text: &str) {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: doc_uri.clone(),
            language_id: LanguageKind::from(lang.to_owned()),
            version,
            text: text.to_owned(),
        },
    });
}

fn close_doc(state: &mut ServerState, doc_uri: &Uri) {
    state.did_close(DidCloseTextDocumentParams {
        text_document: TextDocumentIdentifier {
            uri: doc_uri.clone(),
        },
    });
}

fn change_doc(
    state: &mut ServerState,
    doc_uri: &Uri,
    version: i32,
    content_changes: Vec<TextDocumentContentChangeEvent>,
) -> bool {
    state.did_change(DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            text_document_identifier: TextDocumentIdentifier {
                uri: doc_uri.clone(),
            },
            version,
        },
        content_changes,
    })
}

fn partial_change(
    line: u32,
    start_char: u32,
    end_char: u32,
    text: &str,
) -> TextDocumentContentChangeEvent {
    let range = Range {
        start: Position {
            line,
            character: start_char,
        },
        end: Position {
            line,
            character: end_char,
        },
    };
    TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
        TextDocumentContentChangePartial::new(range, None, text.to_owned()),
    )
}

fn whole_change(text: &str) -> TextDocumentContentChangeEvent {
    TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
        TextDocumentContentChangeWholeDocument {
            text: text.to_owned(),
        },
    )
}

fn emoji_width(encoding: Encoding) -> u32 {
    match encoding {
        Encoding::Utf8 => 4,
        Encoding::Utf16 => 2,
        Encoding::Utf32 => 1,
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

    let mut state = crate::support::state::closed_state();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        tmp.path(),
    );
    state
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    let file = state.workspace.vfs.lookup(&path).unwrap();
    open_doc(
        &mut state,
        &uri::from_path(&path),
        "java",
        1,
        "class Race { int f() { return 1; } }\n",
    );

    let views = state.workspace.vfs.ids_of(file);
    let level = state.workspace.db.availability();
    assert!(state.workspace.diagnostics.lock().is_empty());

    let pull_gen = state.workspace.diagnostics.lock().generation();
    let before = state.capture_surfaces_for_edit(&views);
    assert!(before.is_none());

    let sf = state.workspace.db.lookup_file(file).unwrap();
    let old_report = vlie_analysis::UnitReport {
        unit: sf,
        diagnostics: Arc::from([]),
        elapsed: Duration::ZERO,
        partial: false,
        capped: false,
    };
    let (prepared_id, prepared) = vlie_ide_diagnostic_reports::DiagnosticCache::prepare_report(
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

    let edited: Arc<str> = Arc::from("class Race { int f() { return 1 } }\n");
    assert!(state.set_edited_text(file, &edited, Durability::LOW));
    state.finish_diagnostic_cache_edit(&views, before.as_deref());
    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .get(file, level)
            .is_none()
    );
}

#[tokio::test]
async fn mixed_whole_and_ranged_did_change_with_supplementary_chars_in_all_encodings() {
    struct LangSpec {
        name: &'static str,
        lang_id: &'static str,
        lang: Language,
        initial: &'static str,
        whole: &'static str,
        prefix_cols: u32,
        after_mixed: &'static str,
        after_ranged: &'static str,
    }

    let specs = [
        LangSpec {
            name: "Emoji.java",
            lang_id: "java",
            lang: Language::Java,
            initial: "class Emoji {}\n",
            whole: "class Emoji {\n    String s = \"😀🚀!\";\n}\n",
            prefix_cols: 16,
            after_mixed: "class Emoji {\n    String s = \"😀🎉🧪?\";\n}\n",
            after_ranged: "class Emoji {\n    String s = \"🌟🧪!!\";\n}\n",
        },
        LangSpec {
            name: "Emoji.kt",
            lang_id: "kotlin",
            lang: Language::Kotlin,
            initial: "class Emoji\n",
            whole: "class Emoji {\n    val s = \"😀🚀!\"\n}\n",
            prefix_cols: 13,
            after_mixed: "class Emoji {\n    val s = \"😀🎉🧪?\"\n}\n",
            after_ranged: "class Emoji {\n    val s = \"🌟🧪!!\"\n}\n",
        },
    ];

    for encoding in [Encoding::Utf8, Encoding::Utf16, Encoding::Utf32] {
        let w = emoji_width(encoding);
        for spec in &specs {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let path = root.join(spec.name);
            std::fs::write(&path, spec.initial).unwrap();

            let mut state = crate::support::state::closed_state();
            state.encoding = encoding;
            state
                .delivery
                .configure(state.client.filter(), state.encoding);
            vlie_workspace::bootstrap_workspace(
                &mut state.workspace.db,
                &mut state.workspace.vfs,
                &root,
            );
            let primary = state.workspace.vfs.lookup(&path).unwrap();
            let extra_view = state.workspace.vfs.add_view(primary);
            apply_vfs_changes(
                &mut state.workspace.db,
                &[VfsChange::create(
                    extra_view,
                    Arc::from(spec.initial),
                    spec.lang,
                    vlie_core::logical_path(&path),
                    Durability::MEDIUM,
                )],
            );

            let doc_uri = uri::from_path(&path);
            open_doc(&mut state, &doc_uri, spec.lang_id, 1, spec.initial);
            wait_for_snapshots(&state).await;

            // Mixed WholeDocument + two sequential ranged Partial edits across 4-byte UTF-8 /
            // surrogate-pair UTF-16 supplementary emoji in one `didChange` notification.
            let p = spec.prefix_cols;
            let mixed_ok = change_doc(
                &mut state,
                &doc_uri,
                2,
                vec![
                    whole_change(spec.whole),
                    partial_change(1, p + w, p + 2 * w, "🎉🧪"),
                    partial_change(1, p + 3 * w, p + 3 * w + 1, "?"),
                ],
            );
            assert!(mixed_ok, "{encoding:?} {}", spec.name);
            assert_eq!(state.open_document(&path).unwrap().version, 2);
            assert_eq!(
                state.overlay_text(primary).as_deref(),
                Some(spec.after_mixed)
            );
            for view_id in [primary, extra_view] {
                let text = state.workspace.db.lookup_file(view_id).unwrap();
                assert_eq!(text.content(&state.workspace.db).as_ref(), spec.after_mixed);
            }

            // Pure ranged Partial edits (exercises `edit_one_body` incremental body reparse on
            // primary and VfsChange synchronization across compilation views).
            let ranged_ok = change_doc(
                &mut state,
                &doc_uri,
                3,
                vec![
                    partial_change(1, p, p + 2 * w, "🌟"),
                    partial_change(1, p + 2 * w, p + 2 * w + 1, "!!"),
                ],
            );
            assert!(ranged_ok, "{encoding:?} {}", spec.name);
            assert_eq!(state.open_document(&path).unwrap().version, 3);
            for view_id in [primary, extra_view] {
                let text = state.workspace.db.lookup_file(view_id).unwrap();
                assert_eq!(
                    text.content(&state.workspace.db).as_ref(),
                    spec.after_ranged
                );
            }
        }
    }
}

#[tokio::test]
async fn did_change_rejects_non_increasing_versions_and_reversed_ranges_with_error_logs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Checks.java");
    let initial = "class Checks {\n    int n = 1;\n}\n";

    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut state = ServerState::new(client);
    let doc_uri = uri::from_path(&path);
    let lib_uri = uri::library("01010101010101010101010101010101/p/A.java");

    assert!(change_doc(
        &mut state,
        &lib_uri,
        1,
        vec![whole_change("ignored")]
    ));
    assert!(change_doc(
        &mut state,
        &doc_uri,
        1,
        vec![whole_change("ignored")]
    ));

    open_doc(&mut state, &doc_uri, "java", 5, initial);
    wait_for_snapshots(&state).await;
    let file = state.open_file(&doc_uri).unwrap();

    for bad_version in [5, 4] {
        let accepted = change_doc(
            &mut state,
            &doc_uri,
            bad_version,
            vec![whole_change("class Checks { int broken; }\n")],
        );
        assert!(accepted);
        assert_eq!(state.open_document(&path).unwrap().version, 5);
        assert_eq!(state.overlay_text(file).as_deref(), Some(initial));
        let log = wire
            .until(|m| m["method"] == "window/logMessage" && m["params"]["type"] == 1)
            .await;
        let msg = log["params"]["message"].as_str().unwrap();
        assert!(msg.contains(&format!("version {bad_version} (current version 5)")));
    }

    let reversed_ok = change_doc(
        &mut state,
        &doc_uri,
        6,
        vec![partial_change(1, 8, 4, "bad")],
    );
    assert!(!reversed_ok);
    assert_eq!(state.open_document(&path).unwrap().version, 5);
    assert_eq!(state.overlay_text(file).as_deref(), Some(initial));
    let log = wire
        .until(|m| m["method"] == "window/logMessage" && m["params"]["type"] == 1)
        .await;
    assert!(
        log["params"]["message"]
            .as_str()
            .unwrap()
            .contains("reversed range")
    );
}

#[tokio::test]
async fn did_open_ignores_extracted_library_paths_and_adds_unindexed_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let lib_root = root.join("extracted-libs");
    let archive = document_archive(&JarEntry::jdk_companion("rt.jar".into(), [7; 16]));
    let extracted_copy = lib_root.join(&archive).join("java/util/List.java");
    std::fs::create_dir_all(extracted_copy.parent().unwrap()).unwrap();
    std::fs::write(
        &extracted_copy,
        "package java.util;\npublic interface List {}\n",
    )
    .unwrap();

    let workspace_dir = root.join("ws");
    std::fs::create_dir_all(&workspace_dir).unwrap();
    std::fs::write(workspace_dir.join("Existing.java"), "class Existing {}\n").unwrap();

    let mut state = crate::support::state::closed_state();
    state.library_root = lib_root;

    let vlie_lib_uri = uri::library(&format!("{archive}/java/util/List.java"));
    let extracted_uri = uri::from_path(&extracted_copy);
    let existing_uri = uri::from_path(&workspace_dir.join("Existing.java"));
    let unindexed_uri = uri::from_path(&workspace_dir.join("Scratch.kt"));

    assert!(matches!(locate(&state, &vlie_lib_uri), Located::Library(_)));
    assert!(matches!(
        locate(&state, &extracted_uri),
        Located::Library(_)
    ));
    assert!(matches!(locate(&state, &unindexed_uri), Located::Nothing));
    assert_eq!(
        state.workspace.db.availability(),
        AvailabilityLevel::Lexical
    );

    for ignored_uri in [&vlie_lib_uri, &extracted_uri] {
        open_doc(&mut state, ignored_uri, "java", 1, "class Clash {}\n");
        assert!(state.open_file(ignored_uri).is_none());
    }
    assert!(state.open.is_empty() && state.workspace.vfs.lookup(&extracted_copy).is_none());
    assert_eq!(
        state.workspace.db.availability(),
        AvailabilityLevel::Lexical
    );

    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &workspace_dir,
    );
    state.workspace.layout = report.layout;
    assert!(matches!(locate(&state, &existing_uri), Located::File(_)));

    let store = vlie_item_tree::persist::open_workspace_store(
        &workspace_dir,
        &vlie_ide_workspace_indexes::workspace_indexes(),
    )
    .unwrap();
    state
        .workspace
        .usages
        .add_store(&workspace_dir, store.clone(), Vec::new());

    open_doc(
        &mut state,
        &unindexed_uri,
        "kotlin",
        1,
        "class Scratch { val x = 1 }\n",
    );
    wait_for_snapshots(&state).await;

    let scratch_id = state.open_file(&unindexed_uri).unwrap();
    assert!(
        state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .contains(&scratch_id)
    );
    let covered = vlie_test_mocks::usages::covered(
        &state.workspace.usages,
        &[store],
        &[(scratch_id, state.workspace.vfs.file_path(scratch_id))],
    );
    assert_eq!(covered, [vec![scratch_id]]);
}

#[tokio::test]
async fn did_close_skips_gc_sweep_when_snapshot_is_held_and_sweeps_when_zero() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (first, second) = (root.join("First.java"), root.join("Second.java"));
    std::fs::write(&first, "class First {}\n").unwrap();
    std::fs::write(&second, "class Second {}\n").unwrap();

    let mut state = crate::support::state::closed_state();
    vlie_workspace::bootstrap_workspace(&mut state.workspace.db, &mut state.workspace.vfs, &root);
    let first_id = state.workspace.vfs.lookup(&first).unwrap();
    let second_id = state.workspace.vfs.lookup(&second).unwrap();
    for (path, id, text) in [
        (&first, first_id, "class First {}\n"),
        (&second, second_id, "class Second {}\n"),
    ] {
        open_doc(&mut state, &uri::from_path(path), "java", 1, text);
        wait_for_snapshots(&state).await;
        // Align DB durability to MEDIUM with identical disk text so `set_disk_text` performs
        // zero writes, isolating the `outstanding_snapshots() == 0` sweep branch.
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::modify(id, Arc::from(text), Durability::MEDIUM)],
        );
    }

    let held_snapshot = state.snapshot();
    assert_eq!(state.workspace.db.outstanding_snapshots(), 1);
    let mutations_before_held = state.workspace.db_mutations;
    close_doc(&mut state, &uri::from_path(&first));
    assert_eq!(state.workspace.db_mutations, mutations_before_held);
    drop(held_snapshot);
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);

    let mutations_before_free = state.workspace.db_mutations;
    close_doc(&mut state, &uri::from_path(&second));
    assert_eq!(state.workspace.db_mutations, mutations_before_free + 1);
}

#[tokio::test]
async fn did_close_handles_library_uris_aliases_peer_overlays_deleted_and_oversized() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let lib_root = root.join("libs");
    let archive = document_archive(&JarEntry::jdk_companion("rt.jar".into(), [3; 16]));
    let lib_rel = format!("{archive}/pkg/Lib.kt");
    let extracted = lib_root.join(&lib_rel);
    std::fs::create_dir_all(extracted.parent().unwrap()).unwrap();
    std::fs::write(&extracted, "package pkg\nclass Lib\n").unwrap();

    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let (shared_path, deleted_path, large_path) = (
        ws.join("Shared.java"),
        ws.join("Gone.kt"),
        ws.join("Large.java"),
    );
    std::fs::write(&shared_path, "class Shared { int disk = 0; }\n").unwrap();
    std::fs::write(&deleted_path, "class Gone\n").unwrap();
    std::fs::write(&large_path, "class Large {}\n").unwrap();

    let mut state = crate::support::state::closed_state();
    state.library_root = lib_root;
    state.workspace.vfs = Vfs::new().with_max_file_size(32);
    vlie_workspace::bootstrap_workspace(&mut state.workspace.db, &mut state.workspace.vfs, &ws);

    // 1. Closing `vlie-lib:` and extracted library copy URIs clears semantic, completion,
    // and library caches without mutating VFS or Salsa inputs.
    let vlie_lib_uri = uri::library(&lib_rel);
    let lib_key = uri::library_path(&vlie_lib_uri).unwrap();
    let lib_token_id = state.semantic.store(&vlie_lib_uri, vec![1, 2, 3, 4, 5]);
    let lib_ticket = state.completions.begin(&vlie_lib_uri);
    state.library.serve(lib_key.clone(), 99);
    assert!(state.library.contains_key(&lib_key));
    let mutations_before = state.workspace.db_mutations;
    close_doc(&mut state, &vlie_lib_uri);
    assert!(
        state
            .semantic
            .previous(&vlie_lib_uri, &lib_token_id)
            .is_none()
    );
    assert!(lib_ticket.cancel.is_cancelled() && state.library.is_empty());
    assert_eq!(state.workspace.db_mutations, mutations_before);

    let extracted_uri = uri::from_path(&extracted);
    let ext_token_id = state.semantic.store(&extracted_uri, vec![5, 4, 3, 2, 1]);
    let ext_ticket = state.completions.begin(&extracted_uri);
    close_doc(&mut state, &extracted_uri);
    assert!(
        state
            .semantic
            .previous(&extracted_uri, &ext_token_id)
            .is_none()
    );
    assert!(ext_ticket.cancel.is_cancelled());
    assert_eq!(state.workspace.db_mutations, mutations_before);

    // 2. Closing one URI alias or connection when another still holds an overlay preserves text.
    let shared_id = state.workspace.vfs.lookup(&shared_path).unwrap();
    let canonical_uri = uri::from_path(&shared_path);
    open_doc(
        &mut state,
        &canonical_uri,
        "java",
        1,
        "class Shared { int mine = 1; }\n",
    );
    wait_for_snapshots(&state).await;

    #[cfg(unix)]
    {
        let alias_dir = root.join("alias");
        std::os::unix::fs::symlink(&ws, &alias_dir).unwrap();
        let alias_uri = uri::from_path(&alias_dir.join("Shared.java"));
        open_doc(
            &mut state,
            &alias_uri,
            "java",
            2,
            "class Shared { int mine = 1; }\n",
        );
        wait_for_snapshots(&state).await;
        assert_eq!(state.open.len(), 2);
        close_doc(&mut state, &alias_uri);
        assert_eq!(state.open.len(), 1);
        assert!(state.workspace.vfs.has_overlay(shared_id));
    }

    let peer_text: Arc<str> = Arc::from("class Shared { int peer = 2; }\n");
    state.workspace.overlays.set(
        state.connection_id + 1,
        shared_path.clone(),
        peer_text.clone(),
        vlie_lsp_editor_state::overlays::Document {
            uri: canonical_uri.clone(),
            version: 1,
            encoding: Encoding::Utf16,
        },
    );
    let internal_before = state.workspace.internal_changes;
    close_doc(&mut state, &canonical_uri);
    assert!(state.open.is_empty() && state.workspace.vfs.has_overlay(shared_id));
    assert_eq!(state.workspace.internal_changes, internal_before + 1);
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(shared_id)
            .unwrap()
            .content(&state.workspace.db),
        &peer_text
    );
    state
        .workspace
        .overlays
        .remove(state.connection_id + 1, &shared_path);

    // 3. Closing a deleted-on-disk file retires it from Salsa, Workspace::files, and usage stores.
    let gone_id = state.workspace.vfs.lookup(&deleted_path).unwrap();
    let store = vlie_item_tree::persist::open_workspace_store(
        &ws,
        &vlie_ide_workspace_indexes::workspace_indexes(),
    )
    .unwrap();
    state
        .workspace
        .usages
        .add_store(&ws, store.clone(), vec![gone_id]);
    let gone_uri = uri::from_path(&deleted_path);
    open_doc(
        &mut state,
        &gone_uri,
        "kotlin",
        1,
        "class Gone { val unsaved = 1 }\n",
    );
    wait_for_snapshots(&state).await;
    std::fs::remove_file(&deleted_path).unwrap();
    state.workspace.scanning_sources = true;
    close_doc(&mut state, &gone_uri);
    state.workspace.scanning_sources = false;
    assert!(
        state
            .workspace
            .synced_while_indexing
            .contains(&deleted_path)
    );
    assert!(state.workspace.db.lookup_file(gone_id).is_none());
    assert!(
        !state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .contains(&gone_id)
    );
    let covered = vlie_test_mocks::usages::covered(
        &state.workspace.usages,
        &[store],
        &[(gone_id, deleted_path.as_path())],
    );
    assert_eq!(covered, [Vec::<FileId>::new()]);

    // 4. Closing an oversized file on disk (`TooLarge`) resets DB text to empty at MEDIUM.
    let large_id = state.workspace.vfs.lookup(&large_path).unwrap();
    let large_uri = uri::from_path(&large_path);
    open_doc(&mut state, &large_uri, "java", 1, "class Large {}\n");
    wait_for_snapshots(&state).await;
    std::fs::write(
        &large_path,
        "class Large { String payload = \"exceeds thirty two byte limit\"; }\n",
    )
    .unwrap();
    close_doc(&mut state, &large_uri);
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(large_id)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        ""
    );
    assert_eq!(
        state.workspace.db.file_durability(large_id),
        Some(Durability::MEDIUM)
    );
    assert!(
        state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .contains(&large_id)
    );
}

#[tokio::test]
async fn reapply_open_documents_restores_overlays_across_multi_view_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for sub in [".vlie", "shared"] {
        std::fs::create_dir_all(root.join(sub)).unwrap();
    }
    let model = serde_json::json!({
        "version": 2,
        "modules": [{
            "id": ":kmp",
            "path": ".",
            "source_roots": [{"path": "shared", "kind": "source", "language": "kotlin"}],
            "compilations": [
                {"name": "common", "source_roots": ["shared"], "scopes": ["compile"]},
                {"name": "jvm", "source_roots": ["shared"], "scopes": ["compile"]}
            ],
            "dependencies": []
        }]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let existing_kt = root.join("shared/Multi.kt");
    std::fs::write(&existing_kt, "class Multi { val disk = 0 }\n").unwrap();

    let mut state = crate::support::state::closed_state();
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &root,
    );
    state.workspace.layout = report.layout;

    let unsaved_kt = root.join("shared/Unsaved.kt");
    for (path, text) in [
        (&existing_kt, "class Multi { val overlay = 1 }\n"),
        (&unsaved_kt, "class Unsaved { val overlay = 2 }\n"),
    ] {
        open_doc(&mut state, &uri::from_path(path), "kotlin", 1, text);
    }
    wait_for_snapshots(&state).await;

    let mut fresh_db = VlieDatabase::new();
    let mut fresh_vfs = Vfs::new();
    let fresh_report = vlie_workspace::bootstrap_workspace(&mut fresh_db, &mut fresh_vfs, &root);
    for (path, text) in [
        (&existing_kt, "class Multi { val overlay = 1 }\n"),
        (&unsaved_kt, "class Unsaved { val overlay = 2 }\n"),
    ] {
        let id = fresh_vfs.intern_file(path, FileLanguage::Kotlin);
        fresh_vfs.set_overlay(id, Arc::from(text));
    }
    state.workspace.db = fresh_db;
    state.workspace.vfs = fresh_vfs;
    state.workspace.layout = fresh_report.layout;

    state.reapply_open_documents();

    for (path, expected_text) in [
        (Path::new(&existing_kt), "class Multi { val overlay = 1 }\n"),
        (
            Path::new(&unsaved_kt),
            "class Unsaved { val overlay = 2 }\n",
        ),
    ] {
        let open_id = state.open_document(path).unwrap().file;
        let views = state.workspace.vfs.ids_of(open_id);
        assert_eq!(views.len(), 2, "{}", path.display());
        let ws_files = state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db);
        for view in views {
            assert!(ws_files.contains(&view));
            assert_eq!(
                state
                    .workspace
                    .db
                    .lookup_file(view)
                    .unwrap()
                    .content(&state.workspace.db)
                    .as_ref(),
                expected_text
            );
            assert_eq!(
                state.workspace.db.file_durability(view),
                Some(Durability::LOW)
            );
        }
    }
}

/// A closed library document, by its `vlie-lib` URI or as an extracted
/// copy, drops its semantic tokens, though it was never in `open`.
#[test]
fn a_closed_library_document_forgets_its_semantic_tokens() {
    let mut state = crate::support::state::closed_state();
    state.library_root = PathBuf::from("/cache/vlie/library");
    let library = uri::library("0a1b/java/lang/String.java");
    let copy = uri::from_path(&state.library_root.join("0a1b/java/lang/String.java"));
    state.semantic.store(&library, Vec::new());
    state.semantic.store(&copy, Vec::new());
    state.did_close(DidCloseTextDocumentParams {
        text_document: TextDocumentIdentifier { uri: library },
    });
    state.did_close(DidCloseTextDocumentParams {
        text_document: TextDocumentIdentifier { uri: copy },
    });
    assert_eq!(state.semantic.len(), 0);
}

/// A library document served or tokenized under one spelling of its
/// `vlie-lib` URI is forgotten when closed under the other.
#[test]
fn a_library_document_closes_under_either_spelling() {
    let written = Uri::from("vlie-lib:///0a1b/java/lang/String.java");
    let omitted = Uri::from("vlie-lib:/0a1b/java/lang/String.java");
    for (opened, closed) in [(&written, &omitted), (&omitted, &written)] {
        let mut state = crate::support::state::closed_state();
        state.semantic.store(opened, Vec::new());
        let path = uri::library_path(opened).unwrap();
        state.library.serve(path, 1);
        state.did_close(DidCloseTextDocumentParams {
            text_document: TextDocumentIdentifier {
                uri: closed.clone(),
            },
        });
        assert_eq!(state.semantic.len(), 0, "{opened:?}");
        assert_eq!(state.library.len(), 0, "{opened:?}");
    }
}

/// Opening and closing a document start collections; a duplicate unchanged
/// open starts none.
#[tokio::test]
async fn document_open_and_close_collect_usages() {
    const KIND: &str = "usage collection";
    let mut state = crate::support::state::closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    vlie_lsp_session::usages::collect(&mut state);
    let started = crate::support::state::jobs_started(&state, KIND);
    let doc_uri = uri::from_path(Path::new("/w/New.java"));

    open_doc(&mut state, &doc_uri, "java", 1, "class New {}\n");
    assert_eq!(
        crate::support::state::jobs_started(&state, KIND),
        started + 1
    );
    assert!(state.workspace.usages.is_running());

    open_doc(&mut state, &doc_uri, "java", 1, "class New {}\n");
    assert_eq!(
        crate::support::state::jobs_started(&state, KIND),
        started + 1
    );

    state.did_close(DidCloseTextDocumentParams {
        text_document: TextDocumentIdentifier { uri: doc_uri },
    });
    assert_eq!(
        crate::support::state::jobs_started(&state, KIND),
        started + 2
    );
    assert!(state.workspace.usages.is_running());
}
