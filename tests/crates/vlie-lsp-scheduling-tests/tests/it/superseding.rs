// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Uri;
use tokio::sync::oneshot::error::TryRecvError;
use vlie_lsp_scheduling::snapshots::SnapshotGuard;
use vlie_lsp_scheduling::superseding::{CancelHandle, Superseding, Ticket};
use vlie_salsa::VlieDatabase;

/// Whether requests for `first` and then `second` are for one document, so
/// the second supersedes the first.
fn supersedes(first: &str, second: &str) -> bool {
    let tracker = Superseding::default();
    let earlier = tracker.begin(&Uri::from(first));
    let later = tracker.begin(&Uri::from(second));
    assert!(!later.cancel.is_cancelled(), "{second}");
    earlier.cancel.is_cancelled()
}

/// Whether the tracker ends `ticket`'s request when `uri` closes, which it
/// does only for a request it still tracks.
fn is_tracked(tracker: &Superseding, uri: &Uri, ticket: &Ticket) -> bool {
    assert!(!ticket.cancel.is_cancelled());
    tracker.did_close(uri);
    ticket.cancel.is_cancelled()
}

/// REQ-1355: a second request for the same document supersedes the
/// first, which wakes, and the first ending leaves the second tracked.
#[test]
fn a_newer_request_for_the_same_document_supersedes_the_first() {
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Twice.java");
    let other = Uri::from("file:///comp/Other.java");
    let mut first = tracker.begin(&uri);
    let unrelated = tracker.begin(&other);
    assert!(!first.cancel.is_cancelled());
    assert_eq!(first.superseded.try_recv(), Err(TryRecvError::Empty));
    let second = tracker.begin(&uri);
    assert!(first.cancel.is_cancelled());
    assert_eq!(first.superseded.try_recv(), Ok(()));
    assert!(!unrelated.cancel.is_cancelled());
    drop(first);
    assert!(is_tracked(&tracker, &uri, &second));
    assert!(is_tracked(&tracker, &other, &unrelated));
}

/// REQ-1355: of a burst of requests for one document only the newest stays.
#[test]
fn only_the_newest_request_of_a_burst_stays() {
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Burst.java");
    let burst: Vec<Ticket> = (0..5).map(|_| tracker.begin(&uri)).collect();
    let cancelled: Vec<bool> = burst
        .iter()
        .map(|ticket| ticket.cancel.is_cancelled())
        .collect();
    assert_eq!(cancelled, [true, true, true, true, false]);
}

/// REQ-1355: each method has a tracker of its own, so a request of another
/// method for the document is left alone.
#[test]
fn trackers_of_other_methods_leave_a_request_alone() {
    let (completions, others) = (Superseding::default(), Superseding::default());
    let uri = Uri::from("file:///comp/Methods.java");
    let completion = completions.begin(&uri);
    let _other = others.begin(&uri);
    others.did_close(&uri);
    assert!(!completion.cancel.is_cancelled());
}

/// REQ-1355: two spellings of one document's URI name one document, and
/// near ones name two.
#[test]
fn a_document_is_known_by_every_spelling_of_its_uri() {
    for (first, second, same) in [
        ("file:///c/A.java", "file://localhost/c/A.java", true),
        ("file:///c/A.java", "file:///c/%41.java", true),
        ("file:///c/A.java", "file:///c/./d/../A.java", true),
        ("file:///c/A.java", "file:///c/B.java", false),
        (
            "vlie-lib:///jdk/Map%24Entry.java",
            "vlie-lib:///jdk/Map$Entry.java",
            true,
        ),
        (
            "vlie-lib:///jdk/Map$Entry.java",
            "vlie-lib:/jdk/Map%24Entry.java",
            true,
        ),
        (
            "vlie-lib:///jdk/Map.java",
            "vlie-lib:///jdk/Set.java",
            false,
        ),
        ("vlie-lib:///c/A.java", "file:///c/A.java", false),
        ("untitled:One", "untitled:One", true),
        ("untitled:One", "untitled:Two", false),
    ] {
        assert_eq!(supersedes(first, second), same, "{first} then {second}");
    }
}

