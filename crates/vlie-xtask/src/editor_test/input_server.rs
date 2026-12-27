// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A language server that only asks `vlie/inputRequest`, over stdio.
//!
//! The editor plugins' tests start it in place of `vlie lsp`. Once the client
//! is initialized it asks the questions of `questions()` in turn, and writes
//! what the client declared and answered to the report file.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

const PROTOCOL: u32 = 5;

fn questions() -> [Value; 2] {
    [
        json!({"title": "Change header", "key": "name", "label": "New name", "kind": "text",
               "default": "Old"}),
        json!({"title": "Change header", "key": "name", "label": "New name", "kind": "text",
               "default": "Dismissed"}),
    ]
}

pub(super) fn run(report: &Path) -> Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve(BufReader::new(stdin.lock()), stdout.lock(), report)
}

/// The next message, or `None` when the client has closed the stream.
fn read_message(input: &mut impl BufRead) -> Result<Option<Value>> {
    let mut length = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        if line == b"\r\n" {
            let length = length.context("a message without Content-Length")?;
            let mut body = vec![0; length];
            input.read_exact(&mut body)?;
            return Ok(Some(serde_json::from_slice(&body)?));
        }
        let text = String::from_utf8_lossy(&line);
        if let Some((name, value)) = text.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = Some(value.trim().parse().context("a bad Content-Length")?);
        }
    }
}

fn send(output: &mut impl Write, message: &Value) -> Result<()> {
    let mut body = json!({"jsonrpc": "2.0"});
    if let (Some(target), Some(fields)) = (body.as_object_mut(), message.as_object()) {
        target.extend(fields.clone());
    }
    let body = serde_json::to_vec(&body)?;
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(&body)?;
    output.flush()?;
    Ok(())
}

fn serve(mut input: impl BufRead, mut output: impl Write, report: &Path) -> Result<()> {
    let questions = questions();
    let mut declared = Value::Null;
    let mut answers: Vec<Value> = Vec::new();

    while let Some(message) = read_message(&mut input)? {
        let method = message.get("method").and_then(Value::as_str);
        match method {
            Some("initialize") => {
                declared =
                    message["params"]["capabilities"]["experimental"]["vlieInputRequest"].clone();
                send(
                    &mut output,
                    &json!({"id": message["id"], "result": {
                        "capabilities": {"experimental": {"vlie": {
                            "protocol": PROTOCOL, "serverRequests": ["vlie/inputRequest"]}}},
                        "serverInfo": {"name": "vlie", "version": "0.0.0"}}}),
                )?;
            }
            Some("initialized") => ask(&mut output, &questions, answers.len())?,
            Some("exit") => break,
            None if message["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("input-")) =>
            {
                // An error reply has no `result`, unlike a dismissal's `null`.
                answers.push(
                    message
                        .get("result")
                        .cloned()
                        .unwrap_or_else(|| message.clone()),
                );
                let seen = json!({"declared": declared, "answers": answers});
                std::fs::write(report, serde_json::to_vec(&seen)?)
                    .with_context(|| format!("writing {}", report.display()))?;
                if answers.len() < questions.len() {
                    ask(&mut output, &questions, answers.len())?;
                }
            }
            Some(_) if message.get("id").is_some() => {
                send(&mut output, &json!({"id": message["id"], "result": null}))?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn ask(output: &mut impl Write, questions: &[Value], number: usize) -> Result<()> {
    let Some(params) = questions.get(number) else {
        bail!("question {number} doesn't exist");
    };
    send(
        output,
        &json!({"id": format!("input-{number}"), "method": "vlie/inputRequest",
                "params": params}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(message: &Value) -> Vec<u8> {
        let body = serde_json::to_vec(message).unwrap();
        let mut framed = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        framed.extend(body);
        framed
    }

    /// The server's replies to `messages`, and what it reported.
    fn converse(messages: &[Value]) -> (Vec<Value>, Option<Value>) {
        let directory = tempfile::tempdir().unwrap();
        let report = directory.path().join("input.json");
        let input: Vec<u8> = messages.iter().flat_map(frame).collect();
        let mut output = Vec::new();
        serve(input.as_slice(), &mut output, &report).unwrap();
        let mut replies = Vec::new();
        let mut rest = output.as_slice();
        while !rest.is_empty() {
            replies.push(read_message(&mut rest).unwrap().unwrap());
        }
        let seen = std::fs::read(&report)
            .ok()
            .map(|bytes| serde_json::from_slice(&bytes).unwrap());
        (replies, seen)
    }

    fn initialize(experimental: &Value) -> Value {
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
               "params": {"capabilities": {"experimental": experimental}}})
    }

    fn initialized() -> Value {
        json!({"jsonrpc": "2.0", "method": "initialized", "params": {}})
    }

    #[test]
    fn asks_both_questions_and_reports_what_the_client_declared_and_answered() {
        let (replies, seen) = converse(&[
            initialize(&json!({"vlieInputRequest": true})),
            initialized(),
            json!({"jsonrpc": "2.0", "id": "input-0", "result": "Old"}),
            json!({"jsonrpc": "2.0", "id": "input-1", "result": null}),
        ]);
        assert_eq!(replies[0]["id"], 1);
        assert_eq!(
            replies[0]["result"]["capabilities"]["experimental"]["vlie"]["protocol"],
            5
        );
        assert_eq!(replies[1]["method"], "vlie/inputRequest");
        assert_eq!(replies[1]["id"], "input-0");
        assert_eq!(replies[1]["params"]["default"], "Old");
        assert_eq!(replies[2]["id"], "input-1");
        assert_eq!(replies[2]["params"]["default"], "Dismissed");
        assert_eq!(replies.len(), 3);
        assert_eq!(
            seen.unwrap(),
            json!({"declared": true, "answers": ["Old", null]})
        );
    }

    #[test]
    fn a_client_that_declares_nothing_is_reported_as_such() {
        let (_, seen) = converse(&[
            initialize(&Value::Null),
            initialized(),
            json!({"jsonrpc": "2.0", "id": "input-0", "result": "x"}),
        ]);
        assert_eq!(seen.unwrap()["declared"], Value::Null);
    }

    #[test]
    fn an_error_reply_is_kept_whole_unlike_a_dismissal() {
        let error = json!({"jsonrpc": "2.0", "id": "input-0",
                           "error": {"code": -32601, "message": "no"}});
        let (_, seen) = converse(&[initialize(&json!({})), initialized(), error.clone()]);
        assert_eq!(seen.unwrap()["answers"], json!([error]));
    }

    #[test]
    fn other_requests_are_answered_with_null_and_notifications_ignored() {
        let (replies, seen) = converse(&[
            json!({"jsonrpc": "2.0", "id": 9, "method": "workspace/configuration"}),
            json!({"jsonrpc": "2.0", "method": "textDocument/didOpen"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
            json!({"jsonrpc": "2.0", "id": 10, "method": "never/read"}),
        ]);
        assert_eq!(
            replies,
            [json!({"jsonrpc": "2.0", "id": 9, "result": null})]
        );
        assert!(seen.is_none());
    }
}
