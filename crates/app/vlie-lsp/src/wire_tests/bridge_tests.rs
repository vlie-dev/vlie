// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{ProgressNotification, ProgressParams, WorkspaceFoldersRequest};
use serde_json::json;

use crate::wire_tests::Wire;

use crate::bridge::*;

/// Outgoing standard messages serialize the same JSON-RPC envelope as
/// incoming replies. The bridge preserves the typed response, the
/// peer's error, and both forms of progress token with an opaque value.
#[tokio::test]
async fn review_client_bridge_round_trips_responses_and_notifications() {
    let (client, mut wire) = Wire::capture();
    let caller = client.clone();
    let reply =
        tokio::spawn(async move { caller.request::<WorkspaceFoldersRequest>(()).await });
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
    let reply =
        tokio::spawn(async move { caller.request::<WorkspaceFoldersRequest>(()).await });
    let empty = wire
        .until(|message| message["method"] == "workspace/workspaceFolders")
        .await;
    assert_ne!(empty["id"], id);
    wire.send(json!({"jsonrpc": "2.0", "id": empty["id"], "result": null}))
        .await;
    assert_eq!(reply.await.unwrap().unwrap(), None);

    let caller = client.clone();
    let reply =
        tokio::spawn(async move { caller.request::<WorkspaceFoldersRequest>(()).await });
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
