// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

use async_lsp::AnyRequest;
use serde_json::json;
use tokio::sync::oneshot;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use tower::Service as _;
use vlie_lsp::logging::Scope;
use vlie_lsp::router::Router;
use vlie_lsp_tests::state::{closed_client, closed_state};
use vlie_lsp_tests::wire::Wire;
use vlie_runtime::scheduler::Scheduler;

const FEATURE_REQUESTS: &[&str] = &[
    "callHierarchy/incomingCalls",
    "callHierarchy/outgoingCalls",
    "codeAction/resolve",
    "codeLens/resolve",
    "completionItem/resolve",
    "documentLink/resolve",
    "inlayHint/resolve",
    "textDocument/codeAction",
    "textDocument/codeLens",
    "textDocument/colorPresentation",
    "textDocument/completion",
    "textDocument/declaration",
    "textDocument/definition",
    "textDocument/diagnostic",
    "textDocument/documentColor",
    "textDocument/documentHighlight",
    "textDocument/documentLink",
    "textDocument/documentSymbol",
    "textDocument/foldingRange",
    "textDocument/formatting",
    "textDocument/hover",
    "textDocument/implementation",
    "textDocument/inlayHint",
    "textDocument/inlineCompletion",
    "textDocument/inlineValue",
    "textDocument/linkedEditingRange",
    "textDocument/moniker",
    "textDocument/onTypeFormatting",
    "textDocument/prepareCallHierarchy",
    "textDocument/prepareRename",
    "textDocument/prepareTypeHierarchy",
    "textDocument/rangeFormatting",
    "textDocument/rangesFormatting",
    "textDocument/references",
    "textDocument/rename",
    "textDocument/selectionRange",
    "textDocument/semanticTokens/full",
    "textDocument/semanticTokens/full/delta",
    "textDocument/semanticTokens/range",
    "textDocument/signatureHelp",
    "textDocument/typeDefinition",
    "textDocument/willSaveWaitUntil",
    "typeHierarchy/subtypes",
    "typeHierarchy/supertypes",
    "vlie/itemTree",
    "vlie/metrics",
    "vlie/syntaxTree",
    "vlie/textSearch",
    "workspace/diagnostic",
    "workspace/executeCommand",
    "workspace/symbol",
    "workspace/textDocumentContent",
    "workspace/willCreateFiles",
    "workspace/willDeleteFiles",
    "workspace/willRenameFiles",
    "workspaceSymbol/resolve",
];

const FEATURE_NOTIFICATIONS: &[&str] = &[
    "notebookDocument/didChange",
    "notebookDocument/didClose",
    "notebookDocument/didOpen",
    "notebookDocument/didSave",
    "workspace/didCreateFiles",
    "workspace/didDeleteFiles",
    "workspace/didRenameFiles",
];

const CORE_NOTIFICATIONS: &[&str] = &[
    "$/cancelRequest",
    "$/progress",
    "$/setTrace",
    "exit",
    "initialized",
    "textDocument/didChange",
    "textDocument/didClose",
    "textDocument/didOpen",
    "textDocument/didSave",
    "textDocument/willSave",
    "window/workDoneProgress/cancel",
    "workspace/didChangeConfiguration",
    "workspace/didChangeWatchedFiles",
    "workspace/didChangeWorkspaceFolders",
];

#[tokio::test]
async fn register_handlers_and_router_wire_expected_methods() {
    let state = closed_state();
    let filter = state.client.filter().clone();
    let mut bare = Router::new(state, filter);
    vlie_lsp::register_handlers(&mut bare);

    let bare_requests: BTreeSet<&str> = bare.handled_requests().collect();
    let expected_requests: BTreeSet<&str> = FEATURE_REQUESTS.iter().copied().collect();
    assert_eq!(bare_requests, expected_requests);

    let bare_notifications: BTreeSet<&str> = bare.handled_notifications().collect();
    let expected_notifications: BTreeSet<&str> = FEATURE_NOTIFICATIONS.iter().copied().collect();
    assert_eq!(bare_notifications, expected_notifications);

    let mut full = vlie_lsp::router(closed_client());
    let mut expected_full_requests = expected_requests;
    expected_full_requests.extend(["initialize", "shutdown"]);
    assert_eq!(
        full.handled_requests().collect::<BTreeSet<&str>>(),
        expected_full_requests
    );

    let mut expected_full_notifications = expected_notifications;
    expected_full_notifications.extend(CORE_NOTIFICATIONS.iter().copied());
    assert_eq!(
        full.handled_notifications().collect::<BTreeSet<&str>>(),
        expected_full_notifications
    );

    let metrics_req: AnyRequest = serde_json::from_value(json!({
        "id": 1,
        "method": "vlie/metrics",
        "params": null,
    }))
    .unwrap();
    std::future::poll_fn(|cx| match full.poll_ready(cx) {
        Poll::Ready(ready) => Poll::Ready(ready),
        Poll::Pending => Poll::Pending,
    })
    .await
    .unwrap();
    let metrics = full.call(metrics_req).await.unwrap();
    assert_eq!(metrics["availability"], "Lexical");
}

