// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs that a change outdates, and runs that wait for a store or for each
//! other. An edit never waits for one (REQ-6049), and the last run leaves
//! the record of the current texts (REQ-6223).

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use parking_lot::Mutex;
use salsa::{Cancelled, EventKind};
use vlie_core::FileId;
use vlie_lsp_usage_collection::Collector;
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::usages::MockUsageStore;

use crate::support::{
    ALL, Busy, CONTENT, Job, LOOKS, MainLoop, NOTHING, PATIENCE, Stored, Workspace, class_a, free,
};

/// A way to end a run, and the name of its case.
type Run = (&'static str, fn(Job) -> Option<()>);

const RUNS: [Run; 2] = [
    ("collect", |job| job.collect().map(drop)),
    ("persist", |job| job.persist()),
];

/// The asks of a run over one open saved file nothing is stored of: before
/// the record of the files, for the content values to encode, before their
/// write, the same two for the usage list, and at the end.
const ASKS: usize = 6;

/// A workspace of the open and saved file `A.java`, and its store.
fn one_file(site: &MainLoop) -> (Arc<MockUsageStore>, FileId) {
    let a = site.opened("A.java", &class_a(false, 1));
    (site.shelve(&[a]), a)
}

/// Give the open file `a` the saved text number `n`, which its store holds
/// nothing of yet.
fn save_another(site: &MainLoop, a: FileId, n: i32) -> String {
    let text = class_a(false, n);
    site.with(|workspace| {
        if workspace.vfs.has_overlay(a) {
            workspace.close(a);
        }
        workspace.change_on_disk(a, &text);
        workspace.open(a);
    });
    text
}

fn stored(site: &MainLoop, store: &MockUsageStore, file: FileId, text: &str) -> Stored {
    site.with(|workspace| workspace.stored(store, file, text))
}

fn recorded(site: &MainLoop, store: &MockUsageStore, file: FileId, text: &str) -> bool {
    site.with(|workspace| workspace.recorded(store, file, text))
}

/// A run stops at the first look after a change, with what it wrote until
/// then in the store. Every value is filed under the text it is of, so those
/// stay right.
#[test]
fn a_change_ends_a_run_at_its_next_look() {
    let site = MainLoop::start();
    let (store, a) = one_file(&site);
    let mut texts = 2..;
    for (run, go) in RUNS {
        for (ask, holds_text, expected) in [
            (1, false, NOTHING),
            (2, true, NOTHING),
            (3, true, NOTHING),
            (4, true, CONTENT),
            (5, true, CONTENT),
            (6, true, ALL),
        ] {
            let case = format!("{run}, a change before ask {ask}");
            let text = save_another(&site, a, texts.next().unwrap());
            site.before(ask, move |workspace| workspace.edit(a, "class A {}"));
            assert_eq!(go(site.job()), None, "{case}");
            assert_eq!(site.asks(), ask, "{case}");
            assert_eq!(recorded(&site, &store, a, &text), holds_text, "{case}");
            assert_eq!(stored(&site, &store, a, &text), expected, "{case}");
        }
    }
}

#[test]
fn a_change_after_the_last_look_leaves_the_run_its_result() {
    for (run, go) in RUNS {
        let site = MainLoop::start();
        let (store, a) = one_file(&site);
        site.after(ASKS, move |workspace| workspace.edit(a, "class A {}"));
        assert_eq!(go(site.job()), Some(()), "{run}");
        assert_eq!(site.asks(), ASKS, "{run}");
        assert_eq!(stored(&site, &store, a, &class_a(false, 1)), ALL, "{run}");
    }
}

/// The file the change is of need not be one the run reads, and a storage
/// rebuild changes no text but ends every handle the run has.
#[test]
fn every_kind_of_change_ends_a_run() {
    type Change = fn(&mut Workspace, FileId, FileId);
    let cases: [(&str, Change); 5] = [
        ("an edit", |workspace, a, _| workspace.edit(a, "class A {}")),
        ("a close", |workspace, a, _| workspace.close(a)),
        ("another file on disk", |workspace, _, other| {
            workspace.change_on_disk(other, "class Other { int x; }");
        }),
        ("a deletion", |workspace, _, other| workspace.remove(other)),
        ("a rebuild", |workspace, _, _| workspace.rebuild()),
    ];
    let site = MainLoop::start();
    let (store, a) = one_file(&site);
    let mut texts = 2..;
    for (run, go) in RUNS {
        for (case, change) in cases {
            let n = texts.next().unwrap();
            let other = site.saved(&format!("Other{n}.java"), "");
            let text = save_another(&site, a, n);
            site.before(2, move |workspace| change(workspace, a, other));
            assert_eq!(go(site.job()), None, "{run}, {case}");
            assert_eq!(stored(&site, &store, a, &text), NOTHING, "{run}, {case}");
        }
    }
}

/// A run that a rebuild ended has handles of a storage that is gone. The
/// next run resolves the same unsaved buffer on the new one, and its
/// declarations are those of the saved text (REQ-9897).
#[test]
fn a_run_after_a_rebuild_compares_unsaved_declarations_in_the_new_storage() {
    let site = MainLoop::start();
    let unsaved = site.opened("B.java", "class B { int b() { return 1; } }\n");
    let (store, a) = one_file(&site);
    site.with(|workspace| workspace.edit(unsaved, "class B { int b() { return 2; } }\n"));
    // Ask 4 is for the comparison with the saved declarations.
    site.before(4, Workspace::rebuild);
    assert_eq!(site.persist(), None);
    let text = class_a(false, 1);
    assert_eq!(stored(&site, &store, a, &text), CONTENT);
    assert_eq!(site.persist(), Some(()));
    assert_eq!(stored(&site, &store, a, &text), ALL);
}

/// A run asks nothing of a session that ended, and doesn't wait for an
/// answer.
#[test]
fn a_run_ends_with_its_session() {
    for (run, go) in RUNS {
        let mut site = MainLoop::start();
        let (store, a) = one_file(&site);
        let job = site.job();
        site.stop();
        assert_eq!(go(job), None, "{run}");
        let text = class_a(false, 1);
        assert_eq!(stored(&site, &store, a, &text), NOTHING, "{run}");
        assert!(!recorded(&site, &store, a, &text), "{run}");
    }
}

/// A store can be busy for seconds. An edit lands meanwhile, and the run
/// then files a text the editor has left. The next run records the current
/// one, so a reclaim removes the other and not it.
#[test]
fn an_edit_lands_while_a_write_waits_for_the_store() {
    let (old, new) = (class_a(false, 1), class_a(false, 2));
    // Ask 3 is the last look before the content values are written.
    for (run, go) in RUNS {
        let site = MainLoop::start();
        let (store, a) = one_file(&site);
        let (reach, reached) = mpsc::channel();
        let busy = Arc::new(Mutex::new(None));
        let (hold, shelf) = (busy.clone(), store.clone());
        // The run recorded its files before its second look, so the store is
        // held for the write alone.
        site.before(3, move |_| *hold.lock() = Some(Busy::hold(&shelf)));
        site.after(3, move |_| {
            let _ = reach.send(());
        });
        let job = site.job();
        let worker = std::thread::spawn(move || go(job));
        reached.recv_timeout(PATIENCE).expect("the write starts");
        let hold = busy.lock().take().expect("hold installed");
        assert!(
            hold.wait_until_entered(PATIENCE),
            "{run}: writer must enter the paused store transaction"
        );
        // This would never return if the run had a snapshot.
        site.with(|workspace| {
            workspace.close(a);
            workspace.change_on_disk(a, &new);
        });
        assert!(!worker.is_finished(), "{run} waits for the store");
        drop(hold);
        assert_eq!(worker.join().unwrap(), None, "{run}");
        assert_eq!(stored(&site, &store, a, &old), CONTENT, "{run}: late");
        assert!(recorded(&site, &store, a, &old), "{run}: late");

        assert_eq!(site.persist(), Some(()), "{run}");
        assert!(recorded(&site, &store, a, &new), "{run}");
        assert!(!recorded(&site, &store, a, &old), "{run}");
        store.reclaim_unheld();
        assert_eq!(stored(&site, &store, a, &new), CONTENT, "{run}");
        assert_eq!(stored(&site, &store, a, &old), NOTHING, "{run}");
    }
}

/// A run that waits on the store to record an old text keeps its turn, so
/// the run of the newer revision records after it and not before.
#[test]
fn a_newer_run_records_after_the_older_one() {
    let (old, new) = (class_a(false, 1), class_a(false, 2));
    let (look, looked) = mpsc::channel();
    let tell = Arc::new(AtomicBool::new(false));
    let armed = tell.clone();
    let db = VlieDatabase::with_event_hook(move |event| {
        if matches!(event.kind, EventKind::WillCheckCancellation) && armed.load(Ordering::Relaxed) {
            let _ = look.send(());
        }
    });
    let site = MainLoop::over(db);
    let a = site.saved("A.java", &old);
    let store = site.shelve(&[a]);
    let busy = Busy::hold(&store);
    let (reach, reached) = mpsc::channel();
    site.after(1, move |_| {
        let _ = reach.send(());
    });
    let older = site.job();
    let older = std::thread::spawn(move || older.persist());
    reached
        .recv_timeout(PATIENCE)
        .expect("the older run records");
    site.with(|workspace| workspace.change_on_disk(a, &new));

    let released = Arc::new(AtomicBool::new(false));
    let (seen, early) = (released.clone(), Arc::new(AtomicBool::new(false)));
    let early_ask = early.clone();
    let newer = site.job();
    site.before(1, move |_| {
        early_ask.store(!seen.load(Ordering::SeqCst), Ordering::SeqCst);
    });
    tell.store(true, Ordering::Relaxed);
    let newer = std::thread::spawn(move || newer.persist());
    looked.recv_timeout(PATIENCE).expect("the newer run starts");
    released.store(true, Ordering::SeqCst);
    drop(busy);
    assert_eq!(older.join().unwrap(), None);
    assert_eq!(newer.join().unwrap(), Some(()));
    assert!(!early.load(Ordering::SeqCst), "the newer run had no turn");
    assert!(recorded(&site, &store, a, &new));
    assert!(!recorded(&site, &store, a, &old));
    assert_eq!(stored(&site, &store, a, &new), CONTENT);
}

/// The permits cover the writes and not the queries alone, so a second
/// process starts on complete stores (REQ-0773).
#[test]
fn a_collection_holds_its_permits_from_its_first_look_to_its_last() {
    let site = MainLoop::start();
    one_file(&site);
    let root = [site.root().to_path_buf()];
    let free_at = Arc::new(Mutex::new(Vec::new()));
    for ask in 1..=ASKS {
        let other = Collector::default().permits(&root, &site.cache());
        let free_at = free_at.clone();
        site.before(ask, move |_| free_at.lock().push(free(&other)));
    }
    assert!(site.collect().is_some());
    assert_eq!(*free_at.lock(), [false; ASKS]);
    assert!(free(&Collector::default().permits(&root, &site.cache())));
}

/// A shutdown flush must not wait for another session's collection.
#[test]
fn a_flush_needs_no_permit() {
    let site = MainLoop::start();
    let (store, a) = one_file(&site);
    let root = [site.root().to_path_buf()];
    let other = Collector::default().permits(&root, &site.cache());
    let _held = other.hold(&VlieDatabase::new()).unwrap();
    assert_eq!(site.persist(), Some(()));
    assert_eq!(stored(&site, &store, a, &class_a(false, 1)), ALL);
}

#[test]
fn a_collection_without_its_permits_reads_and_writes_nothing() {
    let site = MainLoop::start();
    let (store, a) = one_file(&site);
    let file = site.root().join("A.java");
    let permits = Collector::default().permits(&[site.root().to_path_buf()], &file);
    let collected = site.job().collect_with(&permits);
    assert!(matches!(collected, Some(Err(_))));
    assert_eq!(site.asks(), 0);
    let text = class_a(false, 1);
    assert_eq!(stored(&site, &store, a, &text), NOTHING);
    assert!(!recorded(&site, &store, a, &text));
}

/// Where a run is stopped for a change to cancel it.
#[derive(Copy, Clone)]
enum Stop {
    /// At its look at the revision of this number, counted from 1.
    Look(usize),
    /// When a query whose name starts so runs.
    Query(&'static str),
}

/// A database that stops the run on it once at the armed point, tells
/// `reached`, and lets it go on once a change cancels its revision.
fn stopping(armed: &Arc<Mutex<Option<Stop>>>, reached: mpsc::Sender<()>) -> VlieDatabase {
    let armed = armed.clone();
    let (cancel, cancelled) = mpsc::channel();
    let cancelled = Mutex::new(cancelled);
    VlieDatabase::with_event_hook(move |event| {
        if matches!(event.kind, EventKind::DidSetCancellationFlag) {
            let _ = cancel.send(());
            return;
        }
        let mut stop = armed.lock();
        let here = match (&mut *stop, &event.kind) {
            (Some(Stop::Look(left)), EventKind::WillCheckCancellation) => {
                *left -= 1;
                *left == 0
            }
            (Some(Stop::Query(name)), EventKind::WillExecute { .. }) => {
                format!("{:?}", event.kind).contains(*name)
            }
            _ => false,
        };
        if here {
            *stop = None;
            drop(stop);
            let cancelled = cancelled.lock();
            // The changes that made the workspace set the flag too.
            while cancelled.try_recv().is_ok() {}
            let _ = reached.send(());
            let _ = cancelled.recv_timeout(PATIENCE);
        }
    })
}

/// An edit cancels a run at every stage of its reading, and waits for no
/// more. The run then unwinds with its permits given back, and the next one
/// does the whole work.
#[test]
fn an_edit_cancels_a_run_in_each_phase() {
    let armed = Arc::new(Mutex::new(None));
    let (reach, reached) = mpsc::channel();
    let site = MainLoop::over(stopping(&armed, reach));
    let (store, a) = one_file(&site);
    let root = [site.root().to_path_buf()];
    let other = Collector::default().permits(&root, &site.cache());
    let mut texts = 2..;
    for (phase, (run, go), stop, waits, holds_text) in [
        ("permits", RUNS[0], Stop::Look(LOOKS + 1), true, false),
        ("counts", RUNS[0], Stop::Query("file_usages("), false, false),
        ("files", RUNS[1], Stop::Look(1), false, false),
        ("values", RUNS[0], Stop::Query("word_filter("), false, true),
        ("values", RUNS[1], Stop::Query("word_filter("), false, true),
    ] {
        let case = format!("{run}, {phase}");
        let text = save_another(&site, a, texts.next().unwrap());
        let held = waits.then(|| other.hold(&VlieDatabase::new()).unwrap());
        let job = site.job();
        *armed.lock() = Some(stop);
        let worker =
            std::thread::spawn(move || Cancelled::catch(AssertUnwindSafe(move || go(job))));
        reached.recv_timeout(PATIENCE).expect(&case);
        // This returns once the run has dropped its snapshot.
        site.with(|workspace| workspace.edit(a, "class A {}"));
        let ended = worker.join().unwrap();
        assert!(matches!(ended, Err(Cancelled::PendingWrite)), "{case}");
        assert_eq!(recorded(&site, &store, a, &text), holds_text, "{case}");
        assert_eq!(stored(&site, &store, a, &text), NOTHING, "{case}");
        drop(held);
        assert!(free(&other), "{case}");

        site.with(|workspace| workspace.edit(a, &text));
        assert!(site.collect().is_some(), "{case}");
        assert_eq!(stored(&site, &store, a, &text), ALL, "{case}");
    }
}