/// REQ-1355: a document opened through a symbolic link is the document the
/// link names.
#[cfg(unix)]
#[test]
fn a_linked_path_is_the_document_it_names() {
    let folder = tempfile::tempdir().unwrap();
    let (real, link) = (folder.path().join("A.java"), folder.path().join("L.java"));
    std::fs::write(&real, "class A {}").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let uri = |path: &std::path::Path| vlie_lsp_protocol::uri::from_path(path).0;
    assert!(supersedes(&uri(&link), &uri(&real)));
}

/// REQ-1355: `didClose` ends the document's tracked request and
/// forgets it, and the request ending afterwards removes nothing it no
/// longer owns, such as a request for the reopened document.
#[test]
fn did_close_ends_the_tracked_request() {
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Close.java");
    let mut closed = tracker.begin(&uri);
    tracker.did_close(&uri);
    assert!(closed.cancel.is_cancelled());
    assert_eq!(closed.superseded.try_recv(), Ok(()));
    let reopened = tracker.begin(&uri);
    closed.done.finish();
    assert!(!reopened.cancel.is_cancelled());
    assert!(is_tracked(&tracker, &uri, &reopened));
}

/// Closing a document ends no request for another one, and closing one with
/// no request in flight does nothing.
#[test]
fn closing_another_document_ends_nothing() {
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Kept.java");
    let other = Uri::from("file:///comp/Closed.java");
    tracker.did_close(&other);
    let mut kept = tracker.begin(&uri);
    tracker.did_close(&other);
    assert!(!kept.cancel.is_cancelled());
    assert_eq!(kept.superseded.try_recv(), Err(TryRecvError::Empty));
}

/// REQ-1355: a request that answered is forgotten with nothing of it
/// cancelled, so neither a newer request nor a close reaches it.
#[test]
fn an_answered_request_is_forgotten() {
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Answered.java");
    let Ticket { cancel, done, .. } = tracker.begin(&uri);
    done.finish();
    assert!(!cancel.is_cancelled());
    let _newer = tracker.begin(&uri);
    tracker.did_close(&uri);
    assert!(!cancel.is_cancelled());
}

/// REQ-1299: a request the client gave up drops its future, which stops its
/// work and forgets it. Nothing wakes the future that is going.
#[test]
fn a_dropped_request_stops_its_work_and_is_forgotten() {
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Dropped.java");
    let Ticket {
        cancel,
        mut superseded,
        done,
    } = tracker.begin(&uri);
    drop(done);
    assert!(cancel.is_cancelled());
    let _newer = tracker.begin(&uri);
    assert_eq!(superseded.try_recv(), Err(TryRecvError::Empty));
}

/// A request that a newer one superseded may still answer, which leaves the
/// newer one tracked.
#[test]
fn a_late_answer_of_a_superseded_request_forgets_only_itself() {
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Late.java");
    let first = tracker.begin(&uri);
    let second = tracker.begin(&uri);
    first.done.finish();
    assert!(is_tracked(&tracker, &uri, &second));
}

/// REQ-1355: a newer request releases the snapshot the superseded one
/// still queued, so no write waits for it.
#[test]
fn superseding_releases_the_queued_snapshot() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Queued.java");
    let first = tracker.begin(&uri);
    let claim = guard.hand_off(db.clone());
    first.cancel.track_claim(&claim);
    assert_eq!(db.outstanding_snapshots(), 1);
    let _second = tracker.begin(&uri);
    assert_eq!(db.outstanding_snapshots(), 0);
    assert!(claim.take().is_none());
}

