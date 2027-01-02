// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_lsp::LspService as _;
use gen_lsp_types::{
    LspNotificationMethod, LspRequestMethod, MessageDirection, Notification, Request,
};
use serde_json::{Value, json};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use tower::Service as _;
use vlie_lsp_scheduling::priority::PriorityLayer;
use vlie_lsp_session::{router_with, serve_scheduled, serve_with_priority};
use vlie_runtime::scheduler::{Lane, Scheduler};

use crate::support::state::closed_client;
use crate::support::wire::{ServeWire as _, Wire};

#[tokio::test]
async fn review_shared_multi_root_progress_is_monotone() {
    let workspace = tempfile::tempdir().unwrap();
    let first = workspace.path().join("first");
    let second = workspace.path().join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    std::fs::write(first.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(second.join("B.kt"), "class B\n").unwrap();
    let mut wire = Wire::serve(|router| {
        router.state_mut().workspace.sharing =
            Some(vlie_lsp_workspace_indexing::WorkspaceSharing {
                interner: Arc::new(vlie_workspace::ContentInterner::new()),
                tenant: vlie_workspace::TenantId::LOCAL,
                find_sibling: Arc::new(|_, _| None),
                publish_sibling: Arc::new(|_, _| {}),
            });
    });
    wire.initialize_ready(
        json!({"processId": null, "rootUri": null, "trace": "messages",
            "workspaceFolders": [
                {"uri": vlie_lsp_session::uri::from_path(&first), "name": "first"},
                {"uri": vlie_lsp_session::uri::from_path(&second), "name": "second"}
            ], "capabilities": {"window": {"workDoneProgress": true}}
        }),
    )
    .await;
    let progress: Vec<_> = wire
        .seen()
        .iter()
        .filter(|message| message["method"] == "$/progress")
        .map(|message| &message["params"]["value"])
        .collect();
    assert_eq!(progress.first().unwrap()["kind"], "begin");
    assert_eq!(progress.last().unwrap()["kind"], "end");
    let percentages: Vec<_> = progress
        .iter()
        .filter_map(|value| value["percentage"].as_u64())
        .collect();
    assert_eq!(percentages.last(), Some(&100));
    assert!(
        percentages.windows(2).all(|pair| pair[0] <= pair[1]),
        "{percentages:?}"
    );
}

enum ExtraPing {}
impl Request for ExtraPing {
    type Params = String;
    type Result = Value;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/extraPing");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

enum ExtraNote {}
impl Notification for ExtraNote {
    type Params = Value;
    const METHOD: LspNotificationMethod<'static> = LspNotificationMethod::Custom("test/extraNote");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// `router_with` registers both core lifecycle handlers and caller-supplied
/// custom feature handlers on the returned `Router<ServerState>`.
#[tokio::test]
async fn router_with_combines_core_lifecycle_and_extra_handlers() {
    let noted = Arc::new(AtomicBool::new(false));
    let noted_cl = Arc::clone(&noted);
    let mut router = router_with(closed_client(), move |router| {
        router
            .request::<ExtraPing, _>(|state, label| {
                std::future::ready(Ok(json!({
                    "label": label,
                    "jobs": state.requested_jobs,
                })))
            })
            .notification::<ExtraNote>(move |_, _| {
                noted_cl.store(true, Ordering::Release);
                ControlFlow::Continue(())
            });
    });

    let init = serde_json::from_value(json!({
        "id": 1,
        "method": "initialize",
        "params": {
            "processId": null,
            "capabilities": {},
            "initializationOptions": {"jobs": 2}
        }
    }))
    .unwrap();
    let init_res = router.call(init).await.unwrap();
    assert_eq!(init_res["serverInfo"]["name"], "vlie");

    let note = serde_json::from_value(json!({"method": "test/extraNote", "params": null})).unwrap();
    assert!(matches!(router.notify(note), ControlFlow::Continue(())));
    assert!(noted.load(Ordering::Acquire));

    let ping = serde_json::from_value(json!({
        "id": 2,
        "method": "test/extraPing",
        "params": "hello"
    }))
    .unwrap();
    assert_eq!(
        router.call(ping).await.unwrap(),
        json!({"label": "hello", "jobs": 2})
    );
}

/// `serve_with_priority` attaches the `PriorityLayer` background budget and the
/// private `WorkspaceActor`, serves extra handlers, and returns exit code `0`
/// on a clean `initialize` -> `shutdown` -> `exit` sequence.
#[tokio::test]
async fn serve_with_priority_installs_budget_and_exits_zero_after_clean_shutdown() {
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let scheduler = Scheduler::new(2, 3).unwrap();
    let priority = PriorityLayer::shared(&scheduler);

    let served = tokio::spawn(async move {
        serve_with_priority(
            futures::io::BufReader::new(server_read.compat()),
            server_write.compat_write(),
            priority,
            |router, actor| {
                let actor = Arc::clone(actor);
                router.request::<ExtraPing, _>(move |state, label| {
                    let slots = state.background.as_ref().map(|b| b.slots());
                    let open_count = actor.open_buffers().len();
                    std::future::ready(Ok(json!({
                        "label": label,
                        "slots": slots,
                        "openBuffers": open_count,
                    })))
                });
            },
        )
        .await
    });

    let mut wire = Wire::over(client_io);
    wire.initialize_with(json!({"processId": null, "capabilities": {}}))
        .await;
    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": "file:///serve/A.java",
                "languageId": "java",
                "version": 1,
                "text": "class A {}"
            }
        }),
    )
    .await;
    // Query once to ensure `didOpen` turn published its buffer snapshot, then inspect.
    wire.send_request(1, "test/extraPing", json!("warmup"))
        .await;
    let _ = wire.response(1).await;
    wire.send_request(2, "test/extraPing", json!("probe")).await;
    assert_eq!(
        wire.response(2).await["result"],
        json!({"label": "probe", "slots": 2, "openBuffers": 1})
    );

    wire.send_request(3, "shutdown", Value::Null).await;
    assert_eq!(wire.response(3).await["result"], Value::Null);
    wire.notify("exit", Value::Null).await;

    let code = tokio::time::timeout(Duration::from_secs(10), served)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(code, 0);
}

