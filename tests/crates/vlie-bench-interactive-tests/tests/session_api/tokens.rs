// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic-token sampling sequence and the computation time it reads.

use anyhow::Result;
use serde_json::{Value, json};
use vlie_bench_harness::lsp_client::SERVER_CANCELLED;
use vlie_bench_interactive::lsp::file_uri;
use vlie_bench_interactive::lsp::tokens::{
    COMPUTE_COLD, ROWS, Samples, computation, nearest, sample,
};

use super::scripted::{HANG_UP, Log, client, response};

/// How the scripted server departs from a good one.
#[derive(Copy, Clone, Debug)]
enum Fault {
    None,
    /// The first diagnostics are cancelled for a newer revision.
    Cancelled,
    /// An error reply to this method.
    Error(&'static str),
    /// This result for this method.
    Answer(&'static str, &'static str),
    /// No line says what a full answer's computation took.
    Unlogged,
}

const FULL: &str = "textDocument/semanticTokens/full";
const DELTA: &str = "textDocument/semanticTokens/full/delta";
const RANGE: &str = "textDocument/semanticTokens/range";

fn note(message: &str) -> Value {
    json!({"jsonrpc": "2.0", "method": "$/logTrace", "params": {"message": message}})
}

/// A script that answers each request with a new result id, and logs 1,500 us
/// for each full answer.
fn script(fault: Fault) -> impl FnMut(&Value) -> Vec<Value> + Send {
    let mut answered = 0;
    let mut cancels = matches!(fault, Fault::Cancelled);
    move |message: &Value| {
        if message.get("id").is_none() {
            return Vec::new();
        }
        let method = message["method"].as_str().unwrap_or_default();
        answered += 1;
        let id = answered.to_string();
        let mut answer = if method == DELTA {
            Ok(json!({"resultId": id, "edits": []}))
        } else {
            Ok(json!({"resultId": id, "data": [0, 0, 1, 0, 0]}))
        };
        match fault {
            Fault::Cancelled if method == "textDocument/diagnostic" && cancels => {
                cancels = false;
                answer = Err(json!({"code": SERVER_CANCELLED, "message": "newer"}));
            }
            Fault::Error(failing) if failing == method => {
                answer = Err(json!({"code": -32603, "message": "failed"}));
            }
            Fault::Answer(failing, result) if failing == method => {
                answer = Ok(serde_json::from_str(result).unwrap());
            }
            _ => {}
        }
        let mut sent = vec![response(message, answer)];
        if method == FULL {
            sent.push(if matches!(fault, Fault::Unlogged) {
                HANG_UP
            } else {
                note(&format!("DEBUG semantic tokens {id} computed in 1500 us"))
            });
        }
        sent
    }
}

/// Sample a 200-line file of `language` that the server holds open under
/// another name unless `open`.
fn run(
    language: &str,
    fault: Fault,
    rounds: usize,
    open: bool,
    checks_only: bool,
) -> (Result<Samples>, Log) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(format!("Tokens.{language}"));
    std::fs::write(&file, "//\n".repeat(200)).unwrap();
    let (mut client, log) = client(script(fault));
    let uri = file_uri(&file);
    if open {
        client.open(&uri, "java", "").unwrap();
    }
    let opened = if open { uri.as_str() } else { "" };
    let samples = sample(&mut client, &file, opened, rounds, checks_only);
    (samples, log)
}

/// A round is three one-space edits, each followed by its diagnostics, with
/// cold then warm full, delta and range requests, and each delta names the
/// answer before it.
#[test]
fn a_round_edits_waits_for_diagnostics_and_chains_result_ids() {
    for (language, id) in [("java", "java"), ("kt", "kotlin")] {
        let (samples, log) = run(language, Fault::None, 2, false, false);
        let samples = samples.unwrap();
        let rows: Vec<&str> = samples.iter().map(|s| s.0).collect();
        let round: Vec<&str> = ROWS.iter().map(|r| r.0).collect();
        assert_eq!(rows, [round.clone(), round].concat());
        for &(row, took) in &samples {
            if row == COMPUTE_COLD {
                assert_eq!(took, 0.0015);
            }
        }

        let messages = log.messages();
        assert_eq!(messages[0]["params"]["textDocument"]["languageId"], id);
        let edit = ["didChange", "diagnostic"];
        let one = [
            &edit[..],
            &["semanticTokens/full", "semanticTokens/full"],
            &edit,
            &["semanticTokens/full/delta", "semanticTokens/full/delta"],
            &edit,
            &["semanticTokens/range", "semanticTokens/range"],
        ]
        .concat();
        let expected = [vec!["didOpen"], one.clone(), one, vec!["didClose"]].concat();
        assert_eq!(log.methods(), expected);

        // Line 100 is the middle; an even count of edits needs no restore.
        let typed: Vec<(Value, Value)> = log
            .params("textDocument/didChange")
            .iter()
            .map(|params| {
                let change = &params["contentChanges"][0];
                (
                    change["range"]["start"]["line"].clone(),
                    change["text"].clone(),
                )
            })
            .collect();
        let line = json!(100);
        let expected: Vec<(Value, Value)> = [" ", "", " ", "", " ", ""]
            .iter()
            .map(|text| (line.clone(), json!(text)))
            .collect();
        assert_eq!(typed, expected);

        // The server numbers its answers, one per request.
        let previous: Vec<Value> = log
            .params(DELTA)
            .iter()
            .map(|params| params["previousResultId"].clone())
            .collect();
        // A round is requests 1 to 9: diagnostics 1, full 2 and 3,
        // diagnostics 4, deltas 5 and 6, diagnostics 7, ranges 8 and 9.
        assert_eq!(previous, ["3", "5", "12", "14"]);

        let starts: Vec<Value> = log
            .params(RANGE)
            .iter()
            .map(|params| params["range"].clone())
            .collect();
        let lines = |start, end| {
            json!({"start": {"line": start, "character": 0},
                "end": {"line": end, "character": 0}})
        };
        let spread = [lines(0, 100), lines(0, 100), lines(50, 150), lines(50, 150)];
        assert_eq!(starts, spread);
    }
}

