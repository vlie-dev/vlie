// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Trial databases, and what hears the queries of a workspace and its drafts.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;
use vlie_salsa::{
    AnalysisDraft, CallCancellation, Db, Durability, FileId, Language, SourceFile, VfsChange,
    VlieDatabase, apply_vfs_changes,
};
use vlie_test_mocks::QueryRecorder;

const A: FileId = FileId::new(0);
const B: FileId = FileId::new(1);

#[salsa::tracked(returns(copy))]
fn length(db: &dyn Db, source: SourceFile) -> usize {
    source.content(db).len()
}

fn length_of(db: &VlieDatabase, file: FileId) -> usize {
    length(db, db.lookup_file(file).unwrap())
}

/// `db` with `class A {}` in two files.
fn filled(mut db: VlieDatabase) -> VlieDatabase {
    let create = |id, path: &str| {
        VfsChange::create(
            id,
            Arc::from("class A {}"),
            Language::Java,
            path.into(),
            Durability::MEDIUM,
        )
    };
    apply_vfs_changes(&mut db, &[create(A, "A.java"), create(B, "B.java")]);
    db
}

fn edit(db: &mut VlieDatabase, file: FileId, text: &str) {
    apply_vfs_changes(db, &[VfsChange::modify(file, text.into(), Durability::LOW)]);
}

fn executions(event: &salsa::Event) -> usize {
    usize::from(matches!(event.kind, salsa::EventKind::WillExecute { .. }))
}

/// A closure hears the database it was given to and that database's clones,
/// which share its memos, and nothing of a draft or a rebuild.
#[test]
fn a_closure_hook_hears_one_database_and_its_clones() {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&heard);
    let db = filled(VlieDatabase::with_event_hook(move |event: salsa::Event| {
        count.fetch_add(executions(&event), Ordering::Relaxed);
    }));
    length_of(&db, A);
    assert_eq!(heard.load(Ordering::Relaxed), 1);
    let clone = db.clone();
    length_of(&clone, A);
    assert_eq!(heard.load(Ordering::Relaxed), 1, "the memo is shared");
    length_of(&clone, B);
    assert_eq!(heard.load(Ordering::Relaxed), 2);

    let draft = AnalysisDraft::from_workspace(&db);
    assert_eq!(length_of(&draft, A), 10);
    let rebuilt = db.rebuild_into(VlieDatabase::new());
    assert_eq!(length_of(&rebuilt, A), 10);
    assert_eq!(heard.load(Ordering::Relaxed), 2);
}

/// Independent trial storages have independent logs even when their source
/// handles name the same files or another trial remains alive. A clone on
/// a worker still reports to the subscriber scoped to the storage's creator.
#[test]
fn independent_drafts_have_independent_query_logs() {
    let log = Arc::new(Mutex::new(Some(Vec::new())));
    let recorder = QueryRecorder::new(Arc::clone(&log));
    let db = filled(VlieDatabase::with_event_hook(recorder.hook()));
    length_of(&db, A);
    let clone = db.clone();
    let (_, drafts) = recorder.observe_drafts(|| {
        let first = AnalysisDraft::from_workspace(&db);
        length_of(&first, A);
        let worker = first.database().clone();
        std::thread::spawn(move || assert_eq!(length_of(&worker, B), 10))
            .join()
            .unwrap();
        let second = AnalysisDraft::from_workspace(&clone);
        length_of(&second, A);
        length_of(&second, B);
        length_of(&first, A);
        let nested = AnalysisDraft::from_workspace(&first);
        length_of(&nested, B);
        let _idle = AnalysisDraft::from_workspace(&nested);
    });
    let ran: Vec<_> = drafts.iter().map(Vec::len).collect();
    assert_eq!(ran, [2, 2, 1, 0], "{drafts:?}");
    assert_eq!(log.lock().as_ref().unwrap().len(), 1);
}

