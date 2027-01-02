// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, TryLockError};
use std::time::Duration;

use vlie_salsa::VlieDatabase;

use crate::session_disk_membership::reconcile_now;
use salsa::Setter;
use std::path::PathBuf;
use std::sync::Arc;
use vlie_core::FileId;
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::usages::{collect, deliver, edits_paused};
use vlie_lsp_usage_collection::permits::{collection_gates, lock_collection, usage_lock_paths};
use vlie_lsp_usage_collection::{Collection, Collector, IndexWrite, StoreFiles, UsageCollected};
use vlie_salsa::{CompletionStats, UsageCounts};
use vlie_test_mocks::database_with_validation_count;

/// A collection of `counts` on `state`'s current revision that probed nothing.
fn collected(state: &ServerState, counts: Arc<UsageCounts>) -> UsageCollected {
    UsageCollected {
        counts,
        refreshed: Vec::new(),
        revision: state.snapshot_version(),
    }
}

/// REQ-0773: collectors with a common canonical root have one work permit.
#[test]
fn collectors_share_a_permit_for_canonical_workspace_roots() {
    let first = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let gates = collection_gates(&[first.path().to_path_buf()]);
    let aliases = collection_gates(&[first.path().join(".")]);
    let unrelated = collection_gates(&[other.path().to_path_buf()]);
    let _running = gates[0].lock();
    assert!(aliases[0].try_lock().is_none());
    assert!(unrelated[0].try_lock().is_some());
}

/// REQ-0773: another engine process waits for the collection permit.
#[test]
fn collectors_wait_for_the_same_workspace_across_processes() {
    const CHILD_PATH: &str = "VLIE_TEST_USAGE_LOCK";
    if let Some(path) = std::env::var_os(CHILD_PATH) {
        let path = PathBuf::from(path);
        let held = File::options().read(true).write(true).open(&path).unwrap();
        assert!(matches!(held.try_lock(), Err(TryLockError::WouldBlock)));
        std::fs::write(path.with_extension("waiting"), "").unwrap();
        let _permit = lock_collection(&path, &VlieDatabase::new()).unwrap();
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("workspace");
    std::fs::create_dir(&root).unwrap();
    let paths = usage_lock_paths(&[root], temp.path());
    let path = &paths[0];
    let permit = lock_collection(path, &VlieDatabase::new()).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "session_usage_contracts::collectors_wait_for_the_same_workspace_across_processes",
        ])
        .env(CHILD_PATH, path)
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !path.with_extension("waiting").exists() {
        assert!(child.try_wait().unwrap().is_none());
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(child.try_wait().unwrap().is_none());
    drop(permit);
    assert!(child.wait().unwrap().success());
}