/// `serve_with_priority` returns exit code `1` whenever `exit` arrives without
/// a preceding `shutdown` request (both before `initialize` and during active
/// running state).
#[tokio::test]
async fn serve_with_priority_returns_exit_code_one_without_shutdown() {
    for initialize_first in [false, true] {
        let (client_io, server_io) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_io);
        let scheduler = Scheduler::new(2, 1).unwrap();
        let priority = PriorityLayer::shared(&scheduler);

        let served = tokio::spawn(async move {
            serve_with_priority(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
                priority,
                |_, _| {},
            )
            .await
        });

        let mut wire = Wire::over(client_io);
        if initialize_first {
            wire.initialize_with(json!({"processId": null, "capabilities": {}}))
                .await;
        }
        wire.notify("exit", Value::Null).await;

        let code = tokio::time::timeout(Duration::from_secs(10), served)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(code, 1, "initialize_first={initialize_first}");
    }
}

/// `serve_scheduled` enters `scheduler` on the interactive lane, runs both
/// `register_extra` and `configure`, and returns `0` after `shutdown` -> `exit`
/// versus `1` on `exit` without `shutdown`.
#[tokio::test]
async fn serve_scheduled_runs_extra_and_configure_hooks_and_tracks_exit_codes() {
    for clean_shutdown in [true, false] {
        let (client_io, server_io) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_io);
        let scheduler = Arc::new(Scheduler::new(2, 2).unwrap());
        let sched_for_task = Arc::clone(&scheduler);
        let configured = Arc::new(AtomicBool::new(false));
        let configured_cl = Arc::clone(&configured);

        let served = tokio::spawn(async move {
            serve_scheduled(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
                &sched_for_task,
                |router| {
                    router.request::<ExtraPing, _>(|state, label| {
                        let interactive =
                            Scheduler::current().is_some_and(|(_, lane)| lane == Lane::Interactive);
                        std::future::ready(Ok(json!({
                            "label": label,
                            "interactive": interactive,
                            "jobs": state.requested_jobs,
                            "slots": state.background.as_ref().map(|b| b.slots()),
                        })))
                    });
                },
                move |state, actor| {
                    configured_cl.store(actor.open_buffers().is_empty(), Ordering::Release);
                    state.requested_jobs = Some(4);
                },
            )
            .await
        });

        let mut wire = Wire::over(client_io);
        wire.send_request(
            1,
            "initialize",
            json!({"processId": null, "capabilities": {}, "initializationOptions": {"jobs": 4}}),
        )
        .await;
        assert!(wire.response(1).await.get("result").is_some());
        wire.notify("initialized", json!({})).await;
        assert!(configured.load(Ordering::Acquire));

        wire.send_request(2, "test/extraPing", json!("scheduled"))
            .await;
        assert_eq!(
            wire.response(2).await["result"],
            json!({
                "label": "scheduled",
                "interactive": true,
                "jobs": 4,
                "slots": 2
            })
        );

        if clean_shutdown {
            wire.send_request(3, "shutdown", Value::Null).await;
            assert_eq!(wire.response(3).await["result"], Value::Null);
        }
        wire.notify("exit", Value::Null).await;

        let code = tokio::time::timeout(Duration::from_secs(10), served)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(code, if clean_shutdown { 0 } else { 1 });
    }
}