/// Rebuilding into a different observed database keeps its observer and
/// the source's observer separate. Trial construction does not call either.
#[test]
fn a_rebuilt_workspace_keeps_its_own_hook() {
    let old = Arc::new(Mutex::new(Some(Vec::new())));
    let new = Arc::new(Mutex::new(Some(Vec::new())));
    let old_recorder = QueryRecorder::new(Arc::clone(&old));
    let new_recorder = QueryRecorder::new(Arc::clone(&new));
    let db = filled(VlieDatabase::with_event_hook(old_recorder.hook()));
    let rebuilt = db.rebuild_into(VlieDatabase::with_event_hook(new_recorder.hook()));
    length_of(&db, A);
    length_of(&rebuilt, B);
    let (_, drafts) = old_recorder.observe_drafts(|| {
        length_of(&AnalysisDraft::from_workspace(&rebuilt), A);
        length_of(&AnalysisDraft::from_workspace(&db), B);
    });
    assert_eq!(drafts.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1]);
    assert_eq!(old.lock().as_ref().unwrap().len(), 1);
    assert_eq!(new.lock().as_ref().unwrap().len(), 1);
}

/// A draft keeps what it computed across its edits as a workspace does: an
/// edit runs again the query of the file it changes and of no other.
#[test]
fn an_edit_of_a_draft_reruns_only_what_read_the_file() {
    let recorder = QueryRecorder::new(Arc::new(Mutex::new(Some(Vec::new()))));
    let db = filled(VlieDatabase::with_event_hook(recorder.hook()));
    let (lengths, drafts) = recorder.observe_drafts(|| {
        let mut draft = AnalysisDraft::from_workspace(&db);
        let idle = AnalysisDraft::from_workspace(&draft);
        let before = [A, B].map(|file| length_of(&draft, file));
        edit(draft.database_mut(), A, "class Longer {}");
        let after = [A, B].map(|file| length_of(&draft, file));
        drop(idle);
        (before, after)
    });
    assert_eq!(lengths, ([10, 10], [15, 10]));
    let ran: Vec<usize> = drafts.iter().map(Vec::len).collect();
    assert_eq!(ran, [3, 0], "{drafts:?}");
}

/// A draft shares the workspace's text until it edits it, and neither writes
/// the workspace nor holds a snapshot a write would wait for.
#[test]
fn a_draft_leaves_its_workspace_as_it_was() {
    let mut db = filled(VlieDatabase::new());
    let revision = salsa::plumbing::current_revision(&db);
    let mut draft = AnalysisDraft::from_workspace(&db);
    let text = |db: &VlieDatabase, file| Arc::clone(db.lookup_file(file).unwrap().content(db));
    for file in [A, B] {
        assert!(Arc::ptr_eq(&text(&db, file), &text(&draft, file)));
        assert_eq!(draft.file_durability(file), Some(Durability::MEDIUM));
    }

    edit(draft.database_mut(), A, "class Trial {}");
    apply_vfs_changes(draft.database_mut(), &[VfsChange::delete(B)]);
    assert_eq!(text(draft.database(), A).as_ref(), "class Trial {}");
    assert!(draft.lookup_file(B).is_none());
    assert_eq!(text(&db, A).as_ref(), "class A {}");
    assert!(db.lookup_file(B).is_some());
    assert_eq!(salsa::plumbing::current_revision(&db), revision);
    assert_eq!(db.outstanding_snapshots(), 0);

    edit(&mut db, A, "class Saved {}");
    assert_eq!(text(&draft, A).as_ref(), "class Trial {}");
}

/// A draft taken inside a call stops with the call, and one taken outside it
/// doesn't, whatever became of the workspace's own call.
#[test]
fn a_draft_belongs_to_the_call_that_takes_it() {
    let db = filled(VlieDatabase::new());
    let outside = AnalysisDraft::from_workspace(&db);
    let call = Arc::new(CallCancellation::default());
    let inside = call.scoped(|| AnalysisDraft::from_workspace(&db));
    call.cancel();
    assert!(inside.call_cancelled());
    assert!(!outside.call_cancelled() && !db.call_cancelled());
    assert_eq!(length_of(&outside, A), 10);
    let stopped = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| length_of(&inside, A)));
    assert!(
        matches!(stopped, Err(salsa::Cancelled::Local)),
        "{stopped:?}"
    );
}