/// REQ-1355: a run that already took its snapshot keeps it until it sees
/// the cancellation.
#[test]
fn superseding_leaves_a_claimed_snapshot_to_its_run() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Running.java");
    let first = tracker.begin(&uri);
    let claim = guard.hand_off(db.clone());
    first.cancel.track_claim(&claim);
    let running = claim.take();
    let _second = tracker.begin(&uri);
    assert!(first.cancel.is_cancelled());
    assert!(running.is_some());
    assert_eq!(db.outstanding_snapshots(), 1);
}

/// REQ-1299: a request cancelled while its next run is being handed over
/// gives that run's snapshot back at once.
#[test]
fn a_snapshot_handed_to_a_cancelled_request_is_released() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let cancel = CancelHandle::untracked();
    cancel.cancel_work();
    let claim = guard.hand_off(db.clone());
    cancel.track_claim(&claim);
    assert_eq!(db.outstanding_snapshots(), 0);
    assert!(claim.take().is_none());
}

/// A rerun's snapshot takes the place of the one before it, so cancelling
/// releases the one that is queued now.
#[test]
fn cancelling_releases_the_snapshot_of_the_latest_run() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let cancel = CancelHandle::untracked();
    let first = guard.hand_off(db.clone());
    cancel.track_claim(&first);
    assert!(first.take().is_some());
    let second = guard.hand_off(db);
    cancel.track_claim(&second);
    assert!(!cancel.is_cancelled());
    cancel.cancel_work();
    assert!(cancel.is_cancelled());
    assert!(second.take().is_none());
}

#[test]
fn untracked_cancel_handle_propagates_across_clones_and_is_idempotent() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();

    let origin = CancelHandle::untracked();
    let worker_clone = origin.clone();
    let watcher_clone = worker_clone.clone();
    assert!(!origin.is_cancelled());
    assert!(!worker_clone.is_cancelled());
    assert!(!watcher_clone.is_cancelled());

    let queued = guard.hand_off(db.clone());
    worker_clone.track_claim(&queued);
    assert_eq!(db.outstanding_snapshots(), 1);

    watcher_clone.cancel_work();
    assert!(origin.is_cancelled());
    assert!(worker_clone.is_cancelled());
    assert!(watcher_clone.is_cancelled());
    assert_eq!(db.outstanding_snapshots(), 0);
    assert!(queued.take().is_none());

    // Repeated `cancel_work` calls and post-cancellation `track_claim` stay safe and immediate.
    origin.cancel_work();
    let late_claim = guard.hand_off(db.clone());
    origin.track_claim(&late_claim);
    assert_eq!(db.outstanding_snapshots(), 0);
    assert!(late_claim.take().is_none());
}

#[test]
fn done_finish_versus_unfinished_drop_controls_work_cancellation_and_snapshot_release() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Lifecycle.java");

    // 1. `Done::finish` untracks cleanly without cancelling or dropping the snapshot.
    let Ticket {
        cancel: finished_cancel,
        superseded: mut finished_rx,
        done: finished_done,
    } = tracker.begin(&uri);
    let kept_claim = guard.hand_off(db.clone());
    finished_cancel.track_claim(&kept_claim);
    finished_done.finish();

    assert!(!finished_cancel.is_cancelled());
    assert_eq!(finished_rx.try_recv(), Err(TryRecvError::Empty));
    tracker.did_close(&uri);
    assert!(!finished_cancel.is_cancelled());
    let running_db = kept_claim.take();
    assert!(running_db.is_some());
    drop(running_db);
    assert_eq!(db.outstanding_snapshots(), 0);

    // 2. Dropping `Done` without `finish()` cancels work, drops queued snapshot, and untracks.
    let Ticket {
        cancel: dropped_cancel,
        superseded: mut dropped_rx,
        done: dropped_done,
    } = tracker.begin(&uri);
    let dropped_claim = guard.hand_off(db.clone());
    dropped_cancel.track_claim(&dropped_claim);
    assert_eq!(db.outstanding_snapshots(), 1);

    drop(dropped_done);
    assert!(dropped_cancel.is_cancelled());
    assert_eq!(db.outstanding_snapshots(), 0);
    assert!(dropped_claim.take().is_none());
    assert_eq!(dropped_rx.try_recv(), Err(TryRecvError::Empty));

    drop(dropped_cancel);
    assert_eq!(dropped_rx.try_recv(), Err(TryRecvError::Closed));
}

