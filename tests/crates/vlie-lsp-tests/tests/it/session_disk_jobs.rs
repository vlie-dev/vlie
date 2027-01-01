// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::router::Router;
use vlie_lsp_execution::disk::run_job;
use vlie_lsp_session::executor::jobs::{DiskKind, DiskOrigin, on_disk, on_job, spawn_disk_job};
use vlie_lsp_scheduling::execution::Run;

/// REQ-1305: a live disk request pins no database revision and
/// allows a real editor change to land before its worker is released.
#[tokio::test]
async fn delayed_disk_request_does_not_hold_a_snapshot_or_delay_an_edit() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};

    enum Disk {}
    impl Request for Disk {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/disk");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum Inspect {}
    impl Request for Inspect {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/inspect");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    let uri = vlie_lsp_session::uri::from_path(&path).0;
    let (entered, wait) = tokio::sync::oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel::<()>();
    let pending = parking_lot::Mutex::new(Some((entered, blocked)));
    let scheduler = vlie_runtime::scheduler::Scheduler::new(1, 1).unwrap();
    let mut wire =
        vlie_lsp_tests::wire::Wire::serve_with_scheduler(scheduler, move |router| {
            router
                .request::<Disk, _>(move |state, _| {
                    let (entered, blocked) = pending.lock().take().unwrap();
                    on_disk(
                        state,
                        &state.roots,
                        move || {
                            entered.send(()).unwrap();
                            blocked.recv().unwrap();
                        },
                        |_, ()| Ok(json!("finished")),
                    )
                })
                .request::<Inspect, _>(move |state, _| {
                    let file = state.workspace.vfs.lookup(&path).unwrap();
                    let text = state
                        .workspace
                        .db
                        .lookup_file(file)
                        .unwrap()
                        .content(&state.workspace.db);
                    std::future::ready(Ok(json!({
                        "snapshots": state.workspace.db.outstanding_snapshots(),
                        "text": text.as_ref(),
                    })))
                });
        });
    wire.initialize_ready(json!({
        "rootUri": vlie_lsp_session::uri::from_path(folder.path()).0,
        "capabilities": {},
        "initializationOptions": {"trusted": false},
        "trace": "messages"
    }))
    .await;
    wire.notify("textDocument/didOpen", json!({
        "textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": "class A {}"}
    })).await;
    wire.wait_for_usage_collection().await;
    wire.send_request(1, "test/disk", Value::Null).await;
    tokio::time::timeout(std::time::Duration::from_secs(10), wait)
        .await
        .unwrap()
        .unwrap();
    wire.send_request(2, "test/inspect", Value::Null).await;
    let before = wire.response(2).await;
    assert_eq!(before["result"]["snapshots"], 0, "{before}");
    assert_eq!(before["result"]["text"], "class A {}");
    wire.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": "class B {}"}]
        }),
    )
    .await;
    wire.send_request(3, "test/inspect", Value::Null).await;
    assert_eq!(wire.response(3).await["result"]["text"], "class B {}");
    release.send(()).unwrap();
    assert_eq!(wire.response(1).await["result"], "finished");
}

/// A notification job under an obsolete watch generation cannot
/// publish an effect even if its disk work completes successfully.
#[tokio::test]
async fn delayed_disk_notification_drops_its_obsolete_effect() {
    use gen_lsp_types::{
        LspNotificationMethod, LspRequestMethod, MessageDirection, Notification, Request,
    };
    use serde_json::{Value, json};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    enum DiskNotice {}
    impl Notification for DiskNotice {
        type Params = Value;
        const METHOD: LspNotificationMethod<'static> =
            LspNotificationMethod::Custom("test/diskNotice");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum Invalidate {}
    impl Request for Invalidate {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/invalidate");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    let (entered, wait) = tokio::sync::oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel::<()>();
    let (finished, result) = tokio::sync::oneshot::channel();
    let pending = parking_lot::Mutex::new(Some((entered, blocked, finished)));
    let delivered = Arc::new(AtomicUsize::new(0));
    let effects = delivered.clone();
    let mut wire = vlie_lsp_tests::wire::Wire::serve(move |router| {
        router
            .notification::<DiskNotice>(move |state, _| {
                let (entered, blocked, finished) = pending.lock().take().unwrap();
                let effects = effects.clone();
                let ran = on_disk(
                    state,
                    &[],
                    move || {
                        entered.send(()).unwrap();
                        blocked.recv().unwrap();
                    },
                    move |_, ()| {
                        effects.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    },
                );
                vlie_runtime::context::spawn(async move {
                    let _ = finished.send(ran.await);
                });
                ControlFlow::Continue(())
            })
            .request::<Invalidate, _>(|state, _| {
                state.workspace.watch.invalidate();
                std::future::ready(Ok(Value::Null))
            });
    });
    wire.initialize_full(json!({})).await;
    wire.notify("test/diskNotice", Value::Null).await;
    tokio::time::timeout(std::time::Duration::from_secs(10), wait)
        .await
        .unwrap()
        .unwrap();
    wire.send_request(1, "test/invalidate", Value::Null).await;
    assert_eq!(wire.response(1).await["result"], Value::Null);
    release.send(()).unwrap();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(10), result)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        outcome.unwrap_err().code,
        async_lsp::ErrorCode::CONTENT_MODIFIED
    );
    assert_eq!(delivered.load(Ordering::SeqCst), 0);
}

