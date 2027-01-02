// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use futures::FutureExt as _;
use gen_lsp_types::{
    ApplyWorkspaceEditParams, ApplyWorkspaceEditRequest, ProgressNotification, ProgressParams,
    ProgressToken, PublishDiagnosticsNotification, PublishDiagnosticsParams, Uri, WorkspaceEdit,
    WorkspaceFoldersRequest,
};
use serde_json::{Value, json};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_test_mocks::lsp::Wire;

use crate::peer::Peer;

/// Outgoing standard messages serialize the same JSON-RPC envelope as
/// incoming replies. The bridge preserves the typed response, the
/// peer's error, and both forms of progress token with an opaque value.
#[tokio::test]
async fn review_client_bridge_round_trips_responses_and_notifications() {
    let (client, mut wire) = Wire::capture();
    let caller = client.clone();
    let reply = tokio::spawn(async move { caller.request::<WorkspaceFoldersRequest>(()).await });
    let request = wire
        .until(|message| message["method"] == "workspace/workspaceFolders")
        .await;
    let id = request["id"].clone();
    assert!(id.is_i64());
    assert_eq!(
        request,
        json!({
            "jsonrpc": "2.0", "id": id, "method": "workspace/workspaceFolders"
        })
    );
    let folders = json!([{"uri": "file:///É", "name": "漢字"}]);
    wire.send(json!({"jsonrpc": "2.0", "id": id, "result": folders}))
        .await;
    let result = reply.await.unwrap().unwrap();
    assert_eq!(serde_json::to_value(result).unwrap(), folders);

    let caller = client.clone();
    let reply = tokio::spawn(async move { caller.request::<WorkspaceFoldersRequest>(()).await });
    let empty = wire
        .until(|message| message["method"] == "workspace/workspaceFolders")
        .await;
    assert_ne!(empty["id"], id);
    wire.send(json!({"jsonrpc": "2.0", "id": empty["id"], "result": null}))
        .await;
    assert_eq!(reply.await.unwrap().unwrap(), None);

    let caller = client.clone();
    let reply = tokio::spawn(async move { caller.request::<WorkspaceFoldersRequest>(()).await });
    let second = wire
        .until(|message| message["method"] == "workspace/workspaceFolders")
        .await;
    assert_ne!(second["id"], id);
    assert_ne!(second["id"], empty["id"]);
    let data = json!({"detail": [1, null, "É"]});
    wire.send(json!({"jsonrpc": "2.0", "id": second["id"], "error": {
        "code": -32803, "message": "client unable to list folders", "data": data
    }}))
    .await;
    let error = reply.await.unwrap().unwrap_err();
    match error {
        async_lsp::Error::Response(error) => {
            assert_eq!(error.code.0, -32803);
            assert_eq!(error.message, "client unable to list folders");
            assert_eq!(error.data, Some(data));
        }
        other => panic!("expected peer error: {other}"),
    }

    let value = json!([true, null, 0.125, "é😀"]);
    for token in [
        ProgressToken::Int(i32::MIN),
        ProgressToken::String("漢字".to_owned()),
    ] {
        client
            .notify::<ProgressNotification>(ProgressParams {
                token: token.clone(),
                value: value.clone(),
            })
            .unwrap();
        let progress = wire
            .until(|message| message["method"] == "$/progress")
            .await;
        assert_eq!(
            progress,
            json!({"jsonrpc": "2.0", "method": "$/progress", "params": {
                "token": token, "value": value
            }})
        );
    }
}

/// What a request for the folders ends with, when the client gives `answer`.
fn folders_after(answer: &Value) -> async_lsp::Result<Option<Vec<gen_lsp_types::WorkspaceFolder>>> {
    let mut peer = Peer::start();
    let client = peer.client.clone();
    let mut asked = Box::pin(client.request::<WorkspaceFoldersRequest>(()));
    assert!((&mut asked).now_or_never().is_none());
    let id = peer.one()["id"].clone();
    let mut message = json!({"jsonrpc": "2.0", "id": id});
    message
        .as_object_mut()
        .unwrap()
        .extend(answer.as_object().unwrap().clone());
    peer.send(&message);
    peer.settle();
    asked.now_or_never().expect("the client has answered")
}