#[test]
fn did_close_handles_unknown_repeated_and_superseded_generations_across_uri_spellings() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let tracker = Superseding::default();

    // Unknown close on empty tracker is a no-op.
    tracker.did_close(&Uri::from("file:///comp/NeverOpened.java"));

    let canonical = Uri::from("file:///comp/Active.java");
    let localhost_spelling = Uri::from("file://localhost/comp/%41ctive.java");

    let mut gen1 = tracker.begin(&canonical);
    let mut gen2 = tracker.begin(&canonical);
    assert!(gen1.cancel.is_cancelled());
    assert_eq!(gen1.superseded.try_recv(), Ok(()));

    let gen2_claim = guard.hand_off(db.clone());
    gen2.cancel.track_claim(&gen2_claim);

    // Dropping superseded `gen1` leaves `gen2` active.
    drop(gen1);
    assert!(!gen2.cancel.is_cancelled());
    assert_eq!(db.outstanding_snapshots(), 1);

    // Closing an unrelated URI leaves `gen2` active.
    tracker.did_close(&Uri::from("file:///comp/Other.java"));
    assert!(!gen2.cancel.is_cancelled());

    // Closing under an alternate spelling cancels `gen2` and releases its queued snapshot.
    tracker.did_close(&localhost_spelling);
    assert!(gen2.cancel.is_cancelled());
    assert_eq!(gen2.superseded.try_recv(), Ok(()));
    assert_eq!(db.outstanding_snapshots(), 0);
    assert!(gen2_claim.take().is_none());

    // Repeated `did_close` is a harmless no-op, and reopening starts fresh.
    tracker.did_close(&canonical);
    let gen3 = tracker.begin(&canonical);
    assert!(!gen3.cancel.is_cancelled());
}

#[test]
fn vlie_lib_and_custom_opaque_uris_partition_document_keys_accurately() {
    let tracker = Superseding::default();

    // Valid `vlie-lib:` URIs normalize case-insensitive scheme, empty authority, and escapes.
    let lib_first = tracker.begin(&Uri::from("vlie-lib:///0a1b-21/pkg/Outer$Inner.kt"));
    let lib_second = tracker.begin(&Uri::from("VLIE-LIB:/0a1b-21/pkg/Outer%24Inner.kt"));
    assert!(lib_first.cancel.is_cancelled());
    assert!(!lib_second.cancel.is_cancelled());

    // A `vlie-lib://host/...` URI with non-empty authority fails `library_path` and stays distinct.
    let malformed_lib = tracker.begin(&Uri::from("vlie-lib://remote/0a1b-21/pkg/Outer$Inner.kt"));
    assert!(!lib_second.cancel.is_cancelled());
    assert!(!malformed_lib.cancel.is_cancelled());

    tracker.did_close(&Uri::from("vlie-lib:///0a1b-21/pkg/Outer%24Inner.kt"));
    assert!(lib_second.cancel.is_cancelled());
    assert!(!malformed_lib.cancel.is_cancelled());

    // Custom non-file schemes compare by exact raw URI text.
    let untitled_a = tracker.begin(&Uri::from("untitled:Scratch-1"));
    let inmemory_a = tracker.begin(&Uri::from("inmemory:///buffer/1?rev=1"));
    let inmemory_b = tracker.begin(&Uri::from("inmemory:///buffer/1?rev=2"));
    assert!(!untitled_a.cancel.is_cancelled());
    assert!(!inmemory_a.cancel.is_cancelled());
    assert!(!inmemory_b.cancel.is_cancelled());

    tracker.did_close(&Uri::from("untitled:Scratch-1"));
    assert!(untitled_a.cancel.is_cancelled());
    assert!(!inmemory_a.cancel.is_cancelled());
}