/// Live membership retires closed sources and their views, preserves editor
/// overlays, and keeps the writeback order of the surviving sources.
#[tokio::test]
async fn review_usage_store_membership_tracks_and_retires_in_order() {
    use gen_lsp_types::{DidCloseTextDocumentParams, DidOpenTextDocumentParams};
    use serde_json::json;
    use vlie_vfs::ChangeKind;

    let mut membership = StoreFiles::default();
    membership.insert(FileId::new(0));
    let capacity = membership.position_capacity();
    membership.remove(FileId::new(0));
    for id in 1..16 {
        membership.insert(FileId::new(id));
        membership.remove(FileId::new(id));
        assert_eq!(membership.position_capacity(), capacity);
    }
    for id in 0..1_000 {
        membership.insert(FileId::new(id));
    }
    assert!(membership.position_capacity() >= 1_000);
    for id in 0..1_000 {
        membership.remove(FileId::new(id));
    }
    assert!(membership.iter().next().is_none());
    assert!(membership.is_empty());
    assert!(membership.position_capacity() > 0 && membership.position_capacity() <= 64);

    for extension in ["java", "kt"] {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        std::fs::create_dir(&src).unwrap();
        let a = src.join(format!("A.{extension}"));
        let b = src.join(format!("B.{extension}"));
        let c = src.join(format!("C.{extension}"));
        for (path, text) in [(&a, "class A {}"), (&b, "class B {}"), (&c, "class C {}")] {
            std::fs::write(path, text).unwrap();
        }
        let mut state = vlie_lsp_tests::state::closed_state();
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root.path(),
        );
        let a_id = state.workspace.vfs.lookup(&a).unwrap();
        let b_id = state.workspace.vfs.lookup(&b).unwrap();
        let c_id = state.workspace.vfs.lookup(&c).unwrap();
        // Supply a deliberately non-numeric order and two overlapping stores.
        let order = vec![c_id, a_id, b_id];
        assert_eq!(report.files_indexed.len(), order.len());
        state.workspace.layout = report.layout;
        for folder in [root.path(), src.as_path()] {
            let store = vlie_item_tree::persist::open_workspace_store(
                folder,
                &vlie_ide_workspace_indexes::workspace_indexes(),
            )
            .unwrap();
            state
                .workspace
                .usages
                .add_store(folder, store, order.clone());
        }
        let assert_order = |state: &ServerState, expected: &[FileId]| {
            for members in state.workspace.usages.store_memberships() {
                assert_eq!(members.iter().copied().collect::<Vec<_>>(), expected);
            }
        };
        state.workspace.usages.track(&state.workspace.vfs, a_id);
        assert_order(&state, &order);

        std::fs::remove_file(&a).unwrap();
        vlie_lsp_session::disk_sync::sync_paths(&mut state, [(a.clone(), ChangeKind::Deleted)]);
        assert!(state.workspace.db.lookup_file(a_id).is_none());
        assert_order(&state, &[c_id, b_id]);

        // The native disk event cannot retire an open document. Closing it
        // after deletion must remove the source from both stores.
        let uri = vlie_lsp_session::uri::from_path(&b);
        let open: DidOpenTextDocumentParams = serde_json::from_value(json!({
            "textDocument": {"uri": uri, "languageId": if extension == "java" {"java"} else {"kotlin"},
                "version": 1, "text": "class B {}"}
        })).unwrap();
        state.did_open(open);
        std::fs::remove_file(&b).unwrap();
        vlie_lsp_session::disk_sync::sync_paths(&mut state, [(b, ChangeKind::Deleted)]);
        assert_order(&state, &[c_id, b_id]);
        let close: DidCloseTextDocumentParams = serde_json::from_value(json!({
            "textDocument": {"uri": uri}
        }))
        .unwrap();
        state.did_close(close);
        assert!(state.workspace.db.lookup_file(b_id).is_none());
        assert_order(&state, &[c_id]);

        std::fs::write(&a, "class A {}\n").unwrap();
        vlie_lsp_session::workspace::sync_sources(
            &mut state,
            &[vlie_vfs::RawFileEvent {
                path: a.clone(),
                kind: ChangeKind::Created,
            }],
        );
        assert_eq!(state.workspace.vfs.lookup(&a), Some(a_id));
        assert_order(&state, &[c_id, a_id]);

        // A provisional copy selected ahead of discovery is tracked until
        // discovery actually rejects it. Include a secondary compilation
        // view that is not listed as a workspace member.
        state.roots = vec![root.path().to_path_buf()];
        let copy = src.join(format!("Z.{extension}"));
        std::fs::write(&copy, "class C {}").unwrap();
        vlie_lsp_session::disk_sync::sync_paths(&mut state, [(copy.clone(), ChangeKind::Created)]);
        let copy_id = state.workspace.vfs.lookup(&copy).unwrap();
        let view = state.workspace.vfs.add_view(copy_id);
        let language = if extension == "java" {
            vlie_core::Language::Java
        } else {
            vlie_core::Language::Kotlin
        };
        vlie_salsa::apply_vfs_changes(
            &mut state.workspace.db,
            &[vlie_salsa::VfsChange::create(
                view,
                Arc::from("class C {}"),
                language,
                vlie_core::logical_path(&copy),
                salsa::Durability::MEDIUM,
            )],
        );
        state.workspace.usages.track(&state.workspace.vfs, view);
        assert_order(&state, &[c_id, a_id, copy_id, view]);
        reconcile_now(&mut state);
        assert!(state.workspace.db.lookup_file(copy_id).is_none());
        assert!(state.workspace.db.lookup_file(view).is_none());
        assert_order(&state, &[c_id, a_id]);
    }
}

