// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_bench_harness::facts::positions::{Expected, Location, Target};
use vlie_bench_harness::facts::schema::Span;
use vlie_bench_harness::judge::{failed, judge, judge_from, satisfies, seconds};
use vlie_bench_harness::lsp_client::{Response, WaitError};
use vlie_bench_harness::outcome::Outcome;

/// An answer whose first byte took 3 ms and last byte 8 ms.
fn answered(result: Result<Value, Value>) -> (Instant, Response) {
    let sent = Instant::now();
    let response = Response {
        result,
        sent,
        first: sent + Duration::from_millis(3),
        last: sent + Duration::from_millis(8),
    };
    (sent, response)
}

#[test]
fn only_an_answer_the_check_accepts_is_timed() {
    for (name, result, accept, to_last_byte, expected) in [
        (
            "first byte",
            Ok(json!(1)),
            true,
            false,
            (Outcome::Passed, Some(0.003)),
        ),
        (
            "last byte",
            Ok(json!(1)),
            true,
            true,
            (Outcome::Passed, Some(0.008)),
        ),
        (
            "rejected",
            Ok(json!(1)),
            false,
            false,
            (Outcome::Failed, None),
        ),
        (
            "error reply",
            Err(json!({})),
            true,
            false,
            (Outcome::Error, None),
        ),
    ] {
        let (_, response) = answered(result);
        let got = judge(Ok(response), to_last_byte, |_| accept);
        assert_eq!(got, expected, "case: {name}");
    }
}

#[test]
fn a_request_without_a_response_is_not_checked_or_timed() {
    let lost = || Err(WaitError::Timeout.into());
    let unchecked = |_: &Value| panic!("there is no answer to check");
    assert_eq!(judge(lost(), false, unchecked), (Outcome::Timeout, None));
    assert_eq!(failed(&WaitError::Exited.into()), (Outcome::Crashed, None));
}

#[test]
fn a_figure_from_a_start_is_absent_unless_the_answer_passed() {
    let (sent, response) = answered(Ok(Value::Null));
    assert_eq!(
        judge_from(Ok(response), sent, |_| false),
        (Outcome::Failed, None)
    );
}

#[test]
fn seconds_never_run_backwards() {
    let start = Instant::now();
    let end = start + Duration::from_millis(1500);
    assert_eq!(seconds(end, start), 1.5);
    assert_eq!(seconds(start, end), 0.0);
}

const FILE: &str = "/nowhere/A.java";
const OTHER: &str = "/nowhere/B.java";

fn at(file: &str, line: u32) -> Location {
    Location {
        file: PathBuf::from(file),
        range: Span(line, 4, line, 5),
    }
}

fn range(line: u32) -> Value {
    json!({"start": {"line": line, "character": 4}, "end": {"line": line, "character": 5}})
}

fn location(file: &str, line: u32) -> Value {
    json!({"uri": format!("file://{file}"), "range": range(line)})
}

