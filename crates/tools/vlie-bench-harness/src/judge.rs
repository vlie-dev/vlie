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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;

    /// A figure that starts before its request runs to the answer's first
    /// byte, whatever the check of a large answer takes after it (REQ-3930).
    #[test]
    fn a_figure_from_an_edit_ends_at_the_answers_first_byte() {
        let edited = Instant::now();
        let at = |ms| edited + Duration::from_millis(ms);
        let response = Response {
            result: Ok(json!([])),
            sent: at(2),
            first: at(5),
            last: at(9),
        };
        let slow = |_: &Value| {
            std::thread::sleep(Duration::from_millis(20));
            true
        };
        assert_eq!(
            judge_from(Ok(response), edited, slow),
            (Outcome::Passed, Some(0.005))
        );
        let gone = judge_from(Err(WaitError::Exited.into()), edited, |_| true);
        assert_eq!(gone, (Outcome::Crashed, None));
    }

    #[test]
    fn a_completion_passes_only_with_the_expected_label() {
        let expected = Expected::Label("size".to_string());
        let answer = json!([{"label": "size()"}, {"label": "isEmpty"}]);
        assert!(satisfies("textDocument/completion", &expected, &answer));
        let wrong = json!([{"label": "isEmpty"}]);
        assert!(!satisfies("textDocument/completion", &expected, &wrong));
    }

    /// REQ-3992: a scenario that asks once, such as E9 at a documentation
    /// tag, fails a cut-short list of 100 names without its label; only E1,
    /// whose list the client asks for again as the person types on, takes
    /// the list as covering the member.
    #[test]
    fn a_cut_short_list_excuses_only_a_member_asked_for_again() {
        let items: Vec<Value> = (0..100)
            .map(|i| json!({"label": format!("name{i}")}))
            .collect();
        let cut = json!({"isIncomplete": true, "items": items});
        let tag = Expected::Label("param".to_string());
        let keywords = Expected::Labels(vec!["if".to_string(), "return".to_string()]);
        assert!(!satisfies("textDocument/completion", &tag, &cut));
        assert!(!satisfies("textDocument/completion", &keywords, &cut));
        assert!(check::completion_covers(&cut, "isNotNull"));
    }

    #[test]
    fn an_empty_expectation_fails_a_non_empty_list() {
        assert!(satisfies(
            "textDocument/completion",
            &Expected::Empty,
            &json!([])
        ));
        assert!(!satisfies(
            "textDocument/completion",
            &Expected::Empty,
            &json!([{"label": "x"}])
        ));
    }

    /// The answers Vlie gave on jackson-databind: highlights without a URI,
    /// and a rename prepared at a use rather than at the declaration.
    #[test]
    fn highlights_and_a_prepared_rename_pass_without_a_uri_or_the_declaration() {
        use crate::facts::positions::{Location, Target};
        use crate::facts::schema::Span;
        let file = std::path::PathBuf::from("/p/A.java");
        let at = |line, start, end| Location {
            file: file.clone(),
            range: Span(line, start, line, end),
        };
        let expected = Expected::Target(Target {
            name: "t".to_string(),
            location: Some(at(75, 38, 39)),
            class_name: None,
            type_text: None,
            occurrences: vec![at(75, 38, 39), at(76, 20, 21)],
        });
        let highlights = json!([
            {"kind": 1, "range": {"start": {"line": 75, "character": 38}, "end": {"line": 75, "character": 39}}},
            {"kind": 1, "range": {"start": {"line": 76, "character": 20}, "end": {"line": 76, "character": 21}}}
        ]);
        assert!(satisfies(
            "textDocument/documentHighlight",
            &expected,
            &highlights
        ));
        let one = json!([highlights[0].clone()]);
        assert!(!satisfies(
            "textDocument/documentHighlight",
            &expected,
            &one
        ));
        let prepared = json!({"placeholder": "t", "range": {"start": {"line": 76, "character": 20}, "end": {"line": 76, "character": 21}}});
        assert!(satisfies(
            "textDocument/prepareRename",
            &expected,
            &prepared
        ));
        let elsewhere = json!({"range": {"start": {"line": 9, "character": 0}, "end": {"line": 9, "character": 1}}});
        assert!(!satisfies(
            "textDocument/prepareRename",
            &expected,
            &elsewhere
        ));
    }

    /// A hover passes on what the facts know of the symbol: its type, or its
    /// name where javac gave no type, and never on no answer at all.
    #[test]
    fn a_hover_with_no_known_type_still_has_to_name_the_symbol() {
        use crate::facts::positions::Target;
        let expected = Expected::Target(Target {
            name: "Widget".to_string(),
            location: None,
            class_name: None,
            type_text: None,
            occurrences: Vec::new(),
        });
        let hover = |text: &str| json!({"contents": {"kind": "markdown", "value": text}});
        let method = "textDocument/hover";
        assert!(satisfies(method, &expected, &hover("class Widget")));
        assert!(!satisfies(method, &expected, &hover("class Gadget")));
        assert!(!satisfies(method, &expected, &Value::Null));
    }

    /// REQ-3943: a request the expectation says nothing about has no passing
    /// answer, so a scenario can't time one it didn't check.
    #[test]
    fn an_answer_no_expectation_decides_does_not_pass() {
        let expected = Expected::Empty;
        for answer in [json!([]), json!([{"startLine": 1, "endLine": 2}])] {
            assert!(!satisfies("textDocument/foldingRange", &expected, &answer));
        }
    }

    #[test]
    fn a_wait_error_maps_to_its_outcome() {
        let timeout: anyhow::Error = WaitError::Timeout.into();
        let exited: anyhow::Error = WaitError::Exited.into();
        assert_eq!(failure(&timeout), Outcome::Timeout);
        assert_eq!(failure(&exited), Outcome::Crashed);
        assert_eq!(failure(&WaitError::Malformed.into()), Outcome::Error);
        assert_eq!(failure(&anyhow::anyhow!("other")), Outcome::Error);
    }
}
