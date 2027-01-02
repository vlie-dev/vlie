// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace reload contract tests (`ServerState::reload`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem};
use serde_json::{Value, json};
use vlie_lsp_delivery::window::Progress;
use vlie_lsp_session::idle::tick;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::uri;
use vlie_lsp_workspace_indexing::{Classpath, ClasspathResult};
use vlie_salsa::AvailabilityLevel;

use crate::support::state::closed_state;
use crate::support::wire::{ServeWire as _, Wire};

fn open_file(state: &mut ServerState, path: &Path, lang: LanguageKind, text: &str) {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(path),
            language_id: lang,
            version: 7,
            text: text.to_owned(),
        },
    });
}

/// `ServerState::reload()` cancels active indexing progress and classpath
/// warming, invalidates the watcher generation, forgets pending membership
/// waits, clears retained diagnostics/configs/working-sets/usage stores,
/// advances `reloads()` and `internal_changes`, and cancels live snapshots of
/// the replaced database.
#[tokio::test]
async fn reload_cancels_active_indexing_clears_stale_state_and_advances_generations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("ws");
    let store_dir = tmp.path().join("store");
    std::fs::create_dir_all(&root).unwrap();
    let java_path = root.join("A.java");
    std::fs::write(&java_path, "class A {}\n").unwrap();
    std::fs::write(
        root.join(".vlie.toml"),
        "[project]\njava_version = 21\n\n[lint]\nbaseline = \"baseline.jsonl\"\n",
    )
    .unwrap();

    let mut state = closed_state();
    state.roots = vec![root.clone()];
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &root,
    );
    state.workspace.working_sets.push(
        root.clone(),
        report.working_set,
        report.file_modules,
        report.layout.clone_header(),
    );
    state.workspace.layout = report.layout;
    assert!(state.reload_project_configs(|_| true));

    let file = state.workspace.vfs.lookup(&java_path).unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::from_lease(
        vlie_store::Store::open_lease(&store_dir, vlie_store::LeaseKind::Worktree).unwrap(),
        &root,
    );
    state.workspace.usages.add_store(&root, store, vec![file]);
    assert!(state.workspace.usages.has_stores());

    state
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    let unit_report = vlie_analysis::UnitReport {
        unit: state.workspace.db.lookup_file(file).unwrap(),
        diagnostics: Arc::from([]),
        elapsed: Duration::ZERO,
        partial: false,
        capped: false,
    };
    assert!(state.workspace.diagnostics.lock().insert_report(
        &state.workspace.db,
        &unit_report,
        AvailabilityLevel::FullSemantic,
    ));

    let progress = Progress::unreported(state.client.clone());
    state.workspace.indexing = Some(progress.clone());
    state.workspace.scanning_sources = true;
    state.workspace.membership.begin_file_operations();
    let pending_op = state
        .workspace
        .membership
        .wait_for_file_operations()
        .unwrap();

    let old_watch = state.workspace.watch.generation();
    let old_reloads = state.workspace.rebuilds.reloads();
    let old_internal = state.workspace.internal_changes;
    let old_mutations = state.workspace.db_mutations;
    let old_snapshot = state.snapshot();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        entered_tx.send(()).unwrap();
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            loop {
                salsa::Database::unwind_if_revision_cancelled(&old_snapshot);
                std::thread::sleep(Duration::from_millis(1));
            }
        }))
    });
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    state.reload();

    assert!(
        progress.is_cancelled(),
        "reload must cancel active indexing"
    );
    assert!(state.workspace.classpath_prefetch.is_cancelled());
    assert!(!state.workspace.scanning_sources);
    assert!(state.workspace.watch.generation() > old_watch);
    assert_eq!(state.workspace.rebuilds.reloads(), old_reloads + 1);
    assert!(state.workspace.rebuilds.is_building());
    assert!(state.workspace.internal_changes > old_internal);
    assert!(state.workspace.db_mutations > old_mutations);
    assert!(state.workspace.diagnostics.lock().is_empty());
    assert!(state.workspace.project_configs.is_empty());
    assert!(state.workspace.baseline_paths.is_empty());
    assert!(!state.workspace.usages.has_stores());
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_none()
    );
    assert!(pending_op.ready().await.is_err());

    let unwound = reader.join().unwrap();
    assert!(
        unwound
            .expect_err("old snapshot must be cancelled")
            .is::<salsa::Cancelled>()
    );
    assert_eq!(
        state.workspace.db.availability(),
        AvailabilityLevel::Lexical,
        "reload without open overlays starts at Lexical availability"
    );
}

