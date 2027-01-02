// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use futures::executor::block_on;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_core::FileId;
use vlie_lsp_execution::{
    Lease, Resume, Resuming, SnapshotAccess, SnapshotRequest, Snapshots, grant, start_on,
};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::router::Router;
use vlie_lsp_protocol::transport::Session;
use vlie_lsp_scheduling::execution::{Run, Started};
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion};
use vlie_lsp_scheduling::snapshots::SnapshotGuard;
use vlie_lsp_scheduling::superseding::CancelHandle;
use vlie_runtime::scheduler::Scheduler;
use vlie_salsa::{Cancelled, VlieDatabase};
use vlie_test_mocks::scheduling::{hold_until_cancelled, holding, text_of, write_within};

const FILE: FileId = FileId::new(0);

/// How long the test waits for a run to ask before it fails.
const PATIENCE: Duration = Duration::from_secs(30);

/// A change of the workspace: internal changes, reloads, storage rebuilds
/// and database writes.
type Change = [u64; 4];
const NOTHING: Change = [0, 0, 0, 0];
const EDIT: Change = [0, 0, 0, 1];
const INTERNAL: Change = [1, 0, 0, 1];
const REBUILD: Change = [0, 0, 1, 0];
const RELOAD: Change = [1, 1, 0, 1];

/// The workspace writer, played by the test: a run's asks arrive here over
/// a real loopback, and the test decides what changes before each answer.
struct Writer {
    db: VlieDatabase,
    guard: SnapshotGuard,
    counts: Change,
    identity: Arc<()>,
    client: Client,
    asks: mpsc::Receiver<SnapshotRequest>,
    editor: Option<tokio::io::DuplexStream>,
    served: Option<std::thread::JoinHandle<()>>,
    scheduler: Scheduler,
}

impl Writer {
    fn new() -> Self {
        let (ask, asks) = mpsc::channel();
        let (session, client) = Session::new(|client| {
            let mut router = Router::new(ask, client.filter().clone());
            router.event::<SnapshotRequest>(|ask, request| {
                let _ = ask.send(request);
                ControlFlow::Continue(())
            });
            router
        });
        let (editor, server) = tokio::io::duplex(64);
        let served = std::thread::spawn(move || {
            let (read, write) = tokio::io::split(server);
            let input = futures::io::BufReader::new(read.compat());
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            // It ends with an error when the test hangs up.
            let _ = runtime.block_on(session.run(input, write.compat_write()));
        });
        Self {
            db: holding(VlieDatabase::new(), FILE, "class A {}"),
            guard: SnapshotGuard::default(),
            counts: NOTHING,
            identity: Arc::default(),
            client,
            asks,
            editor: Some(editor),
            served: Some(served),
            scheduler: Scheduler::new(1, 1).unwrap(),
        }
    }

    fn version(&self) -> SnapshotVersion {
        let [internal, reloads, rebuilds, writes] = self.counts;
        SnapshotVersion::new(internal, reloads, rebuilds, writes)
    }

    fn access(&mut self) -> SnapshotAccess<'_> {
        let version = self.version();
        SnapshotAccess {
            db: &self.db,
            guard: &mut self.guard,
            version,
        }
    }

    fn resume(&self, reruns: Reruns) -> Resume {
        let (client, identity) = (self.client.clone(), self.identity.clone());
        Resume::new(client, identity, reruns, self.version())
    }

    /// Start `work` on the current revision under `lease`, resuming as
    /// `reruns` allow.
    fn start_under<T: Send + 'static>(
        &mut self,
        lease: Lease,
        reruns: Reruns,
        work: impl FnOnce(&mut Snapshots) -> Option<T> + Send + 'static,
    ) -> (Started<T>, Resume) {
        let resume = self.resume(reruns);
        let run = start_on(
            &self.scheduler,
            self.db.clone(),
            Resuming(work),
            &mut self.guard,
            lease.resuming(resume.clone()),
        );
        (run, resume)
    }

    fn start<T: Send + 'static>(
        &mut self,
        reruns: Reruns,
        work: impl FnOnce(&mut Snapshots) -> Option<T> + Send + 'static,
    ) -> (Started<T>, Resume) {
        self.start_under(Lease::default(), reruns, work)
    }

    /// Count `change`, which writes `text` if it counts a write.
    fn change(&mut self, change: Change, text: &str) {
        for (count, moved) in self.counts.iter_mut().zip(change) {
            *count += moved;
        }
        if change[3] > 0 {
            let db = std::mem::replace(&mut self.db, VlieDatabase::new());
            self.db = write_within(db, FILE, text);
        }
    }

    /// The next ask of a run, which waits for its answer.
    fn ask(&self) -> SnapshotRequest {
        self.asks.recv_timeout(PATIENCE).expect("no ask arrived")
    }

    /// Answer the next ask from the current revision.
    fn answer(&mut self) {
        let identity = self.identity.clone();
        self.ask().deliver(&identity, self.access());
    }

    /// End the main loop, as the editor's exit does.
    fn shut_down(&mut self) {
        self.editor = None;
        self.served.take().unwrap().join().unwrap();
    }

    /// Run `then` in a run that took and dropped its first snapshot, apply
    /// `change` once it asks, and answer that ask. Returns how the run ended
    /// and the revision a rerun of it would ask from.
    fn across<T: Send + 'static>(
        reruns: Reruns,
        change: Change,
        then: impl FnOnce(&mut Snapshots) -> Option<T> + Send + 'static,
    ) -> (Run<T>, SnapshotVersion) {
        let mut writer = Self::new();
        let (run, resume) = writer.start(reruns, move |snapshots| {
            assert_eq!(text_of(&snapshots.next_snapshot()?, FILE), "class A {}");
            then(snapshots)
        });
        let ask = writer.ask();
        writer.change(change, "class B {}");
        let identity = writer.identity.clone();
        ask.deliver(&identity, writer.access());
        let run = block_on(run);
        assert_eq!(writer.db.outstanding_snapshots(), 0);
        (run, resume.latest())
    }
}

