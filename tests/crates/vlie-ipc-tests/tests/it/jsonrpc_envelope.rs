// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_ipc::jsonrpc::{Envelope, Frame, INTERNAL_ERROR, INVALID_REQUEST, PARSE_ERROR};

fn frame(body: impl AsRef<[u8]>) -> Frame {
    Frame {
        body: body.as_ref().to_vec(),
        utf8: true,
    }
}

/// The answer to `body`, and the request its rejection fails.
fn rejected(body: impl AsRef<[u8]>) -> (Value, Option<Value>) {
    let frame = frame(body);
    let rejection = Envelope::read(&frame).unwrap_err();
    let answer: Value = serde_json::from_slice(&rejection.answer()).unwrap();
    assert_eq!(answer["jsonrpc"], "2.0");
    assert!(!answer["error"]["message"].as_str().unwrap().is_empty());
    // An answer is itself a valid message, so a peer never has to reject it. Only an ID that
    // LSP doesn't allow comes back as the peer wrote it.
    let answered = Frame {
        body: rejection.answer(),
        utf8: true,
    };
    assert!(
        answer["id"].is_f64()
            || answer["id"]
                .as_i64()
                .is_some_and(|id| i32::try_from(id).is_err())
            || matches!(
                Envelope::read(&answered),
                Ok(Envelope::Response { .. } | Envelope::Report { .. })
            )
    );
    let failure = rejection
        .failure(INTERNAL_ERROR)
        .map(|body| serde_json::from_slice::<Value>(&body).unwrap()["id"].clone());
    (answer, failure)
}

#[test]
fn valid_messages_keep_their_members_as_written() {
    let nested = format!("{}null{}", "[".repeat(1000), "]".repeat(1000));
    let request = frame(format!(
        r#"{{ "params": {nested}, "extra": 1e999, "id": "é", "method": "a\/b", "jsonrpc": "2.0" }}"#
    ));
    let Ok(Envelope::Request { id, method, params }) = Envelope::read(&request) else {
        panic!("a request");
    };
    assert_eq!(id.raw(), "\"é\"");
    assert_eq!(id.to_value(), "é");
    assert_eq!(method, "a/b");
    assert_eq!(params.unwrap().get(), nested);

    for (body, method_absent) in [
        (r#"{"jsonrpc":"2.0","method":"m"}"#, false),
        (r#"{"jsonrpc":"2.0","id":-2147483648,"result":null}"#, true),
        (r#"{"jsonrpc":"2.0","id":1,"result":2,"error":null}"#, true),
    ] {
        let frame = frame(body);
        let envelope = Envelope::read(&frame).unwrap();
        assert_eq!(
            matches!(envelope, Envelope::Response { outcome: Ok(_), .. }),
            method_absent,
            "{body}"
        );
    }
    let failed =
        frame(r#"{"jsonrpc":"2.0","id":1,"result":null,"error":{"code":-1,"message":"m"}}"#);
    assert!(matches!(
        Envelope::read(&failed),
        Ok(Envelope::Response {
            outcome: Err(_),
            ..
        })
    ));
}

#[test]
fn text_that_is_no_json_is_a_parse_error_without_an_id() {
    for body in [
        &b""[..],
        b"{",
        b"!",
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"m\"} x",
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"\xff\"}",
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"m\",\"params\":{\"a\":}}",
        b"[1,",
    ] {
        let (answer, failure) = rejected(body);
        assert_eq!(answer["error"]["code"], PARSE_ERROR, "{answer}");
        assert_eq!(answer["id"], Value::Null, "{answer}");
        assert_eq!(failure, None);
    }
    let mut declared = frame(r#"{"jsonrpc":"2.0","id":1,"method":"m"}"#);
    declared.utf8 = false;
    assert_eq!(Envelope::read(&declared).unwrap_err().code, PARSE_ERROR);
}

#[test]
fn an_invalid_request_is_answered_with_the_id_it_has() {
    for (body, id) in [
        (r#"{"id":1,"method":"m"}"#, json!(1)),
        (r#"{"jsonrpc":"1.0","id":"x","method":"m"}"#, json!("x")),
        (r#"{"jsonrpc":2.0,"id":1,"method":"m"}"#, json!(1)),
        (r#"{"jsonrpc":"2.0","id":2,"method":7}"#, json!(2)),
        (
            r#"{"jsonrpc":"2.0","id":2147483648,"method":"m"}"#,
            json!(2_147_483_648_u32),
        ),
        (r#"{"jsonrpc":"2.0","id":1.5,"method":"m"}"#, json!(1.5)),
        (r#"{"jsonrpc":"2.0","id":null,"method":"m"}"#, Value::Null),
        (r#"{"jsonrpc":"2.0","id":{},"method":"m"}"#, Value::Null),
        (r#"{"jsonrpc":"2.0","id":true,"method":"m"}"#, Value::Null),
        (
            r#"{"jsonrpc":"2.0","id":1,"id":2,"method":"m"}"#,
            Value::Null,
        ),
        (r#"{"method":"m"}"#, Value::Null),
        (r#"[{"jsonrpc":"2.0","id":1,"method":"m"}]"#, Value::Null),
        ("[]", Value::Null),
        ("7", Value::Null),
        ("\"text\"", Value::Null),
        ("null", Value::Null),
    ] {
        let (answer, failure) = rejected(body);
        assert_eq!(answer["error"]["code"], INVALID_REQUEST, "{body}: {answer}");
        assert_eq!(answer["id"], id, "{body}: {answer}");
        assert_eq!(failure, None, "{body}");
    }
}

/// The ID of a response belongs to the receiver's requests, so the sender's answer leaves it
/// out, and the request it names ends.
#[test]
fn an_invalid_response_fails_the_request_it_names() {
    for (body, failed) in [
        (r#"{"jsonrpc":"2.0","id":3}"#, Some(json!(3))),
        (
            r#"{"jsonrpc":"2.0","id":3,"result":1,"error":{"code":1,"message":"m"}}"#,
            Some(json!(3)),
        ),
        (r#"{"jsonrpc":"2.0","id":3,"error":{}}"#, Some(json!(3))),
        (r#"{"jsonrpc":"2.0","id":3,"error":"m"}"#, Some(json!(3))),
        (r#"{"id":"r","result":1}"#, Some(json!("r"))),
        (r#"{"jsonrpc":"2.0","id":null,"result":1}"#, None),
        (r#"{"jsonrpc":"2.0","result":1}"#, None),
        (r#"{"jsonrpc":"2.0"}"#, None),
    ] {
        let (answer, failure) = rejected(body);
        assert_eq!(answer["error"]["code"], INVALID_REQUEST, "{body}: {answer}");
        assert_eq!(answer["id"], Value::Null, "{body}: {answer}");
        assert_eq!(failure, failed, "{body}");
    }
}

#[test]
fn an_error_without_a_request_is_a_report() {
    for id in ["", r#""id":null,"#] {
        let body = format!(r#"{{"jsonrpc":"2.0",{id}"error":{{"code":-32700,"message":"m"}}}}"#);
        assert!(matches!(
            Envelope::read(&frame(body)),
            Ok(Envelope::Report { .. })
        ));
    }
}