/// The request's effect must pass the origin's folder and trust
/// checks. Notification jobs additionally carry the watch generation.
#[test]
fn disk_delivery_rejects_an_obsolete_origin() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let root = std::path::PathBuf::from("/workspace");
    state.roots.push(root.clone());
    state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientTrusted;
    let request = DiskOrigin::new(&state, std::slice::from_ref(&root), DiskKind::Request);
    let notification =
        DiskOrigin::new(&state, std::slice::from_ref(&root), DiskKind::Notification);
    assert!(request.is_current(&state));
    assert!(notification.is_current(&state));
    state.connection_id += 1;
    assert!(!request.is_current(&state));
    state.connection_id -= 1;
    state.trust_config_dir = Some(root.join("config"));
    assert!(!request.is_current(&state));
    state.trust_config_dir = None;
    state.workspace.watch.invalidate();
    assert!(!notification.is_current(&state));
    assert!(request.is_current(&state));
    state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientUntrusted;
    assert!(!request.is_current(&state));
    state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientTrusted;
    state.roots.clear();
    assert!(!request.is_current(&state));
    state.roots.push(root);
    state.folder_generation += 1;
    assert!(!request.is_current(&state));
    let request = DiskOrigin::new(&state, &state.roots, DiskKind::Request);
    state.workspace.root_generation += 1;
    assert!(!request.is_current(&state));
    let request = DiskOrigin::new(&state, &state.roots, DiskKind::Request);
    let generation = state.workspace.root_generation;
    state.workspace = Default::default();
    state.workspace.root_generation = generation;
    assert!(!request.is_current(&state));
}

