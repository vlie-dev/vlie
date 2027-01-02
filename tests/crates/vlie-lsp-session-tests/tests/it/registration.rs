// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::ServerCapabilities;
use rustc_hash::FxHashSet;
use serde_json::{Value, json};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_lsp_protocol::registration::EXPLAIN_KIND;
use vlie_lsp_session::registration::level_reached;
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::ServerState;
use vlie_salsa::AvailabilityLevel;

#[tokio::test]
async fn static_only_client_advertises_at_initialize_and_sends_zero_dynamic_registrations() {
    let (client, mut wire) = crate::support::wire::Wire::capture();
    client.filter().set_client(json!({
        "textDocument": {
            "codeAction": {
                "codeActionLiteralSupport": {
                    "codeActionKind": {"valueSet": ["quickfix", "source.organizeImports"]}
                }
            }
        }
    }));
    let mut state = ServerState::new(client);
    let mut capabilities = ServerCapabilities::default();
    let kinds = ["quickfix", "source.organizeImports"];
    state
        .registrations
        .initialize(&kinds, state.client.filter(), &mut capabilities);

    let advertised = serde_json::to_value(&capabilities).unwrap();
    assert_eq!(advertised["hoverProvider"], json!(true));
    assert_eq!(advertised["definitionProvider"], json!(true));
    assert!(advertised["completionProvider"].is_object());
    assert_eq!(
        advertised["codeActionProvider"]["codeActionKinds"],
        json!(["quickfix", "source.organizeImports"])
    );

    for level in [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
        AvailabilityLevel::FullSemantic,
    ] {
        state.workspace.db.set_availability(level);
        level_reached(&mut state);
    }
    vlie_lsp_session::window::log_info(&state.client, "static-done");
    wire.until(|m| m["params"]["message"] == "static-done")
        .await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "client/registerCapability")
    );
}

#[tokio::test]
async fn dynamic_client_registers_each_availability_level_once_with_code_action_kinds() {
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (init_tx, init_rx) = tokio::sync::oneshot::channel::<Value>();
    let init_tx = parking_lot::Mutex::new(Some(init_tx));

    let (session, client) = vlie_lsp_session::transport::Session::new(move |client| {
        client.filter().set_client(json!({
            "textDocument": {
                "foldingRange": {"dynamicRegistration": true},
                "hover": {"dynamicRegistration": true},
                "signatureHelp": {"dynamicRegistration": true},
                "semanticTokens": {"dynamicRegistration": true},
                "definition": {"dynamicRegistration": true},
                "documentSymbol": {"dynamicRegistration": true},
                "implementation": {"dynamicRegistration": true},
                "completion": {"dynamicRegistration": true},
                "references": {"dynamicRegistration": true},
                "rename": {"dynamicRegistration": true, "prepareSupport": true},
                "diagnostic": {"dynamicRegistration": true},
                "codeAction": {
                    "dynamicRegistration": true,
                    "documentationSupport": true,
                    "codeActionLiteralSupport": {
                        "codeActionKind": {"valueSet": ["quickfix", "refactor.extract"]}
                    }
                }
            },
            "workspace": {"symbol": {"dynamicRegistration": true}}
        }));
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        let mut capabilities = ServerCapabilities::default();
        let kinds = ["quickfix", "refactor.extract"];
        state
            .registrations
            .initialize(&kinds, state.client.filter(), &mut capabilities);
        if let Some(tx) = init_tx.lock().take() {
            let _ = tx.send(serde_json::to_value(&capabilities).unwrap());
        }
        let mut router = Router::new(state, filter);
        router.event::<AvailabilityLevel>(|state, level| {
            state.workspace.db.set_availability(level);
            level_reached(state);
            vlie_lsp_session::window::log_info(&state.client, format!("reached-{level:?}"));
            std::ops::ControlFlow::Continue(())
        });
        router
    });
    let server_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    let mut wire = crate::support::wire::Wire::over(client_io);

    let advertised = init_rx.await.unwrap();
    assert_eq!(advertised["foldingRangeProvider"], json!(true));
    assert!(advertised.get("hoverProvider").is_none());
    assert!(advertised.get("definitionProvider").is_none());
    assert!(advertised.get("codeActionProvider").is_none());

    client.emit(AvailabilityLevel::Lexical).unwrap();
    wire.until(|m| m["params"]["message"] == "reached-Lexical")
        .await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "client/registerCapability")
    );

    let take_registered = |req: &Value| -> FxHashSet<String> {
        req["params"]["registrations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["method"].as_str().unwrap().to_owned())
            .collect()
    };
    client.emit(AvailabilityLevel::OpenFilesParsed).unwrap();
    let open_req = wire
        .until(|m| m["method"] == "client/registerCapability")
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": open_req["id"], "result": null}))
        .await;
    wire.until(|m| m["params"]["message"] == "reached-OpenFilesParsed")
        .await;
    assert_eq!(
        take_registered(&open_req),
        FxHashSet::from_iter([
            "textDocument/hover".to_owned(),
            "textDocument/signatureHelp".to_owned(),
            "textDocument/semanticTokens".to_owned(),
        ])
    );

    wire.forget_seen();
    client.emit(AvailabilityLevel::OpenFilesParsed).unwrap();
    wire.until(|m| m["params"]["message"] == "reached-OpenFilesParsed")
        .await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "client/registerCapability")
    );

    client.emit(AvailabilityLevel::FullyParsed).unwrap();
    let parsed_req = wire
        .until(|m| m["method"] == "client/registerCapability")
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": parsed_req["id"], "result": null}))
        .await;
    wire.until(|m| m["params"]["message"] == "reached-FullyParsed")
        .await;
    let parsed_methods = take_registered(&parsed_req);
    assert!(parsed_methods.contains("textDocument/definition"));
    assert!(parsed_methods.contains("workspace/symbol"));
    assert!(!parsed_methods.contains("textDocument/hover"));
    assert!(!parsed_methods.contains("textDocument/completion"));

    client.emit(AvailabilityLevel::FullSemantic).unwrap();
    let full_req = wire
        .until(|m| m["method"] == "client/registerCapability")
        .await;
    wire.send(json!({
        "jsonrpc": "2.0",
        "id": full_req["id"],
        "error": {"code": -32603, "message": "simulated refusal"}
    }))
    .await;
    wire.until(|m| m["params"]["message"] == "reached-FullSemantic")
        .await;
    let regs = full_req["params"]["registrations"].as_array().unwrap();
    let code_action = regs
        .iter()
        .find(|r| r["method"] == "textDocument/codeAction")
        .unwrap();
    let opts = &code_action["registerOptions"];
    assert_eq!(
        opts["codeActionKinds"],
        json!(["quickfix", "refactor.extract"])
    );
    assert_eq!(opts["documentation"][0]["command"]["command"], EXPLAIN_KIND);
    assert!(opts["documentSelector"].is_array());

    wire.forget_seen();
    client.emit(AvailabilityLevel::FullSemantic).unwrap();
    wire.until(|m| m["params"]["message"] == "reached-FullSemantic")
        .await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "client/registerCapability")
    );
    drop(wire);
    let _ = server_task.await;
}