/// `reload()` preserves unsaved open Java and Kotlin editor overlays across the
/// database and VFS replacement, renumbering `state.open` file IDs while
/// discarding closed disk-only files until the new scan lands, and immediately
/// raises availability to `OpenFilesParsed`.
#[tokio::test]
async fn reload_preserves_open_overlays_renumbers_ids_and_reaches_open_files_parsed() {
    let dir = tempfile::tempdir().unwrap();
    let closed_path = dir.path().join("AAA_Closed.java");
    let java_open = dir.path().join("OpenJava.java");
    let kotlin_open = dir.path().join("OpenKotlin.kt");
    std::fs::write(&closed_path, "class AAA_Closed {}\n").unwrap();
    std::fs::write(&java_open, "class OpenJava { int disk = 1; }\n").unwrap();
    std::fs::write(&kotlin_open, "class OpenKotlin { val disk = 1 }\n").unwrap();

    let mut state = closed_state();
    state.roots = vec![dir.path().to_path_buf()];
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        dir.path(),
    );

    let java_overlay = "class OpenJava { int editor = 42; }\n";
    let kotlin_overlay = "class OpenKotlin { val editor = 99 }\n";
    open_file(&mut state, &java_open, LanguageKind::Java, java_overlay);
    open_file(
        &mut state,
        &kotlin_open,
        LanguageKind::from("kotlin"),
        kotlin_overlay,
    );

    let old_java_id = state.open_document(&java_open).unwrap().file;
    let old_kotlin_id = state.open_document(&kotlin_open).unwrap().file;
    assert!(state.workspace.vfs.lookup(&closed_path).is_some());

    state.reload();

    assert!(
        state.workspace.vfs.lookup(&closed_path).is_none(),
        "closed files leave the fresh VFS until the replacement scan installs"
    );
    let new_java_doc = state.open_document(&java_open).unwrap();
    let new_kotlin_doc = state.open_document(&kotlin_open).unwrap();
    assert_eq!(new_java_doc.version, 7);
    assert_eq!(new_kotlin_doc.version, 7);
    // Because `AAA_Closed.java` was ID 0 before reload and only the two open
    // files are interned right after reload, their FileId pair shifts into 0..2.
    assert!(new_java_doc.file.index() < 2 && new_kotlin_doc.file.index() < 2);
    assert_ne!(
        (new_java_doc.file, new_kotlin_doc.file),
        (old_java_id, old_kotlin_id)
    );

    assert_eq!(
        state.workspace.vfs.content(new_java_doc.file).as_ref(),
        java_overlay
    );
    assert_eq!(
        state.workspace.vfs.content(new_kotlin_doc.file).as_ref(),
        kotlin_overlay
    );
    assert_eq!(
        state
            .source_file(new_java_doc.file)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        java_overlay
    );
    assert_eq!(
        state
            .source_file(new_kotlin_doc.file)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        kotlin_overlay
    );
    assert_eq!(
        state.workspace.db.availability(),
        AvailabilityLevel::OpenFilesParsed
    );
}

/// A rootless session reloads cleanly through platform indexing back to
/// `FullSemantic`, while a session with `shutting_down = true` skips archive
/// prefetch warming and idle reclamation after a reload.
#[tokio::test]
async fn reload_handles_rootless_reindex_and_skips_warming_when_shutting_down() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};

    enum ReloadAndCheck {}
    impl Request for ReloadAndCheck {
        type Params = bool;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/reloadCheck");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let mut wire = Wire::serve(|router| {
        router.request::<ReloadAndCheck, _>(|state, do_reload| {
            if do_reload {
                state.reload();
            }
            std::future::ready(Ok(json!({
                "reloads": state.workspace.rebuilds.reloads(),
                "ready": state.workspace.rebuilds.is_ready(),
                "full": state.workspace.db.availability() == AvailabilityLevel::FullSemantic,
            })))
        });
    });
    wire.initialize_full(json!({})).await;
    wire.send_request(1, "test/reloadCheck", json!(true)).await;
    let during = wire.response(1).await["result"].clone();
    assert_eq!(during["reloads"], 1);

    // Wait for the rootless reload's `"indexed 0 files"` trace to confirm
    // platform re-indexing reached `FullSemantic` without any workspace roots.
    wire.until(|m| {
        m["method"] == "$/logTrace"
            && m["params"]["message"]
                .as_str()
                .is_some_and(|s| s.starts_with("indexed 0 files"))
    })
    .await;
    wire.send_request(2, "test/reloadCheck", json!(false)).await;
    assert_eq!(
        wire.response(2).await["result"],
        json!({"reloads": 1, "ready": true, "full": true})
    );

    // When `shutting_down` is true, reload + classpath completion warms no
    // archives and `idle::tick` runs no reclamation actions.
    let mut shutting = closed_state();
    let warmed = Arc::new(parking_lot::Mutex::new(Vec::<PathBuf>::new()));
    let warmed_sink = Arc::clone(&warmed);
    shutting.workspace.classpath_prefetch = vlie_library_index::Prefetch::with_warm(move |jar| {
        warmed_sink.lock().push(jar.path.clone());
    });
    shutting.shutting_down = true;
    shutting.reload();
    let prog = Progress::unreported(shutting.client.clone());
    shutting.workspace.indexing = Some(prog.clone());
    shutting.classpathed(ClasspathResult::Done(Classpath {
        progress: prog,
        total: 0,
        started: Instant::now(),
        root: None,
        classpath: vlie_workspace::scan_classpath(&[]),
    }));
    std::mem::take(&mut shutting.workspace.classpath_prefetch).join();
    assert!(warmed.lock().is_empty());
    assert_eq!(
        tick(&mut shutting, Instant::now() + Duration::from_secs(60)),
        None
    );
}