fn target(location: Option<Location>, occurrences: Vec<Location>) -> Expected {
    Expected::Target(Target {
        name: "run".into(),
        location,
        class_name: None,
        type_text: Some("java.util.List<Integer>".into()),
        occurrences,
    })
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

/// Each request with an answer that satisfies the expectation and the nearest
/// one that doesn't.
#[test]
fn each_request_is_judged_by_its_own_rule() {
    let declared = || target(Some(at(FILE, 1)), vec![at(FILE, 1), at(OTHER, 2)]);
    let call =
        |line| json!([{"from": {"uri": format!("file://{FILE}")}, "fromRanges": [range(line)]}]);
    let items =
        |labels: &[&str]| Value::Array(labels.iter().map(|l| json!({"label": l})).collect());
    let symbols = |names: &[&str]| Value::Array(names.iter().map(|n| json!({"name": n})).collect());
    let signature = |active: u32| json!({"signatures": [{"label": "run(int a, int b)"}], "activeParameter": active});
    let cases: Vec<(&str, Expected, Value, Value)> = vec![
        (
            "textDocument/completion",
            Expected::Labels(names(&["a", "b"])),
            items(&["a", "b"]),
            items(&["a"]),
        ),
        (
            "textDocument/documentSymbol",
            Expected::Symbols(names(&["A", "run"])),
            symbols(&["A", "run"]),
            symbols(&["A"]),
        ),
        (
            "workspace/symbol",
            Expected::Symbols(names(&["A"])),
            symbols(&["A"]),
            symbols(&["B"]),
        ),
        (
            "workspace/symbol",
            declared(),
            symbols(&["run"]),
            symbols(&["ran"]),
        ),
        (
            "textDocument/definition",
            declared(),
            location(FILE, 1),
            location(FILE, 2),
        ),
        (
            "textDocument/declaration",
            declared(),
            location(FILE, 1),
            location(OTHER, 1),
        ),
        // The declaration itself needn't be listed among the references.
        (
            "textDocument/references",
            declared(),
            json!([location(OTHER, 2)]),
            json!([location(FILE, 1)]),
        ),
        (
            "textDocument/signatureHelp",
            Expected::Signature {
                name: "run".into(),
                active_parameter: 1,
            },
            signature(1),
            signature(0),
        ),
        (
            "textDocument/signatureHelp",
            Expected::Signature {
                name: "run".into(),
                active_parameter: 0,
            },
            signature(0),
            json!({"signatures": [{"label": "walk(int a)"}], "activeParameter": 0}),
        ),
        (
            "textDocument/implementation",
            Expected::Implementors(vec![at(FILE, 1), at(OTHER, 2)]),
            json!([location(FILE, 1), location(OTHER, 2)]),
            json!([location(FILE, 1)]),
        ),
        (
            "callHierarchy/incomingCalls",
            Expected::Callers(vec![at(FILE, 3)]),
            call(3),
            call(4),
        ),
        (
            "typeHierarchy/supertypes",
            Expected::Supertypes(names(&["p.Shape"])),
            symbols(&["Shape"]),
            symbols(&["Object"]),
        ),
    ];
    for (method, expected, right, wrong) in cases {
        assert!(satisfies(method, &expected, &right), "{method}: {right}");
        assert!(!satisfies(method, &expected, &wrong), "{method}: {wrong}");
    }
}

#[test]
fn a_definition_of_a_symbol_the_project_does_not_declare_never_passes() {
    let expected = target(None, vec![at(FILE, 1)]);
    let answer = location(FILE, 1);
    assert!(!satisfies("textDocument/definition", &expected, &answer));
}

/// Highlights are of one file: the declaring one, else that of the first
/// occurrence, and none at all can't pass.
#[test]
fn highlights_are_those_of_the_symbols_own_file() {
    let highlights = json!([{"range": range(2)}]);
    let method = "textDocument/documentHighlight";
    for (name, expected, passes) in [
        (
            "declaring file",
            target(Some(at(OTHER, 2)), vec![at(FILE, 7), at(OTHER, 2)]),
            true,
        ),
        (
            "first occurrence's file",
            target(None, vec![at(OTHER, 2), at(FILE, 7)]),
            true,
        ),
        (
            "the other file's occurrence",
            target(None, vec![at(FILE, 7), at(OTHER, 2)]),
            false,
        ),
        ("no occurrence", target(None, Vec::new()), false),
    ] {
        let got = satisfies(method, &expected, &highlights);
        assert_eq!(got, passes, "case: {name}");
    }
}

#[test]
fn an_expectation_of_another_kind_decides_nothing() {
    let answer = json!([{"name": "A"}]);
    let expected = Expected::Symbols(names(&["A"]));
    assert!(satisfies("textDocument/documentSymbol", &expected, &answer));
    for method in ["textDocument/completion", "textDocument/hover", "unknown"] {
        assert!(!satisfies(method, &expected, &answer), "{method}");
    }
}
