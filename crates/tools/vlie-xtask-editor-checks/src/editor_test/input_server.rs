// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A language server that only asks `vlie/inputRequest`, over stdio.
//!
//! The editor plugins' tests start it in place of `vlie lsp`. Once the client
//! is initialized it asks the questions of `questions()` in turn, and writes
//! what the client declared and answered to the report file.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use vlie_xtask_core::rpc::{read_lsp_frame, write_lsp_frame};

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
    serve(BufReader::new(stdin.lock()), stdout.lock(), |seen| {
        std::fs::write(report, serde_json::to_vec(seen)?)
            .with_context(|| format!("writing {}", report.display()))
    })
}

fn send(output: &mut impl Write, mut message: Value) -> Result<()> {
    message["jsonrpc"] = json!("2.0");
    write_lsp_frame(output, &message)
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Phase {
    Initialize,
    Initialized,
    Answer,
    Complete,
}

/// Serves the editor input-request conversation over framed streams and
/// delivers each updated answer report to the supplied sink.
///
/// # Errors
/// Returns a framing, JSON, stream, or report-sink error.
pub fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    mut report: impl FnMut(&Value) -> Result<()>,
) -> Result<()> {
    let questions = questions();
    let mut declared = Value::Null;
    let mut answers: Vec<Value> = Vec::new();
    let mut phase = Phase::Initialize;

    while let Some(message) = read_lsp_frame(&mut input)? {
        let method = message.get("method").and_then(Value::as_str);
        match method {
            Some("initialize") if phase == Phase::Initialize && message.get("id").is_some() => {
                declared =
                    message["params"]["capabilities"]["experimental"]["vlieInputRequest"].clone();
                send(
                    &mut output,
                    json!({"id": message["id"], "result": {
                        "capabilities": {"experimental": {"vlie": {
                            "protocol": PROTOCOL, "serverRequests": ["vlie/inputRequest"]}}},
                        "serverInfo": {"name": "vlie", "version": "0.0.0"}}}),
                )?;
                phase = Phase::Initialized;
            }
            Some("initialized") if phase == Phase::Initialized => {
                ask(&mut output, &questions[0], 0)?;
                phase = Phase::Answer;
            }
            Some("exit") => break,
            None if phase == Phase::Answer
                && message["id"].as_str() == Some(format!("input-{}", answers.len()).as_str()) =>
            {
                // A reply has exactly one of these fields. An error reply is
                // kept in full; a dismissal has an explicit `null` result.
                let answer = match (message.get("result"), message.get("error")) {
                    (Some(result), None) => result.clone(),
                    (None, Some(_)) => message,
                    _ => continue,
                };
                answers.push(answer);
                let seen = json!({"declared": declared, "answers": answers});
                report(&seen)?;
                if let Some(question) = questions.get(answers.len()) {
                    ask(&mut output, question, answers.len())?;
                } else {
                    phase = Phase::Complete;
                }
            }
            Some("initialize" | "initialized") => {}
            Some(_) if message.get("id").is_some() => {
                send(&mut output, json!({"id": message["id"], "result": null}))?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn ask(output: &mut impl Write, params: &Value, number: usize) -> Result<()> {
    send(
        output,
        json!({"id": format!("input-{number}"), "method": "vlie/inputRequest",
                "params": params}),
    )
}
