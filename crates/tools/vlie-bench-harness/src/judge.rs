// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Turns a server's response into an outcome (SPC-0831, "Outcomes" and
//! "Expected answers").

use std::time::Instant;

use serde_json::Value;

use crate::facts::check;
use crate::facts::positions::Expected;
use crate::lsp_client::{Response, WaitError};
use crate::outcome::Outcome;

/// The seconds from `start` to `end`, zero when `end` came first.
pub fn seconds(end: Instant, start: Instant) -> f64 {
    end.saturating_duration_since(start).as_secs_f64()
}

/// The outcome of a request that failed to produce a response.
pub fn failure(error: &anyhow::Error) -> Outcome {
    match error.downcast_ref::<WaitError>() {
        Some(WaitError::Timeout) => Outcome::Timeout,
        Some(WaitError::Exited) => Outcome::Crashed,
        Some(WaitError::Malformed) | None => Outcome::Error,
    }
}

/// The sample of a request that `error` kept from being answered.
pub fn failed(error: &anyhow::Error) -> (Outcome, Option<f64>) {
    (failure(error), None)
}

/// The outcome of `response` under `check`, and the seconds it took when it
/// passed: an error reply is `Error`, and an answer the check rejects is
/// `Failed` (REQ-3943, REQ-3944).
pub fn judge(
    response: anyhow::Result<Response>,
    to_last_byte: bool,
    check: impl FnOnce(&Value) -> bool,
) -> (Outcome, Option<f64>) {
    let response = match response {
        Ok(response) => response,
        Err(error) => return failed(&error),
    };
    let took = if to_last_byte {
        response.to_last_byte()
    } else {
        response.latency()
    };
    match &response.result {
        Err(_) => (Outcome::Error, None),
        Ok(answer) if check(answer) => (Outcome::Passed, Some(took.as_secs_f64())),
        Ok(_) => (Outcome::Failed, None),
    }
}

/// Whether `answer` to `method` satisfies `expected`, for the requests whose
/// check follows from the site's expectation alone. Under `VLIE_BENCH_TRACE`
/// a failed check is written to `failures.jsonl` there, with what was
/// expected, so a wrong expectation can be told from a wrong answer.
pub fn satisfies(method: &str, expected: &Expected, answer: &Value) -> bool {
    let passed = check_expected(method, expected, answer);
    if !passed {
        log_failure(method, expected, answer);
    }
    passed
}

/// Append one failed check to the trace directory's `failures.jsonl`.
fn log_failure(method: &str, expected: &Expected, answer: &Value) {
    use std::io::Write as _;
    let Some(dir) = std::env::var_os("VLIE_BENCH_TRACE") else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = std::path::Path::new(&dir).join("failures.jsonl");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let line = serde_json::json!({
            "method": method,
            "expected": format!("{expected:?}"),
            "answer": answer,
        });
        let _ = writeln!(file, "{line}");
    }
}

fn check_expected(method: &str, expected: &Expected, answer: &Value) -> bool {
    match (method, expected) {
        // A cut-short list excuses a missing label only where the client asks
        // again as the person types on, which E1 judges itself (REQ-3992).
        ("textDocument/completion", Expected::Label(label)) => check::completion_has(answer, label),
        ("textDocument/completion", Expected::Labels(labels)) => {
            labels.iter().all(|l| check::completion_has(answer, l))
        }
        ("textDocument/completion", Expected::Empty) => check::is_empty(answer),
        ("textDocument/documentSymbol" | "workspace/symbol", Expected::Symbols(names)) => {
            check::symbols_contain(answer, names).passed
        }
        ("workspace/symbol", Expected::Target(target)) => {
            check::symbols_contain(answer, std::slice::from_ref(&target.name)).passed
        }
        ("textDocument/definition" | "textDocument/declaration", Expected::Target(target)) => {
            target
                .location
                .as_ref()
                .is_some_and(|l| check::location_matches(answer, l))
        }
        ("textDocument/hover", Expected::Target(target)) => {
            check::hover_contains(answer, target.type_text.as_ref().unwrap_or(&target.name))
        }
        ("textDocument/references", Expected::Target(target)) => {
            let others: Vec<_> = target
                .occurrences
                .iter()
                .filter(|o| Some(*o) != target.location.as_ref())
                .cloned()
                .collect();
            check::locations_contain(answer, &others).passed
        }
        // Highlights belong to the requested document and carry no URI, so
        // the expected ones are the occurrences in the declaring file, which
        // for a local is the file the request names.
        ("textDocument/documentHighlight", Expected::Target(target)) => {
            let file = target
                .location
                .as_ref()
                .or(target.occurrences.first())
                .map(|l| l.file.clone());
            let ranges: Vec<_> = target
                .occurrences
                .iter()
                .filter(|o| Some(&o.file) == file.as_ref())
                .map(|o| o.range)
                .collect();
            !ranges.is_empty() && check::highlights_cover(answer, &ranges).passed
        }
        // A rename is prepared at the identifier the request names, which is
        // one of the symbol's occurrences but not always its declaration.
        ("textDocument/prepareRename", Expected::Target(target)) => target
            .occurrences
            .iter()
            .any(|o| check::rename_range_matches(answer, o.range)),
        (
            "textDocument/signatureHelp",
            Expected::Signature {
                name,
                active_parameter,
            },
        ) => {
            check::signature_names(answer, name)
                && check::active_parameter_is(answer, *active_parameter)
        }
        ("textDocument/implementation", Expected::Implementors(classes)) => {
            check::locations_contain(answer, classes).passed
        }
        ("callHierarchy/incomingCalls", Expected::Callers(calls)) => {
            check::incoming_calls_contain(answer, calls).passed
        }
        ("typeHierarchy/supertypes", Expected::Supertypes(names)) => {
            check::supertypes_contain(answer, names).passed
        }
        // The site's expectation says nothing about this request, so its
        // scenario judges the answer by another rule (REQ-3943).
        _ => false,
    }
}

/// The outcome of `response` under `check`, timed from `start`, an instant
/// before its request such as an edit's, to its first byte.
pub fn judge_from(
    response: anyhow::Result<Response>,
    start: Instant,
    check: impl FnOnce(&Value) -> bool,
) -> (Outcome, Option<f64>) {
    let first = response.as_ref().ok().map(|r| r.first);
    let (outcome, took) = judge(response, false, check);
    (outcome, took.and(first.map(|first| seconds(first, start))))
}