/// A delayed request's effect must be suppressed by client cancellation,
/// folder removal, or trust revocation on the writer before delivery.
#[tokio::test]
async fn disk_request_cancellation_suppresses_delivery() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    enum Disk {}
    impl Request for Disk {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/disk");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum Revoke {}
    impl Request for Revoke {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/revoke");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum Fence {}
    impl Request for Fence {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/fence");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    for invalidation in ["cancel", "remove", "untrust", "revoke-list"] {
        let folder = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        vlie_sync_dispatch::trust_workspace_in(folder.path(), Some(config.path())).unwrap();
        let config_path = config.path().to_path_buf();
        let root = vlie_lsp_session::uri::from_path(folder.path());
        let (entered, wait) = tokio::sync::oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let pending = parking_lot::Mutex::new(Some((entered, blocked)));
        let delivered = Arc::new(AtomicUsize::new(0));
        let effects = delivered.clone();
        let scheduler = vlie_runtime::scheduler::Scheduler::new(1, 1).unwrap();
        let mut wire =
            vlie_lsp_tests::wire::Wire::serve_with_scheduler(scheduler, move |router| {
                router.state_mut().set_trust_config_dir(Some(config_path));
                router
                    .request::<Disk, _>(move |state, _| {
                        let (entered, blocked) = pending.lock().take().unwrap();
                        let effects = effects.clone();
                        on_disk(
                            state,
                            &state.roots,
                            move || {
                                entered.send(()).unwrap();
                                blocked.recv().unwrap();
                            },
                            move |_, ()| {
                                effects.fetch_add(1, Ordering::SeqCst);
                                Ok(Value::Null)
                            },
                        )
                    })
                    .request::<Revoke, _>(|state, revoke| {
                        if revoke == Value::Bool(true) {
                            state.client_trust =
                                vlie_sync_dispatch::TrustPolicy::ClientUntrusted;
                        }
                        std::future::ready(Ok(Value::Null))
                    })
                    .request::<Fence, _>(|state, _| {
                        on_disk(state, &[], || (), |_, ()| Ok(Value::Null))
                    });
            });
        wire.initialize_ready(json!({
            "rootUri": root.0,
            "capabilities": {},
            "initializationOptions": if invalidation == "revoke-list" { json!({}) } else { json!({"trusted": true}) },
            "trace": "messages"
        })).await;
        wire.send_request(1, "test/disk", json!(null)).await;
        tokio::time::timeout(std::time::Duration::from_secs(10), wait)
            .await
            .unwrap()
            .unwrap();
        match invalidation {
            "cancel" => {
                wire.notify("$/cancelRequest", json!({"id": 1})).await;
                assert_eq!(wire.response(1).await["error"]["code"], -32800);
            }
            "remove" => {
                wire.notify(
                    "workspace/didChangeWorkspaceFolders",
                    json!({
                        "event": {"added": [], "removed": [{"uri": root.0, "name": "root"}]}
                    }),
                )
                .await;
                // Fence the notification without waiting for disk admission.
                wire.send_request(2, "test/revoke", json!(null)).await;
                assert_eq!(wire.response(2).await["result"], Value::Null);
            }
            "revoke-list" => {
                assert!(
                    vlie_sync_dispatch::revoke_workspace_in(folder.path(), Some(config.path()))
                        .unwrap()
                );
            }
            _ => {
                wire.send_request(2, "test/revoke", json!(true)).await;
                assert_eq!(wire.response(2).await["result"], Value::Null);
            }
        }
        release.send(()).unwrap();
        if invalidation != "cancel" {
            assert_eq!(
                wire.response(1).await["error"]["code"],
                -32801,
                "{invalidation}"
            );
        }
        // The one-permit scheduler cannot run this fence until the
        // delayed worker has exited.
        wire.send_request(3, "test/fence", json!(null)).await;
        assert_eq!(wire.response(3).await["result"], Value::Null);
        assert_eq!(delivered.load(Ordering::SeqCst), 0, "{invalidation}");
    }
}

/// REQ-9923: a job's panic is caught with its message, for the log, and
/// a cancellation is told apart from it.
#[test]
fn a_panicking_job_is_caught_with_its_message() {
    assert!(matches!(run_job(|| 7), Run::Done(7)));
    let panicked = run_job(|| -> u8 { panic!("a broken job") });
    assert!(matches!(panicked, Run::Panicked(ref m) if m.contains("a broken job")));
    let cancelled = run_job(|| -> u8 {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite))
    });
    assert!(matches!(cancelled, Run::Cancelled));
}

/// REQ-9923: a job's result counts only while no later job of its kind
/// started, and kinds don't supersede each other.
#[test]
fn a_later_job_supersedes_an_earlier_one_of_its_kind() {
    let mut jobs = vlie_lsp_scheduling::jobs::Jobs::default();
    let first = jobs.start("usage collection");
    let other = jobs.start("indexing");
    assert!(jobs.is_latest("usage collection", first));
    let second = jobs.start("usage collection");
    assert!(!jobs.is_latest("usage collection", first));
    assert!(jobs.is_latest("indexing", other));
    assert!(jobs.is_latest("usage collection", second));
}

/// REQ-9865, REQ-9923: a panicking disk job still delivers a terminal
/// failure outcome to its handler rather than leaving callers waiting.
#[tokio::test(flavor = "multi_thread")]
async fn a_panicking_disk_job_delivers_its_failure_outcome() {
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

    let (delivered, wait_delivered) = tokio::sync::oneshot::channel::<String>();
    let delivered = parking_lot::Mutex::new(Some(delivered));
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp_session::transport::Session::new(|client| {
        let filter = client.filter().clone();
        let mut router = Router::new(ServerState::new(client), filter);
        on_job::<Result<(), String>>(&mut router, move |_, outcome| {
            if let Err(message) = outcome
                && let Some(tx) = delivered.lock().take()
            {
                let _ = tx.send(message);
            }
        });
        router.event::<()>(|state, ()| {
            spawn_disk_job(
                state,
                "indexing",
                || -> Result<(), String> { panic!("scan exploded") },
                Err,
            );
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
    client.emit(()).unwrap();
    let message = tokio::time::timeout(std::time::Duration::from_secs(10), wait_delivered)
        .await
        .expect("the panicking disk job delivered no terminal outcome")
        .unwrap();
    assert!(message.contains("scan exploded"), "{message}");
    drop(client_io);
    let _ = loop_task.await;
}
