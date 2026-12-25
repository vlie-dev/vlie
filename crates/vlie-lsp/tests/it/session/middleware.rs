// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Middleware policy integration tests over a real session (`REQ-1300`,
//! `REQ-1355`, `REQ-9930`).

use serde_json::{Value, json};

use super::{RETRIES, TestClient, interrupted, position, session_on};

/// Send `requests` at once and answer with their responses in order. A server
/// change, such as usage counts landing, can interrupt any of them, so the
/// client sends the whole burst again, as [`TestClient::request`] does for
/// one request (SPC-0260).
async fn burst(client: &mut TestClient, requests: &[(&str, Value)]) -> Vec<Value> {
    let mut next_id = 10_i64;
    for attempt in 1.. {
        let first = next_id;
        for (method, params) in requests {
            client.send(&json!({
                "jsonrpc": "2.0",
                "id": next_id,
                "method": method,
                "params": params,
            }));
            next_id += 1;
        }
        let mut responses = Vec::with_capacity(requests.len());
        for id in first..next_id {
            responses.push(client.response(id).await);
        }
        if attempt == RETRIES || !responses.iter().any(interrupted) {
            return responses;
        }
    }
    unreachable!("the attempts end at the last")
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
        let uri_a = &uris[0];

        // Fire a burst of background requests (more than `available_parallelism`
        // to exercise both `ConcurrencyLayer` and `PriorityLayer`).
        let background_count = std::thread::available_parallelism()
            .map_or(4, usize::from)
            .saturating_add(4);
        let mut requests = Vec::with_capacity(background_count * 2 + 3);
        for _ in 0..background_count {
            requests.push(("workspace/symbol", json!({"query": "A"})));
            requests.push(("workspace/diagnostic", json!({"previousResultIds": []})));
        }

        // Send interactive completion, hover, and definition right behind the burst.
        let at = |position: Value| json!({"textDocument": {"uri": uri_a}, "position": position});
        requests.push(("textDocument/completion", at(after(text_a, comp_needle))));
        requests.push(("textDocument/hover", at(position(text_a, ref_needle))));
        requests.push(("textDocument/definition", at(position(text_a, ref_needle))));

        let mut responses = burst(&mut client, &requests).await;
        let interactive = responses.split_off(background_count * 2);
        let [comp, hover, def] = interactive.as_slice() else {
            panic!("{language}: three interactive responses: {interactive:?}");
        };
        assert!(
            comp["result"]["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i["label"] == expected)),
            "{language}: completion answered cleanly alongside background burst: {comp}"
        );
        assert!(
            hover.get("error").is_none() && !hover["result"].is_null(),
            "{language}: hover answered cleanly alongside background burst: {hover}"
        );
        assert!(
            def.get("error").is_none() && !def["result"].is_null(),
            "{language}: definition answered cleanly alongside background burst: {def}"
        );

        for resp in &responses {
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

        let pos_a = after(text_a, needle_a);
        let pos_b = after(text_b, needle_b);
        let hover_pos = position(text_a, hover_needle);

        // Fire 8 rapid completions for document A, interleaved with document B
        // completion and document A hover.
        let completion = |uri: &str, position: &Value| {
            (
                "textDocument/completion",
                json!({"textDocument": {"uri": uri}, "position": position}),
            )
        };
        let mut requests = vec![completion(uri_a, &pos_a); 8];
        requests.push(completion(uri_b, &pos_b));
        requests.push((
            "textDocument/hover",
            json!({"textDocument": {"uri": uri_a}, "position": hover_pos}),
        ));

        let responses = burst(&mut client, &requests).await;
        let [superseded @ .., latest, comp_b, hover] = responses.as_slice() else {
            panic!("{language}: ten responses: {responses:?}");
        };
        for resp in superseded {
            if let Some(code) = resp["error"]["code"].as_i64() {
                assert_eq!(
                    code, -32800,
                    "{language}: a superseded completion answers -32800: {resp}"
                );
            }
        }

        assert!(
            latest["result"]["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i["label"] == expected_a)),
            "{language}: latest completion answered cleanly: {latest}"
        );

        assert!(
            comp_b["result"]["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i["label"] == expected_b)),
            "{language}: document B completion answered cleanly: {comp_b}"
        );

        assert!(
            hover.get("error").is_none() && !hover["result"].is_null(),
            "{language}: document A hover answered cleanly: {hover}"
        );
    }
}
