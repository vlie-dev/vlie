// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::value::RawValue;
use serde_json::{Value, json};
use vlie_ipc::jsonrpc::{Envelope, Frame, INTERNAL_ERROR};

use super::wire_fixture::Random;

/// The codes JSON-RPC 2.0 gives a body that is no JSON, and JSON that is no message.
const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;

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
        answer["id"].as_number().is_some_and(|number| {
            number.as_f64().is_some_and(f64::is_finite)
                && number.as_i64().is_none_or(|id| i32::try_from(id).is_err())
        }) || matches!(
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
        (
            r#"{"jsonrpc":"2.0","id":-2147483649,"method":"m"}"#,
            json!(-2_147_483_649_i64),
        ),
        (r#"{"jsonrpc":"2.0","id":1.5,"method":"m"}"#, json!(1.5)),
        // Numbers outside the finite f64 range and invalid strings cannot be echoed.
        (r#"{"jsonrpc":"2.0","id":1e999,"method":"m"}"#, Value::Null),
        (r#"{"jsonrpc":"2.0","id":-1e999,"method":"m"}"#, Value::Null),
        (
            r#"{"jsonrpc":"2.0","id":18446744073709551615,"method":"m"}"#,
            json!(u64::MAX),
        ),
        (
            r#"{"jsonrpc":"2.0","id":"\ud800","method":"m"}"#,
            Value::Null,
        ),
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
        ("-7", Value::Null),
        ("1.5", Value::Null),
        ("true", Value::Null),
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
        (r#"{"jsonrpc":"2.0","id":3,"error":null}"#, Some(json!(3))),
        (
            r#"{"jsonrpc":"2.0","id":3,"error":{"code":1}}"#,
            Some(json!(3)),
        ),
        (
            r#"{"jsonrpc":"2.0","id":3,"error":{"code":"1","message":"m"}}"#,
            Some(json!(3)),
        ),
        (
            r#"{"jsonrpc":"2.0","id":3,"error":{"code":1.5,"message":"m"}}"#,
            Some(json!(3)),
        ),
        // An ID that isn't valid names no request, and its error is no report.
        (
            r#"{"jsonrpc":"2.0","id":1.5,"error":{"code":1,"message":"m"}}"#,
            None,
        ),
        (r#"{"jsonrpc":"2.0","id":1.5,"result":1}"#, None),
        (r#"{"error":{"code":1,"message":"m"}}"#, None),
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

fn raw(text: &str) -> Box<RawValue> {
    RawValue::from_string(text.to_owned()).unwrap()
}

/// An envelope as a tuple: its kind, the ID, the method, and the payload as written.
fn parts<'a>(envelope: &'a Envelope<'_>) -> (&'static str, Option<&'a str>, &'a str, &'a str) {
    let text = |params: &Option<&'a RawValue>| params.map_or("", RawValue::get);
    match envelope {
        Envelope::Request { id, method, params } => {
            ("request", Some(id.raw()), method.as_str(), text(params))
        }
        Envelope::Notification { method, params } => {
            ("notification", None, method.as_str(), text(params))
        }
        Envelope::Response {
            id,
            outcome: Ok(result),
        } => ("result", Some(id.raw()), "", result.get()),
        Envelope::Response {
            id,
            outcome: Err(error),
        } => ("error", Some(id.raw()), "", error.get()),
        Envelope::Report { error } => ("report", None, "", error.get()),
    }
}

#[test]
fn each_kind_of_message_gives_its_payload() {
    for (members, expected) in [
        (r#""id":1,"method":"m""#, ("request", Some("1"), "m", "")),
        (
            r#""id":1,"method":"m","params":null"#,
            ("request", Some("1"), "m", "null"),
        ),
        (
            r#""method":"m","params":{"a" : 1}"#,
            ("notification", None, "m", r#"{"a" : 1}"#),
        ),
        // A method makes a message a call, whatever else it holds.
        (
            r#""method":"m","result":1,"error":2"#,
            ("notification", None, "m", ""),
        ),
        (
            r#""id": "a" ,"result":[ 1 ]"#,
            ("result", Some(r#""a""#), "", "[ 1 ]"),
        ),
        (
            r#""id":1,"error":{"code":1,"message":"m","data":[1]}"#,
            (
                "error",
                Some("1"),
                "",
                r#"{"code":1,"message":"m","data":[1]}"#,
            ),
        ),
        (
            r#""error":{"message":"m","code":-1}"#,
            ("report", None, "", r#"{"message":"m","code":-1}"#),
        ),
        // Members are compared by their text, not by their spelling.
        (
            r#""\u006dethod":"m","Method":"other""#,
            ("notification", None, "m", ""),
        ),
    ] {
        let message = frame(format!(r#"{{"jsonrpc":"2.0",{members}}}"#));
        let envelope = Envelope::read(&message).unwrap();
        assert_eq!(parts(&envelope), expected, "{members}");
    }
}

#[test]
fn a_request_id_is_a_string_or_a_32_bit_integer() {
    for (id, value) in [
        ("0", json!(0)),
        ("2147483647", json!(i32::MAX)),
        ("-2147483648", json!(i32::MIN)),
        (r#""""#, json!("")),
        (r#""7""#, json!("7")),
        (r#""\u0041""#, json!("A")),
    ] {
        let message = frame(format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"m"}}"#));
        let Ok(Envelope::Request { id: read, .. }) = Envelope::read(&message) else {
            panic!("{id} is the ID of a request");
        };
        assert_eq!(read.raw(), id);
        assert_eq!(read.to_value(), value);
    }
    for id in ["1.0", "1e2", "true", "null", "[1]", "{}", "9999999999"] {
        let message = frame(format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"m"}}"#));
        let rejection = Envelope::read(&message).unwrap_err();
        assert_eq!(rejection.code, INVALID_REQUEST, "{id}");
        assert_eq!(rejection.response_to, None, "{id}");
    }
}

#[test]
fn a_repeated_member_is_refused_and_a_repeated_unknown_one_is_not() {
    let once = r#""jsonrpc":"2.0","id":1,"method":"m","params":[],"result":1,"error":null"#;
    for member in [
        r#""jsonrpc":"2.0""#,
        r#""id":1"#,
        r#""method":"m""#,
        r#""params":[]"#,
        r#""result":1"#,
        r#""error":null"#,
    ] {
        let (answer, failure) = rejected(format!("{{{once},{member}}}"));
        assert_eq!(answer["error"]["code"], INVALID_REQUEST, "{member}");
        assert_eq!(answer["id"], Value::Null, "{member}");
        assert_eq!(failure, None, "{member}");
    }
    let message = frame(format!(r#"{{{once},"extra":1,"extra":2}}"#));
    assert!(matches!(
        Envelope::read(&message),
        Ok(Envelope::Request { .. })
    ));
}

/// A reader that recursed into a payload would overflow its stack here.
#[test]
fn a_payload_of_any_depth_is_left_as_it_is() {
    let depth = 200_000;
    let nested = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    for (members, kind) in [
        (format!(r#""method":"m","params":{nested}"#), "notification"),
        (format!(r#""id":1,"result":{nested}"#), "result"),
        (format!(r#""method":"m","extra":{nested}"#), "notification"),
        (
            format!(r#""error":{{"code":1,"message":"m","data":{nested}}}"#),
            "report",
        ),
    ] {
        let message = frame(format!(r#"{{"jsonrpc":"2.0",{members}}}"#));
        let envelope = Envelope::read(&message).unwrap();
        assert_eq!(parts(&envelope).0, kind);
    }
    let batch = frame(nested);
    assert_eq!(Envelope::read(&batch).unwrap_err().code, INVALID_REQUEST);
}

/// A receiver that can't decode a payload rejects the message as the envelope would: a request is
/// answered, and the request that a response names ends.
#[test]
fn a_later_rejection_names_what_the_envelope_holds() {
    let error = raw(r#"{"code":1,"message":"m"}"#);
    for (members, request, response_to) in [
        (r#""id":"a","method":"m""#, Some(r#""a""#), None),
        (r#""method":"m""#, None, None),
        (r#""id":7,"result":1"#, None, Some(json!(7))),
        (&format!(r#""id":7,"error":{error}"#), None, Some(json!(7))),
        (&format!(r#""error":{error}"#), None, None),
    ] {
        let message = frame(format!(r#"{{"jsonrpc":"2.0",{members}}}"#));
        let rejection = Envelope::read(&message).unwrap().reject("bad \"payload\"");
        assert_eq!(rejection.code, INVALID_REQUEST, "{members}");
        assert_eq!(rejection.message, "bad \"payload\"", "{members}");
        assert_eq!(rejection.to_string(), "bad \"payload\"", "{members}");
        assert_eq!(rejection.request.as_deref(), request, "{members}");
        assert_eq!(rejection.response_to, response_to, "{members}");

        let id = request.map_or(Value::Null, |id| serde_json::from_str(id).unwrap());
        assert_eq!(
            serde_json::from_slice::<Value>(&rejection.answer()).unwrap(),
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": INVALID_REQUEST, "message": "bad \"payload\""},
            }),
            "{members}"
        );
        let failure = rejection
            .failure(-5)
            .map(|body| serde_json::from_slice::<Value>(&body).unwrap());
        let expected = response_to.map(|id| {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": -5, "message": "bad \"payload\""},
            })
        });
        assert_eq!(failure, expected, "{members}");
    }
}

/// The kind and the payloads of a message don't depend on the order of its members, the space
/// between them or members of other protocols.
#[test]
fn any_order_and_spacing_of_members_reads_alike() {
    for seed in 0..1000 {
        let mut random = Random(seed);
        let id = random.pick(&["0", "-12", r#""a\"b""#, r#""é""#]);
        let payload = random.pick(&["null", "[1, {}]", r#"{"id":9,"method":"x"}"#, "\"}\""]);
        let fault = r#"{"code":-1,"message":"}"}"#;
        let call = r#""method":"a/b""#.to_owned();
        let (mut members, expected) = match random.below(5) {
            0 => (
                vec![
                    format!(r#""id":{id}"#),
                    call,
                    format!(r#""params":{payload}"#),
                ],
                ("request", Some(id), "a/b", payload),
            ),
            1 => (
                vec![call, format!(r#""params":{payload}"#)],
                ("notification", None, "a/b", payload),
            ),
            2 => (
                vec![format!(r#""id":{id}"#), format!(r#""result":{payload}"#)],
                ("result", Some(id), "", payload),
            ),
            3 => (
                vec![format!(r#""id":{id}"#), format!(r#""error":{fault}"#)],
                ("error", Some(id), "", fault),
            ),
            _ => (
                vec![format!(r#""error":{fault}"#), r#""id":null"#.to_owned()],
                ("report", None, "", fault),
            ),
        };
        members.push(r#""jsonrpc":"2.0""#.to_owned());
        members.push(format!(r#""extra{}":{payload}"#, random.below(3)));
        for last in (1..members.len()).rev() {
            members.swap(last, random.below(last + 1));
        }
        let space = random.pick(&["", " ", "\r\n\t"]);
        let body = members.join(&format!("{space},{space}"));
        let message = frame(format!("{space}{{{space}{body}{space}}}{space}"));
        let envelope = Envelope::read(&message).unwrap();
        assert_eq!(parts(&envelope), expected, "seed {seed}: {body}");
    }
}

/// Whatever an editor sends, it gets a message or an answer that is itself a message.
#[test]
fn any_damage_to_a_message_gives_a_message_or_an_answer() {
    let messages = [
        r#"{"jsonrpc":"2.0","id":1,"method":"m","params":{"a":[1,"b"]}}"#,
        r#"{"jsonrpc":"2.0","id":"r","result":null}"#,
        r#"{"jsonrpc":"2.0","id":2,"error":{"code":-1,"message":"é"}}"#,
    ];
    let mut outcomes = [0; 2];
    for seed in 0..6000 {
        let mut random = Random(seed);
        let mut body = random.pick(&messages).as_bytes().to_vec();
        for _ in 0..=random.below(3) {
            let at = random.below(body.len());
            match random.below(4) {
                0 => body[at] = random.byte(),
                1 => body[at] = *random.pick(&[&b'"', &b'{', &b'}', &b',', &b'0', &b'\\']),
                2 if body.len() > 1 => {
                    body.remove(at);
                }
                _ => body.truncate(at + 1),
            }
        }
        match Envelope::read(&frame(&body)) {
            Ok(_) => outcomes[0] += 1,
            Err(_) => {
                outcomes[1] += 1;
                rejected(&body);
            }
        }
    }
    assert!(outcomes.iter().all(|&count| count > 100), "{outcomes:?}");
}