fn version([internal, reloads, rebuilds, writes]: Change) -> SnapshotVersion {
    SnapshotVersion::new(internal, reloads, rebuilds, writes)
}

fn propagate() -> ! {
    resume_unwind(Box::new(Cancelled::PropagatedPanic))
}

/// REQ-9887: a run an edit cancelled, which goes on after edits, gets a
/// snapshot of the edited text through the guard, and its latest
/// revision moves to the one it got.
#[test]
fn a_granted_round_takes_the_edited_revision_through_the_guard() {
    let mut writer = Writer::new();
    let started = writer.version();
    writer.change(EDIT, "class B {}");
    let current = writer.version();
    let (claim, granted) =
        grant(writer.access(), started, Reruns::ALWAYS, None).expect("the round was refused");
    assert_eq!(granted, current);
    assert_eq!(writer.db.outstanding_snapshots(), 1);
    assert_eq!(writer.guard.breach(Instant::now()).released, 1);
    assert!(claim.take().is_none(), "the guard owned the claim");

    let (claim, _) = grant(writer.access(), started, Reruns::ALWAYS, None).unwrap();
    let snapshot = claim.take().expect("nothing shed the snapshot");
    assert_eq!(text_of(&snapshot, FILE), "class B {}");
}

/// A run whose rules don't go on after the change that cancelled it
/// takes no snapshot: a publish after an edit, which publishes again
/// itself, and any run after a reload or a storage rebuild, which replaced
/// the handles it kept.
#[test]
fn a_refused_round_takes_no_snapshot() {
    for (change, reruns, granted) in [
        (NOTHING, Reruns::AFTER_EDITS, true),
        (EDIT, Reruns::AFTER_INTERNAL, false),
        (EDIT, Reruns::NEVER, false),
        (EDIT, Reruns::AFTER_EDITS, true),
        (INTERNAL, Reruns::AFTER_INTERNAL, true),
        (INTERNAL, Reruns::AFTER_EDITS, false),
        (RELOAD, Reruns::TO_COMPLETION, false),
        (REBUILD, Reruns::TO_COMPLETION, false),
    ] {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        let access = SnapshotAccess {
            db: &db,
            guard: &mut guard,
            version: version(change),
        };
        let round = grant(access, version(NOTHING), reruns, None);
        assert_eq!(round.is_some(), granted, "{reruns:?} after {change:?}");
        assert_eq!(
            db.outstanding_snapshots(),
            usize::from(granted),
            "{reruns:?} after {change:?}"
        );
    }
}

/// REQ-1355: a round a newer request superseded takes no snapshot, and
/// superseding the run drops a snapshot handed to it but not yet taken.
#[test]
fn a_superseded_round_takes_no_snapshot() {
    let mut writer = Writer::new();
    let started = writer.version();
    let cancel = CancelHandle::untracked();
    let (claim, _) = grant(writer.access(), started, Reruns::ALWAYS, Some(&cancel))
        .expect("the round was refused");
    cancel.cancel_work();
    assert_eq!(writer.db.outstanding_snapshots(), 0);
    assert!(claim.take().is_none());
    assert!(grant(writer.access(), started, Reruns::ALWAYS, Some(&cancel)).is_none());
}

