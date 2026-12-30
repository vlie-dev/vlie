// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, TryLockError};
use std::time::Duration;

use vlie_salsa::VlieDatabase;

use super::permits::{collection_gates, lock_collection, usage_lock_paths};
use super::*;

mod contention;

/// A collection of `counts` on `state`'s current revision that probed nothing.
fn collected(state: &ServerState, counts: Arc<UsageCounts>) -> UsageCollected {
    UsageCollected {
        counts,
        refreshed: Vec::new(),
        revision: SnapshotVersion::current(state),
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
            "usages::tests::collectors_wait_for_the_same_workspace_across_processes",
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

/// An edit schedules fresh counts after the debounce, whether or not a
/// collection was running (REQ-3988).
#[test]
fn an_edit_schedules_collection_after_the_pause() {
    let mut collector = Collector::default();
    collector.edited();
    assert_eq!(collector.collection, Collection::Pending);
    collector.collection = Collection::Running;
    collector.edited();
    assert_eq!(collector.collection, Collection::Pending);
    collector.edited();
    assert_eq!(collector.collection, Collection::Pending);
    collector.clear();
    assert_eq!(collector.collection, Collection::Idle);
}

#[tokio::test]
async fn a_finished_collection_after_an_edit_leaves_the_debounce_pending() {
    let mut state = ServerState::for_test();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    state.workspace.usages.collection = Collection::Running;
    state.workspace.usages.edited();
    let before = state.workspace.internal_changes;
    let counts = collected(&state, Arc::default());
    assert!(!deliver(&mut state, counts));
    assert!(state.workspace.db.completion_stats().is_none());
    assert_eq!(state.workspace.internal_changes, before);
    assert_eq!(state.workspace.usages.collection, Collection::Pending);
    let jobs = state.workspace.jobs.started("usage collection");
    edits_paused(&mut state);
    assert_eq!(state.workspace.jobs.started("usage collection"), jobs + 1);
    assert_eq!(state.workspace.usages.collection, Collection::Running);
}

#[tokio::test]
async fn unchanged_usage_counts_do_not_change_the_database_revision() {
    let mut state = ServerState::for_test();
    assert!(!state.usage_collection_ready());
    let counts = Arc::new(UsageCounts::default());
    let stats = CompletionStats::new(&state.workspace.db, counts.clone());
    state.workspace.db.set_completion_stats(stats);
    assert!(state.usage_collection_ready());
    state.workspace.usages.collection = Collection::Running;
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
    assert_eq!(state.workspace.usages.collection, Collection::Idle);
    assert!(state.usage_collection_ready());
    state.workspace.usages.edited();
    assert!(!state.usage_collection_ready());
}

/// REQ-3988: a change that starts no collection, such as a file changed on
/// disk, can land after the collection's last look at the revision. The main
/// loop then drops the result and collects again.
#[tokio::test]
async fn a_result_an_internal_change_outdated_is_collected_again() {
    let mut state = ServerState::for_test();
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
    assert_eq!(state.workspace.usages.collection, Collection::Running);
}

/// Only User is a collection target. Its omitted-return dependency can
/// require the full CST, while an explicit return type needs only the header.
#[tokio::test]
async fn open_kotlin_usage_collection_reads_implicit_return_dependencies() {
    use crate::idle::tests::{full_parses, log_queries};
    use crate::server::OpenDocument;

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
        let mut state = ServerState::for_test();
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root.path(),
        );
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let store = vlie_def::persist::open_workspace_store(
            root.path(),
            &vlie_service::workspace_indexes(),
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
            .to(vlie_common::ContentHash::of(text));
        state.workspace.vfs.set_overlay(file, text);
        state
            .open
            .insert(path.clone(), OpenDocument { file, version: 1 });
        let logs = log_queries(&mut state);
        let counts = IndexWrite::new(&state).count(&state.workspace.db);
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
                uri: crate::uri::from_path(&path),
            },
        });
        assert!(state.open.is_empty());
        let closed = IndexWrite::new(&state).count(&state.workspace.db);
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
    let mut state = ServerState::for_test();
    state.workspace.db = VlieDatabase::with_validation_count(validations.clone());
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    state.workspace.usages.collection = Collection::Running;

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
