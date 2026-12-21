// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Middleware policy integration tests over a real session (`REQ-1300`,
//! `REQ-1355`, `REQ-9930`).

use serde_json::{Value, json};

use super::{TestClient, position, session_on};

/// Wait for the post-indexing background usage collection job to finish so it
/// does not emit an unrelated `ContentModified` during the test burst.
async fn wait_for_usage_collection(client: &mut TestClient) {
    loop {
        let trace = client.notification("$/logTrace").await;
        if trace["params"]["message"] == "usage collection finished" {
            return;
        }
    }
}

fn after(text: &str, needle: &str) -> Value {
    let offset = text
        .find(needle)
        .unwrap_or_else(|| panic!("no {needle:?} in {text:?}"))
        + needle.len();
    let line = text[..offset].matches('\n').count();
    let character = offset - text[..offset].rfind('\n').map_or(0, |n| n + 1);
    json!({"line": line, "character": character})
}

/// REQ-1300, REQ-9930: in both Java and Kotlin workspaces, firing a burst of
/// background requests (exceeding CPU count) alongside interactive
/// `completion`, `hover`, and `definition` requests never deadlocks or stalls
/// interactive responses.
#[tokio::test]
async fn interactive_requests_succeed_alongside_concurrent_background_work() {
    let cases = [
        (
            "java",
            "A.java",
            "class A { int alpha; void f() { int x = alpha; int y = al; } }\n",
            "B.java",
            "class B { A a; }\n",
            "= al",
            "alpha;",
            "alpha",
        ),
        (
            "kotlin",
            "A.kt",
            "class A { val alpha = 1; fun f() { val x = alpha; val y = al } }\n",
            "B.kt",
            "class B { val a: A? = null }\n",
            "= al",
            "alpha;",
            "alpha",
        ),
    ];

    for (language, file_a, text_a, file_b, text_b, comp_needle, ref_needle, expected) in cases {
        let capabilities = json!({"textDocument": {"diagnostic": {}}});
        let (mut client, _workspace, uris) =
            session_on(&[(file_a, text_a), (file_b, text_b)], capabilities).await;
        wait_for_usage_collection(&mut client).await;
        let uri_a = &uris[0];

        // Fire a burst of background requests (more than `available_parallelism`
        // to exercise both `ConcurrencyLayer` and `PriorityLayer`).
        let background_count = std::thread::available_parallelism()
            .map_or(4, usize::from)
            .saturating_add(4);
        let mut bg_ids = Vec::with_capacity(background_count * 2);
        let mut next_id = 10_i64;
        for _ in 0..background_count {
            let sym_id = next_id;
            next_id += 1;
            client.send(&json!({
                "jsonrpc": "2.0",
                "id": sym_id,
                "method": "workspace/symbol",
                "params": {"query": "A"}
            }));
            bg_ids.push(sym_id);

            let diag_id = next_id;
            next_id += 1;
            client.send(&json!({
                "jsonrpc": "2.0",
                "id": diag_id,
                "method": "workspace/diagnostic",
                "params": {"previousResultIds": []}
            }));
            bg_ids.push(diag_id);
        }

        // Send interactive completion, hover, and definition right behind the burst.
        let comp_id = next_id;
        let hover_id = next_id + 1;
        let def_id = next_id + 2;
        client.send(&json!({
            "jsonrpc": "2.0",
            "id": comp_id,
            "method": "textDocument/completion",
            "params": {"textDocument": {"uri": uri_a}, "position": after(text_a, comp_needle)}
        }));
        client.send(&json!({
            "jsonrpc": "2.0",
            "id": hover_id,
            "method": "textDocument/hover",
            "params": {"textDocument": {"uri": uri_a}, "position": position(text_a, ref_needle)}
        }));
        client.send(&json!({
            "jsonrpc": "2.0",
            "id": def_id,
            "method": "textDocument/definition",
            "params": {"textDocument": {"uri": uri_a}, "position": position(text_a, ref_needle)}
        }));

        let comp = client.response(comp_id).await;
        assert!(
            comp["result"]["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i["label"] == expected)),
            "{language}: completion answered cleanly alongside background burst: {comp}"
        );
        let hover = client.response(hover_id).await;
        assert!(
            hover.get("error").is_none() && !hover["result"].is_null(),
            "{language}: hover answered cleanly alongside background burst: {hover}"
        );
        let def = client.response(def_id).await;
        assert!(
            def.get("error").is_none() && !def["result"].is_null(),
            "{language}: definition answered cleanly alongside background burst: {def}"
        );

        // Drain all background requests cleanly.
        for id in bg_ids {
            let resp = client.response(id).await;
            assert!(
                resp.get("error").is_none(),
                "{language}: unexpected background error: {resp}"
            );
        }
    }
}

/// REQ-1355, REQ-9816, REQ-9930: sending rapid `textDocument/completion`
/// requests for the same document alongside requests for a second document
/// never yields `-32802 ServerCancelled` or `-32603 InternalError`; earlier
/// requests either complete cleanly or answer `-32800 RequestCancelled`, and
/// the newest request returns valid completions in both Java and Kotlin.
#[tokio::test]
async fn rapid_same_document_completions_answer_or_cancel_cleanly() {
    let cases = [
        (
            "java",
            "A.java",
            "class A { int alpha; void f() { int x = alpha; int y = al; } }\n",
            "B.java",
            "class B { int beta; void g() { int z = be; } }\n",
            "= al",
            "alpha",
            "= be",
            "beta",
            "alpha;",
        ),
        (
            "kotlin",
            "A.kt",
            "class A { val alpha = 1; fun f() { val x = alpha; val y = al } }\n",
            "B.kt",
            "class B { val beta = 1; fun g() { val z = be } }\n",
            "= al",
            "alpha",
            "= be",
            "beta",
            "alpha;",
        ),
    ];

    for (
        language,
        file_a,
        text_a,
        file_b,
        text_b,
        needle_a,
        expected_a,
        needle_b,
        expected_b,
        hover_needle,
    ) in cases
    {
        let (mut client, _workspace, uris) =
            session_on(&[(file_a, text_a), (file_b, text_b)], json!({})).await;
        let uri_a = &uris[0];
        let uri_b = &uris[1];
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri_b,
                    "languageId": language,
                    "version": 1,
                    "text": text_b,
                }}),
            )
            .await;
        wait_for_usage_collection(&mut client).await;

        let pos_a = after(text_a, needle_a);
        let pos_b = after(text_b, needle_b);
        let hover_pos = position(text_a, hover_needle);

        // Fire 8 rapid completions for document A, interleaved with document B
        // completion and document A hover.
        for id in 10..18_i64 {
            client.send(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "textDocument/completion",
                "params": {"textDocument": {"uri": uri_a}, "position": pos_a}
            }));
        }
        client.send(&json!({
            "jsonrpc": "2.0",
            "id": 100,
            "method": "textDocument/completion",
            "params": {"textDocument": {"uri": uri_b}, "position": pos_b}
        }));
        client.send(&json!({
            "jsonrpc": "2.0",
            "id": 101,
            "method": "textDocument/hover",
            "params": {"textDocument": {"uri": uri_a}, "position": hover_pos}
        }));

        for id in 10..17_i64 {
            let resp = client.response(id).await;
            if let Some(code) = resp["error"]["code"].as_i64() {
                assert_eq!(
                    code, -32800,
                    "{language}: superseded #{id} answers -32800: {resp}"
                );
            }
        }

        let latest = client.response(17).await;
        assert!(
            latest["result"]["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i["label"] == expected_a)),
            "{language}: latest completion answered cleanly: {latest}"
        );

        let comp_b = client.response(100).await;
        assert!(
            comp_b["result"]["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i["label"] == expected_b)),
            "{language}: document B completion answered cleanly: {comp_b}"
        );

        let hover = client.response(101).await;
        assert!(
            hover.get("error").is_none() && !hover["result"].is_null(),
            "{language}: document A hover answered cleanly: {hover}"
        );
    }
}