/// A run with no way to ask ends its snapshots after the first, which
/// answers for the run until it is taken.
#[test]
fn a_run_that_cannot_ask_has_one_snapshot() {
    let db = holding(VlieDatabase::new(), FILE, "class A {}");
    let mut snapshots = Snapshots::new(db, &Lease::default());
    assert!(!snapshots.revision_moved());
    let first = snapshots.next_snapshot().expect("the first snapshot");
    assert_eq!(text_of(&first, FILE), "class A {}");
    drop(first);
    assert!(snapshots.next_snapshot().is_none());
    assert!(snapshots.again().is_none());
    assert!(snapshots.current().is_none());
    assert!(!snapshots.revision_moved());
}

/// REQ-9887: a run goes on across several edits, each time on the text the
/// writer holds when it answers, and a rerun would ask from the last one.
#[test]
fn a_run_takes_a_newer_snapshot_each_time_it_asks() {
    let mut writer = Writer::new();
    let (run, resume) = writer.start(Reruns::ALWAYS, |snapshots| {
        let mut texts = Vec::new();
        for _ in 0..3 {
            texts.push(text_of(&snapshots.next_snapshot()?, FILE));
        }
        Some(texts)
    });
    for text in ["class B {}", "class C {}"] {
        let ask = writer.ask();
        writer.change(EDIT, text);
        let identity = writer.identity.clone();
        ask.deliver(&identity, writer.access());
    }
    let Run::Done(texts) = block_on(run) else {
        panic!("the run did not go on");
    };
    assert_eq!(texts, ["class A {}", "class B {}", "class C {}"]);
    assert_eq!(resume.latest(), version([0, 0, 0, 2]));
}

/// REQ-9887: an edit cancels the round that reads, and the run does that
/// round again on the edited text instead of starting over.
#[test]
fn a_cancelled_round_is_done_again_on_the_edited_text() {
    let mut writer = Writer::new();
    let (started, wait_started) = mpsc::channel();
    let (run, _) = writer.start(Reruns::ALWAYS, move |snapshots| {
        let mut rounds = 0;
        loop {
            let snapshot = snapshots.next_snapshot()?;
            rounds += 1;
            let round = catch_unwind(AssertUnwindSafe(|| {
                let text = text_of(&snapshot, FILE);
                if text == "class A {}" {
                    hold_until_cancelled(&snapshot, &started);
                }
                text
            }));
            drop(snapshot);
            if let Ok(text) = round {
                return Some((rounds, text));
            }
        }
    });
    wait_started.recv_timeout(PATIENCE).unwrap();
    writer.change(EDIT, "class B {}");
    writer.answer();
    assert!(matches!(block_on(run), Run::Done((2, text)) if text == "class B {}"));
}

/// A cancellation the work doesn't catch ends the run, as for work that
/// takes one snapshot.
#[test]
fn a_cancellation_that_escapes_the_work_ends_the_run() {
    let mut writer = Writer::new();
    let (started, wait_started) = mpsc::channel();
    let (run, _) = writer.start(Reruns::ALWAYS, move |snapshots| {
        let snapshot = snapshots.next_snapshot()?;
        hold_until_cancelled(&snapshot, &started);
        Some(())
    });
    wait_started.recv_timeout(PATIENCE).unwrap();
    writer.change(EDIT, "class B {}");
    assert!(matches!(block_on(run), Run::Cancelled));
}

/// REQ-9817: the changes since the last snapshot decide whether
/// the run goes on. A refused run ends as cancelled and still asks for its
/// rerun from the snapshot it had.
#[test]
fn the_run_goes_on_only_after_changes_its_rules_allow() {
    for (reruns, change, goes_on) in [
        (Reruns::NEVER, NOTHING, false),
        (Reruns::AFTER_EDITS, NOTHING, true),
        (Reruns::AFTER_EDITS, EDIT, true),
        (Reruns::AFTER_EDITS, INTERNAL, false),
        (Reruns::AFTER_INTERNAL, INTERNAL, true),
        (Reruns::AFTER_INTERNAL, EDIT, false),
        (Reruns::TO_COMPLETION, RELOAD, false),
        (Reruns::TO_COMPLETION, REBUILD, false),
    ] {
        let (run, latest) = Writer::across(reruns, change, |snapshots| {
            Some(text_of(&snapshots.next_snapshot()?, FILE))
        });
        let text = if change[3] > 0 {
            "class B {}"
        } else {
            "class A {}"
        };
        let (ended, asks_from) = if goes_on {
            (matches!(run, Run::Done(found) if found == text), change)
        } else {
            (matches!(run, Run::Cancelled), NOTHING)
        };
        assert!(ended, "{reruns:?} after {change:?}");
        assert_eq!(latest, version(asks_from), "{reruns:?} after {change:?}");
    }
}

