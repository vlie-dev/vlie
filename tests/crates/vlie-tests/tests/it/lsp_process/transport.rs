// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a server does with input that isn't a valid message, over the pipes of
//! a direct session and of one the daemon serves.

use std::cell::RefCell;

use super::*;

/// A frame around `body`.
fn framed(body: impl AsRef<[u8]>) -> Vec<u8> {
    framed_as("Content-Length", "", body)
}

/// A frame whose length header is spelled `name`, with the lines of `more`
/// behind it.
fn framed_as(name: &str, more: &str, body: impl AsRef<[u8]>) -> Vec<u8> {
    let body = body.as_ref();
    let mut frame = format!("{name}: {}\r\n{more}\r\n", body.len()).into_bytes();
    frame.extend_from_slice(body);
    frame
}

/// Whether `message` is an answer rather than a call of the server.
fn is_answer(message: &Value) -> bool {
    message["method"].is_null()
}

fn end_well(server: &mut LspClient) {
    server.send(&json!({"jsonrpc": "2.0", "id": "end", "method": "shutdown"}));
    server.receive_until(|message| is_answer(message) && message["id"] == "end");
    server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(server.exit_code(), 0);
}

/// REQ-9810: a message that can't be taken is answered with the error that
/// fits, and the next one is served. Both server paths answer alike.
#[test]
fn an_invalid_message_is_answered_and_the_session_goes_on() {
    const PARSE_ERROR: i32 = -32700;
    const INVALID_REQUEST: i32 = -32600;
    const METHOD_NOT_FOUND: i32 = -32601;
    const INVALID_PARAMS: i32 = -32602;
    let deep = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"m","params":{{"a":{}{}}}}}"#,
        "[".repeat(200),
        "]".repeat(200)
    );
    let call = r#"{"jsonrpc":"2.0","id":7,"method":"vlie/none"}"#;
    let latin = "Content-Type: application/vscode-jsonrpc; charset=latin1\r\n";
    let utf8 = "CONTENT-TYPE: application/vscode-jsonrpc; charset=UTF8\r\n";
    let messages = [
        // Malformed bodies.
        (framed("{"), PARSE_ERROR, Value::Null),
        (framed(""), PARSE_ERROR, Value::Null),
        (framed(r#"{"jsonrpc":"2.0",}"#), PARSE_ERROR, Value::Null),
        (framed(b"\"\xff\""), PARSE_ERROR, Value::Null),
        (
            framed_as("Content-Length", latin, call),
            PARSE_ERROR,
            Value::Null,
        ),
        // Invalid envelopes.
        (framed("42"), INVALID_REQUEST, Value::Null),
        (framed("{}"), INVALID_REQUEST, Value::Null),
        (
            framed(r#"{"id":7,"method":"m"}"#),
            INVALID_REQUEST,
            json!(7),
        ),
        (
            framed(r#"{"jsonrpc":"1.0","id":"a","method":"m"}"#),
            INVALID_REQUEST,
            json!("a"),
        ),
        (
            framed(r#"{"jsonrpc":"2.0","id":7,"method":1}"#),
            INVALID_REQUEST,
            json!(7),
        ),
        (
            framed(r#"{"jsonrpc":"2.0","id":null,"method":"m"}"#),
            INVALID_REQUEST,
            Value::Null,
        ),
        (
            framed(r#"{"jsonrpc":"2.0","id":1.5,"method":"m"}"#),
            INVALID_REQUEST,
            json!(1.5),
        ),
        (
            framed(r#"{"jsonrpc":"2.0","id":7,"id":8,"method":"m"}"#),
            INVALID_REQUEST,
            Value::Null,
        ),
        (framed(&deep), INVALID_REQUEST, json!(7)),
        // Batches.
        (framed("[]"), INVALID_REQUEST, Value::Null),
        (
            framed(format!("[{call},{call}]")),
            INVALID_REQUEST,
            Value::Null,
        ),
        // Invalid responses.
        (
            framed(r#"{"jsonrpc":"2.0","id":7}"#),
            INVALID_REQUEST,
            Value::Null,
        ),
        (
            framed(r#"{"jsonrpc":"2.0","id":7,"result":1,"error":{"code":1,"message":"m"}}"#),
            INVALID_REQUEST,
            Value::Null,
        ),
        (
            framed(r#"{"jsonrpc":"2.0","id":7,"error":{"message":"m"}}"#),
            INVALID_REQUEST,
            Value::Null,
        ),
        (
            framed(r#"{"jsonrpc":"2.0","id":null,"result":1}"#),
            INVALID_REQUEST,
            Value::Null,
        ),
        // Valid messages that no handler takes, in the spellings a header may have.
        (framed(call), METHOD_NOT_FOUND, json!(7)),
        (
            framed_as("content-length", utf8, call),
            METHOD_NOT_FOUND,
            json!(7),
        ),
        (
            framed(r#"{"jsonrpc":"2.0","id":7,"method":"textDocument/hover","params":[1]}"#),
            INVALID_PARAMS,
            json!(7),
        ),
    ];
    let direct = RefCell::new(Vec::new());
    with_and_without_daemon(|vlie, served_by| {
        let workspace = workspace();
        let mut server = LspClient::start(vlie());
        server.initialize(workspace.path(), &Value::Null);
        let mut answers = Vec::new();
        for (message, code, id) in &messages {
            let shown = String::from_utf8_lossy(message).into_owned();
            server.send_bytes(message);
            server.send(&json!({"jsonrpc": "2.0", "id": "next", "method": "vlie/next"}));
            let answer = server.receive_until(is_answer);
            assert_eq!(answer["jsonrpc"], "2.0", "{shown}: {answer}");
            assert_eq!(answer["error"]["code"], *code, "{shown}: {answer}");
            assert_eq!(answer.get("id"), Some(id), "{shown}: {answer}");
            let next = server.receive_until(is_answer);
            assert_eq!(next["id"], "next", "{shown}: {next}");
            answers.push(answer);
        }
        // Neither an answer to no request nor a report of a lost message is answered.
        server.send(&json!({"jsonrpc": "2.0", "id": 7, "result": null}));
        server.send(&json!({"jsonrpc": "2.0", "id": null, "error": {"code": 1, "message": "m"}}));
        server.send(&json!({"jsonrpc": "2.0", "id": "next", "method": "vlie/next"}));
        assert_eq!(server.receive_until(is_answer)["id"], "next");
        end_well(&mut server);
        match served_by {
            Server::Standalone => *direct.borrow_mut() = answers,
            Server::Daemon => assert_eq!(answers, *direct.borrow()),
        }
    });
}

/// REQ-9810: a second request with an ID in flight is refused, and the first
/// one still gets its own answer.
#[test]
fn a_request_id_in_flight_is_refused_a_second_time() {
    with_and_without_daemon(|vlie, _| {
        let workspace = workspace();
        let mut server = LspClient::start(vlie());
        server.initialize_with_capabilities(
            workspace.path(),
            &Value::Null,
            &json!({"window": {"workDoneProgress": true}}),
        );
        // References wait for the index, which starts once its progress has a token.
        let token =
            server.receive_until(|message| message["method"] == "window/workDoneProgress/create");
        let uri = file_uri(&workspace.path().join("A.java"));
        let request = json!({
            "jsonrpc": "2.0", "id": 7, "method": "textDocument/references",
            "params": {
                "textDocument": {"uri": uri}, "position": {"line": 0, "character": 6},
                "context": {"includeDeclaration": true}
            }
        });
        server.send(&request);
        server.send(&request);
        let refused = server.receive_until(is_answer);
        assert_eq!(refused["id"], 7, "{refused}");
        assert_eq!(refused["error"]["code"], -32600, "{refused}");
        server.send(&json!({"jsonrpc": "2.0", "id": token["id"], "result": null}));
        let found = server.receive_until(is_answer);
        assert_eq!(found["id"], 7, "{found}");
        assert_eq!(found["result"][0]["uri"], uri, "{found}");
        end_well(&mut server);
    });
}

/// REQ-9810: an invalid answer ends the server's request it names, so the
/// server doesn't wait for another one.
#[test]
fn an_invalid_answer_ends_the_request_of_the_server() {
    with_and_without_daemon(|vlie, _| {
        let workspace = workspace();
        let mut server = LspClient::start(vlie());
        server.initialize_with_capabilities(
            workspace.path(),
            &Value::Null,
            &json!({"workspace": {"configuration": true}}),
        );
        let asked = server.receive_until(|message| message["method"] == "workspace/configuration");
        server.send(&json!({"jsonrpc": "2.0", "id": asked["id"]}));
        let answer = server.receive_until(|message| is_answer(message) && message["id"].is_null());
        assert_eq!(answer["error"]["code"], -32600, "{answer}");
        // The workspace opens without the settings.
        server.receive_until(|message| {
            message["method"] == "$/logTrace"
                && message["params"]["message"] == "usage collection finished"
        });
        end_well(&mut server);
    });
}

/// REQ-9810: a number ends where LSP's `uinteger` does. A position that is
/// valid but past the end of its line still counts as the end.
#[test]
fn a_number_past_the_range_of_a_uinteger_is_refused() {
    const LAST: u32 = i32::MAX.unsigned_abs();
    with_and_without_daemon(|vlie, _| {
        let workspace = workspace();
        let mut server = LspClient::start(vlie());
        server.initialize(workspace.path(), &Value::Null);
        let uri = file_uri(&workspace.path().join("A.java"));
        server.send(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "java", "version": 1, "text": "class A {"
            }}
        }));
        let position = |character: u32| json!({"line": 0, "character": character});
        let changes = [
            (LAST, " int kept;"),
            (LAST + 1, " int past;"),
            (u32::MAX, " int last;"),
        ];
        for (version, (character, text)) in (2..).zip(changes) {
            let range = json!({"start": position(character), "end": position(character)});
            server.send(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didChange",
                "params": {
                    "textDocument": {"uri": uri, "version": version},
                    "contentChanges": [{"range": range, "text": text}]
                }
            }));
        }
        for (character, refused) in [(LAST, false), (LAST + 1, true), (u32::MAX, true)] {
            server.send(&json!({
                "jsonrpc": "2.0", "id": character, "method": "textDocument/hover",
                "params": {"textDocument": {"uri": uri}, "position": position(character)}
            }));
            let answer = server.receive_until(is_answer);
            // As an ID the number is past the range too. Indexing can interrupt a valid request.
            let code = &answer["error"]["code"];
            let valid = code.is_null() || *code == -32801;
            assert!(if refused { *code == -32600 } else { valid }, "{answer}");
            server.send(&json!({
                "jsonrpc": "2.0", "id": 7, "method": "textDocument/hover",
                "params": {"textDocument": {"uri": uri}, "position": position(character)}
            }));
            let answer = server.receive_until(is_answer);
            let code = &answer["error"]["code"];
            let valid = code.is_null() || *code == -32801;
            assert!(if refused { *code == -32602 } else { valid }, "{answer}");
        }
        // The server has no symbols before it has indexed the workspace.
        let mut symbols = String::new();
        crate::daemon::eventually("the symbols are answered", || {
            server.send(&json!({
                "jsonrpc": "2.0", "id": 8, "method": "textDocument/documentSymbol",
                "params": {"textDocument": {"uri": uri}}
            }));
            let answer = server.receive_until(is_answer);
            symbols = answer["result"].to_string();
            answer["result"].is_array()
        });
        assert!(symbols.contains("kept"), "{symbols}");
        assert!(
            !symbols.contains("past") && !symbols.contains("last"),
            "{symbols}"
        );
        end_well(&mut server);
    });
}

/// REQ-1296, REQ-9810: an `initialize` request with a number past the range is
/// refused, and the client can send another.
#[test]
fn a_refused_initialize_request_can_be_repeated() {
    const LAST: u32 = i32::MAX.unsigned_abs();
    with_and_without_daemon(|vlie, _| {
        let workspace = workspace();
        let mut server = LspClient::start(vlie());
        let capabilities = |limit| json!({"textDocument": {"foldingRange": {"rangeLimit": limit}}});
        for limit in [LAST + 1, u32::MAX] {
            server.send(&json!({
                "jsonrpc": "2.0", "id": "refused", "method": "initialize",
                "params": {
                    "processId": null, "rootUri": file_uri(workspace.path()),
                    "capabilities": capabilities(limit)
                }
            }));
            let answer = server.receive_until(is_answer);
            assert_eq!(answer["error"]["code"], -32602, "{answer}");
        }
        let accepted = capabilities(LAST);
        server.initialize_with_capabilities(workspace.path(), &Value::Null, &accepted);
        end_well(&mut server);
    });
}

/// REQ-9810: input that can't be split into messages ends the session, with
/// the reason in the log. What came before it is still answered.
#[test]
fn broken_framing_ends_the_session_and_says_why() {
    const INCOMPLETE: &str = "the stream ended inside a message";
    let padded = format!("X-Padding: {}\r\n", "x".repeat(16 * 1024));
    let past = format!("Content-Length: {}\r\n\r\n", 64 * 1024 * 1024 + 1);
    let cases = [
        (past.as_str(), "declared message length exceeds"),
        (
            "Content-Length: 99999999999999999999999\r\n\r\n",
            "message length",
        ),
        (
            "Content-Length: -1\r\n\r\n",
            "no single valid Content-Length",
        ),
        (
            "Content-Type: x\r\n\r\n{}",
            "no single valid Content-Length",
        ),
        ("no header\r\n\r\n", "header is malformed"),
        (padded.as_str(), "header is longer than"),
        // The client leaves in the middle of a message.
        ("Content-Length: 100\r\n\r\n{\"jsonrpc\"", INCOMPLETE),
        ("Content-Le", INCOMPLETE),
    ];
    with_and_without_daemon(|vlie, _| {
        for (input, reason) in cases {
            let workspace = workspace();
            let log = tempfile::NamedTempFile::new().unwrap();
            let stderr = Stdio::from(log.reopen().unwrap());
            let mut server = LspClient::start_with_stderr(vlie(), stderr);
            server.initialize(workspace.path(), &Value::Null);
            let mut bytes = framed(r#"{"jsonrpc":"2.0","id":7,"method":"vlie/none"}"#);
            bytes.extend_from_slice(input.as_bytes());
            server.send_bytes(&bytes);
            assert_eq!(server.receive_until(is_answer)["id"], 7);
            if reason == INCOMPLETE {
                server.close_input();
            }
            assert_eq!(server.exit_code(), 1);
            let stderr = std::fs::read_to_string(log.path()).unwrap();
            assert!(stderr.contains(reason), "{input:.60}: {stderr}");
        }
    });
}