/// An odd count of edits leaves a space, which one more edit deletes. A file
/// the session has open stays open.
#[test]
fn an_open_file_is_restored_and_left_open() {
    for (rounds, edits) in [(0, 0), (1, 4), (2, 6)] {
        let (samples, log) = run("java", Fault::None, rounds, true, false);
        assert_eq!(samples.unwrap().len(), rounds * ROWS.len());
        let changes = log.params("textDocument/didChange");
        assert_eq!(changes.len(), edits, "{rounds} rounds");
        if let Some(last) = changes.last() {
            assert_eq!(last["contentChanges"][0]["text"], "", "{rounds} rounds");
        }
        assert_eq!(log.params("textDocument/didOpen").len(), 1, "{rounds}");
        assert!(log.params("textDocument/didClose").is_empty(), "{rounds}");
    }
}

/// A correctness run keeps a zero for every row and reads no logged time.
#[test]
fn a_checks_only_round_times_nothing() {
    for fault in [
        Fault::None,
        Fault::Answer(FULL, r#"{"resultId": "1", "data": [1]}"#),
    ] {
        let (samples, _log) = run("java", fault, 1, false, true);
        let samples = samples.unwrap();
        assert_eq!(samples.len(), ROWS.len(), "{fault:?}");
        assert!(samples.iter().all(|&(_, took)| took == 0.0), "{samples:?}");
    }
}

#[test]
fn a_cancelled_pull_is_sent_again() {
    let (samples, log) = run("java", Fault::Cancelled, 1, false, false);
    assert_eq!(samples.unwrap().len(), ROWS.len());
    assert_eq!(
        log.methods()[1..5],
        [
            "didChange",
            "diagnostic",
            "diagnostic",
            "semanticTokens/full"
        ]
    );
}

/// An error or a malformed answer fails the session: it is no sample.
#[test]
fn a_bad_answer_fails_the_sampling() {
    for (fault, message) in [
        (Fault::Unlogged, "no computation time"),
        (Fault::Error("textDocument/diagnostic"), "failed"),
        (Fault::Error(FULL), "answered with an error"),
        (Fault::Error(DELTA), "answered with an error"),
        (Fault::Error(RANGE), "answered with an error"),
        (
            Fault::Answer(FULL, r#"{"resultId": "1", "data": []}"#),
            "no semantic tokens for",
        ),
        (
            Fault::Answer(FULL, r#"{"resultId": "1"}"#),
            "no semantic tokens for",
        ),
        (
            Fault::Answer(FULL, r#"{"data": [0, 0, 1, 0, 0]}"#),
            "without a result id",
        ),
        (
            Fault::Answer(DELTA, r#"{"resultId": "1"}"#),
            "no semantic tokens delta",
        ),
        (
            Fault::Answer(DELTA, r#"{"resultId": 1, "edits": []}"#),
            "without a result id",
        ),
        (Fault::Answer(RANGE, "null"), "no semantic tokens range"),
    ] {
        let error = run("java", fault, 1, false, false).0.unwrap_err();
        let error = format!("{error:#}");
        assert!(error.contains(message), "{fault:?}: {error}");
    }
}

/// The computation time is the one logged for the asked answer, in
/// microseconds, whatever else the server logs.
#[test]
fn a_computation_time_is_read_from_the_answers_own_line() {
    for (logged, seconds) in [
        (
            vec![
                "semantic tokens 8 computed in 9 us",
                "semantic tokens 7 computed in soon us",
                "DEBUG semantic tokens 7 computed in 1500 us",
            ],
            Some(0.0015),
        ),
        (
            vec!["semantic tokens 7 computed in 5000000000 us"],
            Some(5000.0),
        ),
        (vec!["semantic tokens 7 computed in 1500 ms"], None),
        (vec!["semantic tokens 77 computed in 1500 us"], None),
        (vec![], None),
    ] {
        let lines = logged.clone();
        let (mut client, _log) = client(move |_| {
            let mut sent: Vec<Value> = lines.iter().map(|line| note(line)).collect();
            sent.push(HANG_UP);
            sent
        });
        client.notify("ask", json!({})).unwrap();
        let took = computation(&mut client, "file:///A.java", "7").ok();
        assert_eq!(took, seconds, "{logged:?}");
    }
}

/// Semantic tokens are measured on the file nearest 1,000 lines, at most 100
/// lines off, ties broken by path.
#[test]
fn a_tokens_file_is_the_one_nearest_a_thousand_lines() {
    for (files, picked) in [
        (&[(899, "Short"), (1_101, "Long")][..], None),
        (&[(900, "Low")], Some("Low")),
        (&[(1_100, "High")], Some("High")),
        (&[(940, "A"), (1_040, "Near"), (3_000, "Z")], Some("Near")),
        (&[(990, "B"), (1_010, "A")], Some("A")),
        (&[(1_000, "C"), (1_000, "B")], Some("B")),
        (&[], None),
    ] {
        let sources: Vec<_> = files
            .iter()
            .map(|&(lines, name)| (lines, std::path::PathBuf::from(name)))
            .collect();
        assert_eq!(
            nearest(&sources),
            picked.map(std::path::Path::new),
            "{files:?}"
        );
    }
}
