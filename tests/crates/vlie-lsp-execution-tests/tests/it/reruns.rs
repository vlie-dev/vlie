// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs that a change cancels and their reruns, as the main loop and the
//! analysis threads make them together.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use parking_lot::Mutex;
use tokio::sync::mpsc::unbounded_channel;
use vlie_core::FileId;
use vlie_lsp_execution::{Lease, start_on};
use vlie_lsp_scheduling::execution::Run;
use vlie_lsp_scheduling::retry::{Rerun, with_reruns};
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion};
use vlie_lsp_scheduling::snapshots::SnapshotGuard;
use vlie_runtime::scheduler::Scheduler;
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::scheduling::{hold_until_cancelled, holding, text_of, write_within};

const FILE: FileId = FileId::new(0);

/// Run work that reruns as `reruns` allow. Its first run holds its snapshot
/// until a change to `class B {}` cancels it, which the main loop reports
/// with `internal_changes` internal changes and `reloads` reloads. Returns
/// the work's outcome and how many runs it took.
async fn change_during_a_run(
    reruns: Reruns,
    internal_changes: u64,
    reloads: u64,
) -> (Result<String, Run<String>>, usize) {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let db = holding(VlieDatabase::new(), FILE, "class A {}");
    let guard = Mutex::new(SnapshotGuard::default());
    let runs = Arc::new(AtomicUsize::new(0));
    let (started, wait_started) = mpsc::channel();
    let run_on = |snapshot: VlieDatabase| {
        let (runs, started) = (runs.clone(), started.clone());
        let work = move |db: &VlieDatabase| {
            if runs.fetch_add(1, Ordering::SeqCst) == 0 {
                hold_until_cancelled(db, &started);
            }
            text_of(db, FILE)
        };
        start_on(
            &scheduler,
            snapshot,
            work,
            &mut guard.lock(),
            Lease::default(),
        )
    };
    let first = run_on(db.clone());
    let (written, changes) = unbounded_channel();
    let writer = tokio::task::spawn_blocking(move || {
        wait_started.recv().unwrap();
        // The edit waits for the running snapshot to unwind and drop.
        let db = write_within(db, FILE, "class B {}");
        let version = SnapshotVersion::new(internal_changes, reloads, 0, 1);
        written.send((db.clone(), version)).unwrap();
        db
    });
    let changes = tokio::sync::Mutex::new(changes);
    // As the main loop does, start the rerun once the edit is in.
    let fresh = async |started, kind, permit| {
        let (snapshot, version) = changes.lock().await.recv().await?;
        let rerun = if version.permits(started, reruns, kind) {
            Rerun::Started {
                run: run_on(snapshot),
                version,
            }
        } else {
            Rerun::Refused
        };
        Some((rerun, permit))
    };
    let answered = with_reruns(
        Some(first),
        SnapshotVersion::default(),
        reruns,
        None,
        || None,
        fresh,
    )
    .await;
    writer.await.unwrap();
    (answered, runs.load(Ordering::SeqCst))
}

fn answers_the_new_text((answered, runs): (Result<String, Run<String>>, usize)) -> bool {
    matches!(answered, Ok(text) if text == "class B {}") && runs == 2
}

fn ends_cancelled((answered, runs): (Result<String, Run<String>>, usize)) -> bool {
    matches!(answered, Err(Run::Cancelled)) && runs == 1
}

/// REQ-9922: an edit that lands while a request runs cancels the run,
/// and the request answers from a rerun on the edited text, never as
/// cancelled.
#[tokio::test]
async fn an_edit_during_a_request_gets_an_answer_on_the_new_text() {
    assert!(answers_the_new_text(
        change_during_a_run(Reruns::AFTER_EDITS, 0, 0).await
    ));
}

/// REQ-9816: an edit ends a diagnostic pull's run, and the pull with it.
#[tokio::test]
async fn an_edit_during_work_that_never_reruns_cancels_it() {
    assert!(ends_cancelled(
        change_during_a_run(Reruns::NEVER, 0, 0).await
    ));
}

/// REQ-9817: an internal change, such as a project reload, that lands
/// while a request runs answers it as cancelled, with no rerun.
#[tokio::test]
async fn an_internal_change_during_a_request_cancels_it() {
    assert!(ends_cancelled(
        change_during_a_run(Reruns::AFTER_EDITS, 1, 0).await
    ));
}

/// A job an internal change cancels, such as a publish the
/// new usage counts cancel after a save, runs again on the newer
/// revision and delivers, because nothing else does its work again.
#[tokio::test]
async fn a_job_an_internal_change_cancels_still_delivers() {
    assert!(answers_the_new_text(
        change_during_a_run(Reruns::AFTER_INTERNAL, 1, 0).await
    ));
}

/// A job an edit cancels is dropped when the edit starts its own, and
/// runs again when no edit does its work.
#[tokio::test]
async fn a_job_an_edit_cancels_reruns_only_when_no_edit_redoes_it() {
    assert!(ends_cancelled(
        change_during_a_run(Reruns::AFTER_INTERNAL, 0, 0).await
    ));
    assert!(answers_the_new_text(
        change_during_a_run(Reruns::ALWAYS, 0, 0).await
    ));
}

/// REQ-9865: a reload gives every file a new id, so a job prepared
/// before it never runs again, its indexing starting its own, while a
/// request the client can't send again runs on after it.
#[tokio::test]
async fn after_a_reload_only_a_request_to_completion_runs_again() {
    for reruns in [Reruns::AFTER_INTERNAL, Reruns::ALWAYS] {
        assert!(
            ends_cancelled(change_during_a_run(reruns, 1, 1).await),
            "{reruns:?}"
        );
    }
    assert!(answers_the_new_text(
        change_during_a_run(Reruns::TO_COMPLETION, 1, 1).await
    ));
}