#[tokio::test(flavor = "multi_thread")]
async fn serve_with_returns_zero_after_shutdown_and_one_without_shutdown() {
    let run_case = |clean_shutdown: bool| async move {
        let cache = crate::workspace_cache_dir();
        let configured = Arc::new(AtomicBool::new(false));
        let configured_flag = configured.clone();
        let (client_io, server_io) = tokio::io::duplex(1 << 18);
        let (server_read, server_write) = tokio::io::split(server_io);
        let handle = std::thread::Builder::new()
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                runtime.block_on(async move {
                    vlie_lsp::serve_with(
                        futures::io::BufReader::new(server_read.compat()),
                        server_write.compat_write(),
                        move |state| {
                            state.set_workspace_cache_dir(cache);
                            configured_flag.store(true, Ordering::SeqCst);
                        },
                    )
                    .await
                })
            })
            .unwrap();

        let mut wire = Wire::over(client_io);
        if clean_shutdown {
            wire.initialize_full(json!({})).await;
            wire.send(json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}))
                .await;
            let shutdown = wire.response(2).await;
            assert!(shutdown.get("error").is_none(), "{shutdown}");
        } else {
            wire.send_request(
                1,
                "initialize",
                json!({"processId": null, "capabilities": {}}),
            )
            .await;
            let init = wire.response(1).await;
            assert!(init.get("result").is_some(), "{init}");
        }
        wire.send(json!({"jsonrpc": "2.0", "method": "exit"})).await;

        let code = tokio::task::spawn_blocking(move || handle.join().unwrap())
            .await
            .unwrap()
            .unwrap();
        assert!(configured.load(Ordering::SeqCst));
        code
    };

    assert_eq!(run_case(true).await, 0);
    assert_eq!(run_case(false).await, 1);
}

#[test]
fn serve_scoped_returns_exit_code_or_none_when_stopped_early() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let scheduler = Scheduler::new(2, 1).unwrap();
    let scope = Scope::new(std::io::sink());

    // 1. Normal completion: initialize -> initialized -> shutdown -> exit => Ok(Some(0)).
    {
        let cache = crate::workspace_cache_dir();
        let (client_io, server_io) = tokio::io::duplex(1 << 18);
        let (server_read, server_write) = tokio::io::split(server_io);
        let client_task = runtime.spawn(async move {
            let mut wire = Wire::over(client_io);
            wire.initialize_full(json!({})).await;
            wire.send(json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}))
                .await;
            let shutdown = wire.response(2).await;
            assert!(shutdown.get("error").is_none(), "{shutdown}");
            wire.send(json!({"jsonrpc": "2.0", "method": "exit"})).await;
        });
        let outcome = vlie_lsp::serve_scoped(
            server_read,
            server_write,
            &scope,
            &scheduler,
            runtime.handle(),
            std::future::pending(),
            move |state| state.set_workspace_cache_dir(cache),
        )
        .unwrap();
        runtime.block_on(client_task).unwrap();
        assert_eq!(outcome, Some(0));
    }

    // 2. Exit without shutdown => Ok(Some(1)).
    {
        let (client_io, server_io) = tokio::io::duplex(1 << 18);
        let (server_read, server_write) = tokio::io::split(server_io);
        let client_task = runtime.spawn(async move {
            let mut wire = Wire::over(client_io);
            wire.send_request(
                1,
                "initialize",
                json!({"processId": null, "capabilities": {}}),
            )
            .await;
            let init = wire.response(1).await;
            assert!(init.get("result").is_some(), "{init}");
            wire.send(json!({"jsonrpc": "2.0", "method": "exit"})).await;
        });
        let outcome = vlie_lsp::serve_scoped(
            server_read,
            server_write,
            &scope,
            &scheduler,
            runtime.handle(),
            std::future::pending(),
            |_| {},
        )
        .unwrap();
        runtime.block_on(client_task).unwrap();
        assert_eq!(outcome, Some(1));
    }

    // 3. `stopped` future firing early => Ok(None).
    {
        let (stop_tx, stop_rx) = oneshot::channel::<()>();
        let (client_io, server_io) = tokio::io::duplex(1 << 18);
        let (server_read, server_write) = tokio::io::split(server_io);
        let client_task = runtime.spawn(async move {
            let mut wire = Wire::over(client_io);
            wire.send_request(
                1,
                "initialize",
                json!({"processId": null, "capabilities": {}}),
            )
            .await;
            let init = wire.response(1).await;
            assert!(init.get("result").is_some(), "{init}");
            let _ = stop_tx.send(());
            // Keep `wire` open until `serve_scoped` drops the server half.
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), wire.next()).await;
        });
        let outcome = vlie_lsp::serve_scoped(
            server_read,
            server_write,
            &scope,
            &scheduler,
            runtime.handle(),
            async move {
                let _ = stop_rx.await;
            },
            |_| {},
        )
        .unwrap();
        assert_eq!(outcome, None);
        client_task.abort();
    }
}
