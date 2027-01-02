// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use gen_lsp_types::{HoverRequest, TraceValue};
use parking_lot::Mutex;
use tokio::sync::oneshot;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_core::FileId;
use vlie_lsp_execution::{Lease, grant, start_on};
use vlie_lsp_scheduling::execution::Run;
use vlie_lsp_scheduling::revisions::{Reruns, StartKind};
use vlie_lsp_session::executor::{
    indexed, on_each_job, on_job, on_job_if, on_snapshot, register, resume_waiting, spawn_prepared,
    spawn_resuming_job, workspace_turn,
};
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::ServerState;
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::{Durability, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_test_mocks::scheduling::{hold_until_cancelled, holding, occupied, text_of};

use crate::support::state::{closed_client, closed_state};
use crate::support::wire::Wire;

/// A reload cancels work on the old database before it reassigns file
/// ids.
#[tokio::test]
async fn reload_cancels_the_old_revision() {
    let mut state = closed_state();
    let scheduler = Scheduler::new(1, 1).unwrap();
    let (entered, wait) = mpsc::channel();
    let snapshot = state.snapshot();
    let run = start_on(
        &scheduler,
        snapshot,
        move |snapshot: &VlieDatabase| hold_until_cancelled(snapshot, &entered),
        &mut state.workspace.snapshots,
        Lease::default(),
    );
    wait.recv_timeout(Duration::from_secs(30)).unwrap();
    state.reload();
    assert!(matches!(run.await, Run::Cancelled));
}

/// REQ-1299: dropping an ordinary request must release its queued
/// snapshot even when no analysis worker is free.
#[test]
fn cancelling_an_ordinary_request_releases_its_queued_snapshot() {
    let (runtime, release) = occupied();
    let _entered = runtime.enter(Lane::Interactive);
    let mut state = closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let run = on_snapshot::<HoverRequest, _, _>(&mut state, 0, |_| 42);
    assert_eq!(state.workspace.db.outstanding_snapshots(), 1);
    drop(run);
    let remaining = state.workspace.db.outstanding_snapshots();
    // Release the workers before asserting, including on failure.
    release.send(()).unwrap();
    assert_eq!(remaining, 0);
}

/// Dropping a snapshot for I/O or another diagnostic round must not
/// allow its handles to be read from a replacement storage.
#[test]
fn a_storage_rebuild_refuses_in_run_reads_but_allows_fresh_work() {
    let mut state = closed_state();
    let file = FileId::new(0);
    state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
    let started = state.snapshot_version();
    let snapshot = state.snapshot();
    assert_eq!(text_of(&snapshot, file), "class A {}");
    drop(snapshot);
    vlie_lsp_session::idle::rebuild(&mut state);
    let current = state.snapshot_version();
    assert!(
        !current.has_inputs_of(started),
        "a later read must refuse the old storage"
    );
    let access = state.snapshot_access();
    assert!(grant(access, started, Reruns::TO_COMPLETION, None).is_none());
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
    assert!(current.permits(started, Reruns::AFTER_INTERNAL, StartKind::Rerun));
    assert!(current.permits(started, Reruns::TO_COMPLETION, StartKind::Rerun));
    assert_eq!(text_of(&state.workspace.db, file), "class A {}");
}

#[tokio::test]
async fn workspace_turn_waits_for_scans_and_dropping_pending_turn_cancels_before_run() {
    enum Step {
        BlockScans,
        FinishIndex(oneshot::Sender<usize>),
        FinishMembership,
        Fence(oneshot::Sender<usize>),
    }

    assert!(workspace_turn(&closed_client(), |_| {}).is_err());

    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let ran = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&ran);
    let (session, client) = vlie_lsp_session::transport::Session::new(move |client| {
        let filter = client.filter().clone();
        let mut router = Router::new(ServerState::new(client), filter);
        register(&mut router);
        router.event::<Step>(move |state, step| {
            match step {
                Step::BlockScans => {
                    state.workspace.rebuilds.reloaded();
                    state.workspace.membership.begin_file_operations();
                }
                Step::FinishIndex(reply) => {
                    indexed(state);
                    let _ = reply.send(seen.load(Ordering::SeqCst));
                }
                Step::FinishMembership => {
                    state.workspace.membership.forget();
                    resume_waiting(state);
                }
                Step::Fence(reply) => {
                    let _ = reply.send(seen.load(Ordering::SeqCst));
                }
            }
            ControlFlow::Continue(())
        });
        router
    });

    // Queue a turn before the loop starts and drop `PendingTurn` immediately:
    // its captured `Arc` must drop right away and the closure must never run.
    let token = Arc::new(());
    let held = Arc::clone(&token);
    let cancelled_count = Arc::clone(&ran);
    let pending = workspace_turn(&client, move |_| {
        drop(held);
        cancelled_count.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    assert_eq!(Arc::strong_count(&token), 2);
    drop(pending);
    assert_eq!(Arc::strong_count(&token), 1);

    let loop_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });

    let (fence_tx, fence_rx) = oneshot::channel();
    client.emit(Step::Fence(fence_tx)).unwrap();
    assert_eq!(fence_rx.await.unwrap(), 0);

    // Park one turn behind both index and membership scans, plus a second
    // turn whose `PendingTurn` is dropped while parked.
    client.emit(Step::BlockScans).unwrap();
    let (done_tx, done_rx) = oneshot::channel();
    let live_count = Arc::clone(&ran);
    let _live_turn = workspace_turn(&client, move |state| {
        live_count.fetch_add(1, Ordering::SeqCst);
        let _ = done_tx.send(state.workspace.rebuilds.is_ready());
    })
    .unwrap();

    let parked_token = Arc::new(());
    let parked_held = Arc::clone(&parked_token);
    let dropped_count = Arc::clone(&ran);
    let parked_pending = workspace_turn(&client, move |_| {
        drop(parked_held);
        dropped_count.fetch_add(10, Ordering::SeqCst);
    })
    .unwrap();

    let (after_index_tx, after_index_rx) = oneshot::channel();
    client.emit(Step::FinishIndex(after_index_tx)).unwrap();
    assert_eq!(
        after_index_rx.await.unwrap(),
        0,
        "workspace_turn must still wait while membership discovery is pending"
    );
    drop(parked_pending);
    assert_eq!(Arc::strong_count(&parked_token), 1);

    client.emit(Step::FinishMembership).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(10), done_rx)
            .await
            .unwrap()
            .unwrap()
    );
    assert_eq!(ran.load(Ordering::SeqCst), 1);

    drop(client_io);
    let _ = loop_task.await;
}

