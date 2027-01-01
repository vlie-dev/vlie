// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::Instant;
use serde_json::Value;
use vlie_bench_harness::judge::{failure, judge_from, satisfies};
use vlie_bench_harness::facts::{check, positions::Expected};
use vlie_bench_harness::lsp_client::{Response, WaitError};
use vlie_bench_harness::outcome::Outcome;
use vlie_test_support as _;

use std::time::Duration;

use serde_json::json;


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
    use vlie_bench_harness::facts::positions::{Location, Target};
    use vlie_bench_harness::facts::schema::Span;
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
    use vlie_bench_harness::facts::positions::Target;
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