/// REQ-9897: work that dropped its snapshot to wait on the disk gets it back
/// only while nothing changed, even if its rules go on after the change,
/// because what it read before no longer holds.
#[test]
fn the_same_revision_is_given_again_only_while_nothing_changed() {
    for change in [NOTHING, EDIT, INTERNAL, REBUILD, RELOAD] {
        let (run, latest) = Writer::across(Reruns::TO_COMPLETION, change, |snapshots| {
            Some(text_of(&snapshots.again()?, FILE))
        });
        let ended = if change == NOTHING {
            matches!(run, Run::Done(text) if text == "class A {}")
        } else {
            matches!(run, Run::Cancelled)
        };
        assert!(ended, "after {change:?}");
        assert_eq!(latest, version(NOTHING), "after {change:?}");
    }
}

/// REQ-9897: work about to store a result learns whether the revision it
/// read still stands, without a snapshot.
#[test]
fn the_revision_is_current_only_while_nothing_changed() {
    for change in [NOTHING, EDIT, INTERNAL, REBUILD, RELOAD] {
        let (run, _) = Writer::across(Reruns::TO_COMPLETION, change, |snapshots| {
            Some(snapshots.current())
        });
        let Run::Done(current) = run else {
            panic!("asking ended the run after {change:?}");
        };
        let expected = (change == NOTHING).then(|| version(NOTHING));
        assert_eq!(current, expected, "after {change:?}");
    }
}

/// REQ-8309: a propagated panic between snapshots is a cancellation when
/// any write came since the last one, and a panic when none did.
#[test]
fn a_propagated_panic_is_classified_by_the_writers_revision() {
    for change in [NOTHING, EDIT, INTERNAL, REBUILD, RELOAD] {
        let (run, _) = Writer::across::<()>(Reruns::ALWAYS, change, |_| propagate());
        let ended = if change == NOTHING {
            matches!(run, Run::Propagated)
        } else {
            matches!(run, Run::Cancelled)
        };
        assert!(ended, "after {change:?}");
    }
}

/// A query that met a stale file load unwinds the queries that wait on it
/// with a propagated panic, before the file's change counts as a write. The
/// run is cancelled all the same, whether it took its snapshot or not.
#[test]
fn a_propagated_panic_of_a_stale_load_is_a_cancellation() {
    let mut writer = Writer::new();
    let (run, _) = writer.start::<()>(Reruns::ALWAYS, |snapshots| {
        let snapshot = snapshots.next_snapshot()?;
        vlie_salsa::Db::mark_stale_load(&snapshot);
        drop(snapshot);
        propagate()
    });
    writer.answer();
    assert!(matches!(block_on(run), Run::Cancelled), "a taken one");

    let mut writer = Writer::new();
    vlie_salsa::Db::mark_stale_load(&writer.db);
    let (run, _) = writer.start::<()>(Reruns::ALWAYS, |_| propagate());
    assert!(matches!(block_on(run), Run::Cancelled), "an untaken one");
}

/// A panic of the work itself says what it is, so nothing is asked for it.
#[test]
fn a_panic_of_the_work_is_reported_with_its_message() {
    let mut writer = Writer::new();
    let (run, _) = writer.start::<()>(Reruns::ALWAYS, |snapshots| {
        drop(snapshots.next_snapshot());
        resume_unwind(Box::new("boom"))
    });
    assert!(matches!(block_on(run), Run::Panicked(message) if message == "boom"));
    assert!(writer.asks.try_recv().is_err());
}

/// REQ-1355: a superseded run gets no further snapshot of any kind, without
/// asking for one, and a propagated panic in it is a cancellation.
#[test]
fn a_superseded_run_gets_nothing_more() {
    let mut writer = Writer::new();
    let cancel = CancelHandle::untracked();
    let superseding = cancel.clone();
    let lease = Lease::new(Some(cancel), None);
    let (run, _) = writer.start_under(lease, Reruns::ALWAYS, move |snapshots| {
        drop(snapshots.next_snapshot()?);
        superseding.cancel_work();
        Some((
            snapshots.next_snapshot().is_some(),
            snapshots.again().is_some(),
            snapshots.current().is_some(),
            snapshots.revision_moved(),
        ))
    });
    assert!(matches!(
        block_on(run),
        Run::Done((false, false, false, true))
    ));
    assert!(writer.asks.try_recv().is_err(), "the run asked");
}