#[tokio::test(flavor = "multi_thread")]
async fn spawn_prepared_on_job_and_on_each_job_route_latest_versus_every_result() {
    #[derive(Debug, PartialEq, Eq)]
    struct LatestOnly(&'static str);
    #[derive(Debug, PartialEq, Eq)]
    struct SelectiveTrace {
        label: &'static str,
        report: bool,
    }
    #[derive(Debug, PartialEq, Eq)]
    struct EveryScope(u32);
    enum Trigger {
        Supersede(mpsc::Receiver<()>, mpsc::Sender<()>),
        Selective(bool),
        PanicJob,
        Every,
    }

    let latest_seen = Arc::new(Mutex::new(Vec::new()));
    let selective_seen = Arc::new(Mutex::new(Vec::new()));
    let every_seen = Arc::new(Mutex::new(Vec::new()));
    let latest_sink = Arc::clone(&latest_seen);
    let selective_sink = Arc::clone(&selective_seen);
    let every_sink = Arc::clone(&every_seen);

    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp_session::transport::Session::new(move |client| {
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        state
            .window
            .configure(Some(&TraceValue::Messages), false, false);
        let mut router = Router::new(state, filter);
        register(&mut router);
        on_job::<LatestOnly>(&mut router, move |_, item| {
            latest_sink.lock().push(item.0);
        });
        on_job_if::<SelectiveTrace>(&mut router, move |_, item| {
            selective_sink.lock().push(item.label);
            item.report
        });
        on_each_job::<EveryScope>(&mut router, move |_, item| {
            every_sink.lock().push(item.0);
        });
        router.event::<Trigger>(|state, trigger| {
            match trigger {
                Trigger::Supersede(hold_first, entered_first) => {
                    let gate = Arc::new(Mutex::new(Some((hold_first, entered_first))));
                    spawn_prepared(state, "latest-kind", Reruns::NEVER, move |_| {
                        let pair = gate.lock().take();
                        move |_: &VlieDatabase| {
                            if let Some((hold, entered)) = pair {
                                entered.send(()).unwrap();
                                let _ = hold.recv();
                            }
                            LatestOnly("first")
                        }
                    });
                    spawn_prepared(state, "latest-kind", Reruns::NEVER, |_| {
                        |_: &VlieDatabase| LatestOnly("second")
                    });
                }
                Trigger::Selective(report) => {
                    let label = if report { "traced" } else { "silent" };
                    spawn_prepared(state, "selective-kind", Reruns::NEVER, move |_| {
                        move |_: &VlieDatabase| SelectiveTrace { label, report }
                    });
                }
                Trigger::PanicJob => {
                    spawn_prepared(state, "panic-kind", Reruns::NEVER, |_| {
                        |_: &VlieDatabase| -> LatestOnly { panic!("job exploded") }
                    });
                }
                Trigger::Every => {
                    for scope in [10, 20, 30] {
                        spawn_prepared(state, "scoped-kind", Reruns::NEVER, move |_| {
                            move |_: &VlieDatabase| EveryScope(scope)
                        });
                    }
                }
            }
            ControlFlow::Continue(())
        });
        router
    });
    let loop_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    let mut wire = Wire::over(client_io);

    let (release_first, hold_first) = mpsc::channel();
    let (entered_tx, entered_rx) = mpsc::channel();
    client
        .emit(Trigger::Supersede(hold_first, entered_tx))
        .unwrap();
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    wire.until(|m| m["method"] == "$/logTrace" && m["params"]["message"] == "latest-kind finished")
        .await;
    release_first.send(()).unwrap();

    client.emit(Trigger::Selective(false)).unwrap();
    client.emit(Trigger::PanicJob).unwrap();
    let panic_log = wire
        .until(|m| {
            m["method"] == "window/logMessage"
                && m["params"]["message"]
                    .as_str()
                    .is_some_and(|s| s.contains("the panic-kind job panicked: job exploded"))
        })
        .await;
    assert_eq!(panic_log["params"]["type"], 1);

    client.emit(Trigger::Every).unwrap();
    client.emit(Trigger::Selective(true)).unwrap();
    wire.until(|m| {
        m["method"] == "$/logTrace" && m["params"]["message"] == "selective-kind finished"
    })
    .await;

    tokio::time::timeout(Duration::from_secs(10), async {
        while every_seen.lock().len() < 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();

    assert_eq!(*latest_seen.lock(), ["second"]);
    assert_eq!(*selective_seen.lock(), ["silent", "traced"]);
    let mut scopes = every_seen.lock().clone();
    scopes.sort_unstable();
    assert_eq!(scopes, [10, 20, 30]);
    assert!(
        !wire
            .seen()
            .iter()
            .filter(|m| m["method"] == "$/logTrace")
            .any(|m| m["params"]["message"] == "selective-kind finished"),
        "on_job_if returning false must not emit a finished trace"
    );

    drop(wire);
    let _ = loop_task.await;
}

#[tokio::test(flavor = "multi_thread")]
async fn spawn_resuming_job_advances_across_edits_via_registered_snapshot_loopback() {
    #[derive(Debug, PartialEq, Eq)]
    struct ResumedTexts(Vec<String>);

    enum Action {
        StartEditJob(mpsc::Sender<()>, mpsc::Receiver<()>),
        EditFile(&'static str),
        StartInternalJob(mpsc::Sender<()>, mpsc::Receiver<()>, oneshot::Sender<()>),
        InternalMutation,
    }

    let file = FileId::new(0);
    let delivered = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let delivered_sink = Arc::clone(&delivered);

    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp_session::transport::Session::new(move |client| {
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
        let mut router = Router::new(state, filter);
        register(&mut router);
        on_job::<ResumedTexts>(&mut router, move |_, item| {
            delivered_sink.lock().push(item.0);
        });
        router.event::<Action>(move |state, action| {
            match action {
                Action::StartEditJob(round_one_tx, proceed_rx) => {
                    let gate = Mutex::new(Some((round_one_tx, proceed_rx)));
                    spawn_resuming_job(state, "resuming-edit", Reruns::AFTER_EDITS, move |snaps| {
                        let first = snaps.next_snapshot()?;
                        let t1 = text_of(&first, file);
                        drop(first);
                        if let Some((tx, rx)) = gate.lock().take() {
                            tx.send(()).unwrap();
                            rx.recv().unwrap();
                        }
                        let second = snaps.next_snapshot()?;
                        let t2 = text_of(&second, file);
                        Some(ResumedTexts(vec![t1, t2]))
                    });
                }
                Action::EditFile(next_text) => {
                    state.before_db_mutation(Update::DocumentEdit);
                    apply_vfs_changes(
                        &mut state.workspace.db,
                        &[VfsChange::modify(file, next_text.into(), Durability::LOW)],
                    );
                }
                Action::StartInternalJob(round_one_tx, proceed_rx, stopped_tx) => {
                    let gate = Mutex::new(Some((round_one_tx, proceed_rx, stopped_tx)));
                    spawn_resuming_job(
                        state,
                        "resuming-internal",
                        Reruns::AFTER_EDITS,
                        move |snaps| {
                            let first = snaps.next_snapshot()?;
                            drop(first);
                            let (tx, rx, stopped) = gate.lock().take()?;
                            tx.send(()).unwrap();
                            rx.recv().unwrap();
                            let next = snaps.next_snapshot();
                            assert!(next.is_none(), "internal change must refuse AFTER_EDITS");
                            let _ = stopped.send(());
                            None::<()>
                        },
                    );
                }
                Action::InternalMutation => {
                    state.internal_change();
                    state.before_db_mutation(Update::Configuration);
                }
            }
            ControlFlow::Continue(())
        });
        router
    });
    let loop_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });

    let (r1_tx, r1_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel();
    client.emit(Action::StartEditJob(r1_tx, go_rx)).unwrap();
    r1_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    client.emit(Action::EditFile("class B {}")).unwrap();
    go_tx.send(()).unwrap();

    tokio::time::timeout(Duration::from_secs(10), async {
        while delivered.lock().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        *delivered.lock(),
        vec![vec!["class A {}".to_owned(), "class B {}".to_owned()]]
    );

    // An internal change refuses `Snapshots::next_snapshot()` for an AFTER_EDITS
    // resuming job, ending it as cancelled without delivering a stale result.
    let (r2_tx, r2_rx) = mpsc::channel();
    let (go2_tx, go2_rx) = mpsc::channel();
    let (stopped_tx, stopped_rx) = oneshot::channel();
    client
        .emit(Action::StartInternalJob(r2_tx, go2_rx, stopped_tx))
        .unwrap();
    r2_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    client.emit(Action::InternalMutation).unwrap();
    go2_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), stopped_rx)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delivered.lock().len(), 1);

    drop(client_io);
    let _ = loop_task.await;
}