/// An edit schedules fresh counts after the debounce, whether or not a
/// collection was running (REQ-3988).
#[test]
fn an_edit_schedules_collection_after_the_pause() {
    let mut collector = Collector::default();
    collector.edited();
    assert_eq!(collector.collection(), Collection::Pending);
    collector.begin();
    collector.edited();
    assert_eq!(collector.collection(), Collection::Pending);
    collector.edited();
    assert_eq!(collector.collection(), Collection::Pending);
    collector.clear();
    assert_eq!(collector.collection(), Collection::Idle);
}

#[tokio::test]
async fn a_finished_collection_after_an_edit_leaves_the_debounce_pending() {
    let mut state = vlie_lsp_tests::state::closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    state.workspace.usages.begin();
    state.workspace.usages.edited();
    let before = state.workspace.internal_changes;
    let counts = collected(&state, Arc::default());
    assert!(!deliver(&mut state, counts));
    assert!(state.workspace.db.completion_stats().is_none());
    assert_eq!(state.workspace.internal_changes, before);
    assert_eq!(state.workspace.usages.collection(), Collection::Pending);
    let jobs = state.workspace.jobs.started("usage collection");
    edits_paused(&mut state);
    assert_eq!(state.workspace.jobs.started("usage collection"), jobs + 1);
    assert_eq!(state.workspace.usages.collection(), Collection::Running);
}

#[tokio::test]
async fn unchanged_usage_counts_do_not_change_the_database_revision() {
    let mut state = vlie_lsp_tests::state::closed_state();
    assert!(!state.usage_collection_ready());
    let counts = Arc::new(UsageCounts::default());
    let stats = CompletionStats::new(&state.workspace.db, counts.clone());
    state.workspace.db.set_completion_stats(stats);
    assert!(state.usage_collection_ready());
    state.workspace.usages.begin();
    assert!(!state.usage_collection_ready());
    let before = (
        state.workspace.internal_changes,
        state.workspace.db_mutations,
    );
    let counts = collected(&state, counts);
    assert!(deliver(&mut state, counts));
    assert_eq!(
        (
            state.workspace.internal_changes,
            state.workspace.db_mutations
        ),
        before
    );
    assert_eq!(state.workspace.usages.collection(), Collection::Idle);
    assert!(state.usage_collection_ready());
    state.workspace.usages.edited();
    assert!(!state.usage_collection_ready());
}

/// REQ-3988: a change that starts no collection, such as a file changed on
/// disk, can land after the collection's last look at the revision. The main
/// loop then drops the result and collects again.
#[tokio::test]
async fn a_result_an_internal_change_outdated_is_collected_again() {
    let mut state = vlie_lsp_tests::state::closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    collect(&mut state);
    let jobs = state.workspace.jobs.started("usage collection");
    let outdated = collected(&state, Arc::default());
    state.internal_change();
    state.before_db_mutation(Update::Disk);
    assert!(!deliver(&mut state, outdated));
    assert!(state.workspace.db.completion_stats().is_none());
    assert_eq!(state.workspace.jobs.started("usage collection"), jobs + 1);
    assert_eq!(state.workspace.usages.collection(), Collection::Running);
}