/// REQ-1355: a run superseded before it took its first snapshot drops it
/// instead, so no write waits on it.
#[test]
fn a_superseded_run_drops_its_untaken_first_snapshot() {
    let db = VlieDatabase::new();
    let cancel = CancelHandle::untracked();
    let lease = Lease::new(Some(cancel.clone()), None);
    let mut snapshots = Snapshots::new(db.clone(), &lease);
    assert_eq!(db.outstanding_snapshots(), 1);
    cancel.cancel_work();
    assert!(snapshots.next_snapshot().is_none());
    assert_eq!(db.outstanding_snapshots(), 0);
}

/// REQ-1355: a run superseded while the main loop still has to answer it
/// gets no snapshot, and none stays behind.
#[test]
fn superseding_a_waiting_ask_leaves_no_snapshot() {
    type Take = fn(&mut Snapshots) -> Option<VlieDatabase>;
    let takes: [(&str, Take); 2] = [
        ("next", Snapshots::next_snapshot),
        ("again", Snapshots::again),
    ];
    for (name, take) in takes {
        let mut writer = Writer::new();
        let cancel = CancelHandle::untracked();
        let lease = Lease::new(Some(cancel.clone()), None);
        let (run, _) = writer.start_under(lease, Reruns::ALWAYS, move |snapshots| {
            drop(snapshots.next_snapshot()?);
            take(snapshots).map(drop)
        });
        let ask = writer.ask();
        cancel.cancel_work();
        let identity = writer.identity.clone();
        ask.deliver(&identity, writer.access());
        assert_eq!(writer.db.outstanding_snapshots(), 0, "{name}");
        assert!(matches!(block_on(run), Run::Cancelled), "{name}");
    }
}

/// An ask answered by another workspace's writer ends the run: equal
/// revision counts there say nothing about the files the run reads.
#[test]
fn another_workspace_answers_no_ask() {
    let mut writer = Writer::new();
    let (run, _) = writer.start(Reruns::TO_COMPLETION, |snapshots| {
        drop(snapshots.next_snapshot()?);
        snapshots.next_snapshot().map(drop)
    });
    writer.ask().deliver(&Arc::default(), writer.access());
    assert!(matches!(block_on(run), Run::Cancelled));
    assert_eq!(writer.db.outstanding_snapshots(), 0);
}

/// A shutdown answers no ask, neither one that waits for its turn nor one
/// that comes later, and the run ends instead of waiting for ever.
#[test]
fn a_shutdown_ends_a_run_that_asks() {
    let mut writer = Writer::new();
    let (run, _) = writer.start(Reruns::TO_COMPLETION, |snapshots| {
        drop(snapshots.next_snapshot()?);
        let waiting = snapshots.next_snapshot().is_some();
        let late = (
            snapshots.again().is_some(),
            snapshots.current().is_some(),
            snapshots.revision_moved(),
        );
        Some((waiting, late))
    });
    let ask = writer.ask();
    writer.shut_down();
    drop(ask);
    assert!(matches!(
        block_on(run),
        Run::Done((false, (false, false, true)))
    ));
}

/// REQ-1300: a run keeps its background permit while it waits for a newer
/// snapshot, so a request that waits for one doesn't start beside it.
#[test]
fn a_run_keeps_its_permit_across_snapshots() {
    let mut writer = Writer::new();
    let pool = Arc::new(Semaphore::new(1));
    let permit: Arc<OwnedSemaphorePermit> = Arc::new(pool.clone().try_acquire_owned().unwrap());
    let lease = Lease::new(None, Some(permit));
    let (run, _) = writer.start_under(lease, Reruns::ALWAYS, |snapshots| {
        drop(snapshots.next_snapshot()?);
        snapshots.next_snapshot().map(drop)
    });
    let ask = writer.ask();
    assert_eq!(pool.available_permits(), 0);
    let identity = writer.identity.clone();
    ask.deliver(&identity, writer.access());
    assert!(matches!(block_on(run), Run::Done(())));
    assert_eq!(pool.available_permits(), 1);
}

/// A deferred run starts on a later revision than it was asked for, which
/// every copy of its request state then counts changes from.
#[test]
fn a_late_start_moves_the_revision_changes_are_counted_from() {
    let writer = Writer::new();
    let resume = writer.resume(Reruns::ALWAYS);
    let lease = Lease::default().resuming(resume.clone());
    resume.started_at(version(EDIT));
    let held = lease.resume().expect("a resuming lease");
    assert_eq!(held.latest(), version(EDIT));
    assert!(Lease::default().resume().is_none());
}