/// An answer of another type than the request names is an error of its call, and so is an error the
/// client sends. Neither ends the session.
#[test]
fn an_answer_is_the_result_of_its_type_or_an_error() {
    let folder = json!({"uri": "file:///a", "name": "a"});
    assert_eq!(folders_after(&json!({"result": null})).unwrap(), None);
    let one = folders_after(&json!({"result": [folder]})).unwrap();
    assert_eq!(serde_json::to_value(one).unwrap(), json!([folder]));
    for malformed in [json!(1), json!([{"uri": "file:///a"}]), json!({})] {
        let error = folders_after(&json!({"result": malformed})).unwrap_err();
        assert!(
            matches!(error, async_lsp::Error::Deserialize(_)),
            "{malformed}: {error}"
        );
    }
    let refused = folders_after(&json!({"error": {"code": -32601, "message": "no"}}));
    match refused.unwrap_err() {
        async_lsp::Error::Response(error) => assert_eq!(error.code.0, -32601),
        other => panic!("expected the client's error: {other}"),
    }
}

/// REQ-9819, REQ-9820: the parameters of a request and of a notification lose what the client can't
/// take, and keep it for a client that can.
#[test]
fn every_message_passes_the_capability_filter() {
    for declared in [false, true] {
        let mut peer = Peer::start();
        let client = peer.client.clone();
        client.filter().set_client(json!({
            "textDocument": {"publishDiagnostics": {"versionSupport": declared}},
            "workspace": {"workspaceEdit": {"documentChanges": declared}}
        }));
        client
            .notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
                uri: Uri("file:///A.java".to_owned()),
                version: Some(3),
                diagnostics: Vec::new(),
            })
            .unwrap();
        let version = peer.one()["params"].get("version").cloned();
        assert_eq!(version, declared.then(|| json!(3)));

        let changes = json!({"documentChanges": [{
            "textDocument": {"uri": "file:///A.java", "version": 3}, "edits": []
        }]});
        let edit: WorkspaceEdit = serde_json::from_value(changes.clone()).unwrap();
        let params: ApplyWorkspaceEditParams =
            serde_json::from_value(json!({"edit": edit})).unwrap();
        let mut asked = Box::pin(client.request::<ApplyWorkspaceEditRequest>(params));
        assert!((&mut asked).now_or_never().is_none());
        let sent = &peer.one()["params"]["edit"];
        let expected = if declared {
            changes
        } else {
            json!({"changes": {"file:///A.java": []}})
        };
        assert_eq!(*sent, expected, "declared: {declared}");
    }
}

/// SPC-0260: a call that waits when the session ends is told so, and every later send fails.
#[test]
fn a_call_ends_with_its_session() {
    let mut peer = Peer::start();
    let client = peer.client.clone();
    let mut asked = Box::pin(client.request::<WorkspaceFoldersRequest>(()));
    assert!((&mut asked).now_or_never().is_none());
    peer.settle();
    peer.abandon();
    assert!(matches!(
        asked.now_or_never(),
        Some(Err(async_lsp::Error::ServiceStopped))
    ));
    refuses_everything(&client);
}

/// A handle on no client fails as one does whose session has ended.
#[test]
fn a_closed_client_refuses_everything() {
    let filter = Arc::new(CapabilityFilter::new());
    let client = Client::closed(filter.clone());
    assert!(Arc::ptr_eq(client.filter(), &filter));
    refuses_everything(&client);
}

fn refuses_everything(client: &Client) {
    let stopped = async_lsp::Error::ServiceStopped.to_string();
    let progress = ProgressParams {
        token: ProgressToken::Int(1),
        value: Value::Null,
    };
    let sent = client.notify::<ProgressNotification>(progress);
    assert_eq!(sent.unwrap_err().to_string(), stopped);
    let asked = client.request::<WorkspaceFoldersRequest>(()).now_or_never();
    assert_eq!(asked.unwrap().unwrap_err().to_string(), stopped);
    assert!(client.emit(()).is_err());
    assert!(client.socket().emit(()).is_err());
}

/// The handles on one client are one client: what one of them declares or reserves, the others see.
#[test]
fn every_handle_shares_one_client() {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let other = client.clone();
    assert!(Arc::ptr_eq(client.filter(), other.filter()));
    let token = || ProgressToken::Int(1);
    let held = client
        .partials()
        .register(token(), "workspace/symbol")
        .unwrap();
    assert!(other.partial_sender(token()).is_some());
    drop(held);
    assert!(other.partial_sender(token()).is_none());
    let stranger = Client::closed(Arc::new(CapabilityFilter::new()));
    let _held = client.partials().register(token(), "workspace/symbol");
    assert!(stranger.partial_sender(token()).is_none());
}