/// Only User is a collection target. Its omitted-return dependency can
/// require the full CST, while an explicit return type needs only the header.
#[tokio::test]
async fn open_kotlin_usage_collection_reads_implicit_return_dependencies() {
    use vlie_lsp_session::idle::test_utils::log_queries;
    use vlie_lsp_session::server::OpenDocument;
    use vlie_lsp_tests::state::full_parses;

    for (callee, expected_parses) in [
        ("class K { fun f(): Int { return 1 } }", 1),
        ("class K { fun f() = 1 }", 2),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("User.kt");
        let text = "class User { fun g(k: K) { k.f() } }";
        std::fs::write(&path, "class User { fun g(k: K) {} }").unwrap();
        std::fs::write(root.path().join("K.kt"), callee).unwrap();
        std::fs::write(
            root.path().join("Unrelated.java"),
            "class Unrelated { int f() { return 1; } }",
        )
        .unwrap();
        let mut state = vlie_lsp_tests::state::closed_state();
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root.path(),
        );
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let store = vlie_item_tree::persist::open_workspace_store(
            root.path(),
            &vlie_ide_workspace_indexes::workspace_indexes(),
        )
        .unwrap();
        state
            .workspace
            .usages
            .add_store(root.path(), store, report.files_indexed);
        let file = state.workspace.vfs.lookup(&path).unwrap();
        let source = state.workspace.db.lookup_file(file).unwrap();
        source
            .set_text(&mut state.workspace.db)
            .to(vlie_salsa::SourceText::from(text));
        source
            .set_content_hash(&mut state.workspace.db)
            .to(vlie_core::ContentHash::of(text));
        state.workspace.vfs.set_overlay(file, text);
        state
            .open
            .insert(path.clone(), OpenDocument { file, version: 1 });
        let logs = log_queries(&mut state);
        let counts = IndexWrite::new(&state.workspace.usages, &state.roots, &state.workspace.vfs)
            .count(&state.workspace.db);
        assert_eq!(counts.overall.get("K#f()"), Some(&1), "{callee}");
        assert_eq!(
            logs.lock()
                .as_ref()
                .unwrap()
                .iter()
                .filter(|event| event.contains("file_usages("))
                .count(),
            1,
            "{callee}"
        );
        assert_eq!(full_parses(&logs), expected_parses, "{callee}");
        // The unsaved overlay has no usage archive. Closing it restores the
        // saved text and removes its usage counts from the next collection.
        state.did_close(gen_lsp_types::DidCloseTextDocumentParams {
            text_document: gen_lsp_types::TextDocumentIdentifier {
                uri: vlie_lsp_session::uri::from_path(&path),
            },
        });
        assert!(state.open.is_empty());
        let closed = IndexWrite::new(&state.workspace.usages, &state.roots, &state.workspace.vfs)
            .count(&state.workspace.db);
        assert!(closed.overall.is_empty());
        assert_eq!(full_parses(&logs), 0);
    }
}

#[tokio::test]
async fn deliver_creates_completion_stats_at_medium_durability() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vlie_salsa::Durability;

    #[salsa::tracked(returns(copy))]
    fn read_stats_inner(db: &dyn vlie_salsa::Db) -> usize {
        let stats = db.completion_stats().unwrap();
        let _ = stats.counts(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_stats(db: &dyn vlie_salsa::Db) -> usize {
        read_stats_inner(db)
    }

    let validations = Arc::new(AtomicUsize::new(0));
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.db = database_with_validation_count(validations.clone());
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    state.workspace.usages.begin();

    let mut counts = UsageCounts::default();
    counts.overall.insert("A#m()".into(), 3);
    let delivered = collected(&state, Arc::new(counts));
    assert!(deliver(&mut state, delivered));
    assert!(state.workspace.db.completion_stats().is_some());

    assert_eq!(read_stats(&state.workspace.db), 1);

    // LOW write takes the fast path (delta == 1).
    salsa::Database::synthetic_write(&mut state.workspace.db, Durability::LOW);
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_stats(&state.workspace.db), 1);
    assert_eq!(
        validations.load(Ordering::Relaxed) - before,
        1,
        "CompletionStats must take the fast path after a LOW write"
    );

    // MEDIUM write revalidates CompletionStats's inner query (delta == 2),
    // proving MEDIUM (not HIGH) durability.
    salsa::Database::synthetic_write(&mut state.workspace.db, Durability::MEDIUM);
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_stats(&state.workspace.db), 1);
    assert_eq!(
        validations.load(Ordering::Relaxed) - before,
        2,
        "CompletionStats must be MEDIUM durability and revalidate after a MEDIUM write"
    );
}
