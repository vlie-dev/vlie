// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_bench_harness::{
    facts::{
        positions::{Expected, Site},
        schema::Pos,
    },
    lsp_client::Response,
    outcome::Outcome,
    servers::LaunchContext,
};
use vlie_bench_servers::servers::catalog;
use vlie_bench_servers::servers::scenarios::stress::concurrency::{
    IN_FLIGHT, OLDER_GRACE, answered_older_text, before_indexed, collect_older_responses,
    early_requests, five_in_flight, identifier_end, interleave, record_storm, storm_calls,
    uncancelled,
};
use vlie_bench_servers_tests::{Fixture, Outcomes};

use crate::peer::*;

#[test]
fn an_identifier_ends_at_its_last_identifier_character() {
    let text = "a.\n  list.size();\n$x_1\u{e9}=";
    for (at, end) in [
        (Pos(1, 7), Pos(1, 11)),
        (Pos(1, 11), Pos(1, 11)),
        (Pos(2, 0), Pos(2, 5)),
        (Pos(9, 0), Pos(2, 6)),
    ] {
        assert_eq!(identifier_end(text, at), end, "{at:?}");
    }
}

fn list(labels: &[&str]) -> Value {
    let items: Vec<Value> = labels.iter().map(|l| json!({"label": l})).collect();
    json!({"isIncomplete": false, "items": items})
}

/// REQ-3946: an older completion is `stale` only when its items belong to a
/// text older than the one current when it was sent, never for arriving
/// after the newest.
#[test]
fn a_completion_is_stale_only_when_its_items_predate_its_request() {
    let newest = list(&["getName", "getNumber"]);
    let unfiltered = list(&["equals", "getName", "hashCode"]);
    let filtered_by_filter_text = json!([{"label": "x(y)", "filterText": "getNx"}]);
    for (answer, sent, newest, newest_typed, stale) in [
        // Sent after `ge` was typed, answered from the text with only `g`.
        (list(&["getName", "gzip"]), "ge", &newest, "getN", true),
        // Answered from the text it was sent for, or a newer one.
        (list(&["getName", "getAge"]), "ge", &newest, "getN", false),
        (newest.clone(), "ge", &newest, "getN", false),
        // Letters match in order, whatever their case.
        (list(&["GetEverything"]), "ge", &newest, "getN", false),
        (list(&["eg"]), "ge", &newest, "getN", true),
        // A server that lists every member whatever was typed shows nothing.
        (unfiltered.clone(), "ge", &unfiltered, "getN", false),
        // An empty newest answer or nothing typed gives no sign either.
        (list(&["gzip"]), "ge", &list(&[]), "getN", false),
        (list(&["gzip"]), "ge", &newest, "", false),
        // The filter text is what a client filters by.
        (
            list(&["gzip"]),
            "ge",
            &filtered_by_filter_text,
            "getN",
            true,
        ),
        (Value::Null, "ge", &newest, "getN", false),
    ] {
        assert_eq!(
            answered_older_text(&answer, sent, newest, newest_typed),
            stale,
            "{answer} sent {sent:?}"
        );
    }
}

/// A cancelled request may be answered with an error; one that failed on
/// its own before the cancel has no time.
#[test]
fn an_answer_before_the_cancel_is_timed_only_when_it_is_a_result() {
    let now = Instant::now();
    let response = |result| Response {
        result,
        sent: now,
        first: now + Duration::from_millis(3),
        last: now + Duration::from_millis(9),
    };
    assert_eq!(
        uncancelled(&response(Err(json!({"code": -32603})))),
        (Outcome::Error, None)
    );
    assert_eq!(
        uncancelled(&response(Ok(json!([])))),
        (Outcome::Passed, Some(0.003))
    );
}

/// The older completions a server dropped share one wait after the newest,
/// so four of them don't take four.
#[test]
fn the_older_completions_share_one_wait() {
    let now = std::cell::Cell::new(Instant::now());
    let mut waits = Vec::new();
    let older = collect_older_responses(
        &[1, 2, 3],
        || now.get(),
        |id, remaining| {
            waits.push((id, remaining));
            now.set(now.get() + remaining);
            None::<Response>
        },
    );
    assert!(older.is_empty());
    assert_eq!(
        waits,
        [(1, OLDER_GRACE), (2, Duration::ZERO), (3, Duration::ZERO)]
    );
    // What is answered keeps its place among the older ones.
    let start = Instant::now();
    let answered = collect_older_responses(&[7, 8, 9], || start, |id, _| (id != 8).then_some(id));
    assert_eq!(answered, [(0, 7), (2, 9)]);
}

const CALL: &str = "class A {\n    int n = b.getName();\n}\n";

fn completion_site(fixture: &Fixture) -> Site {
    Site {
        file: fixture.dir.path().join("A.java"),
        position: Pos(1, 14),
        expected: Expected::Label("getName".to_string()),
    }
}

/// REQ-3946: the member is cleared and typed again with a completion after
/// each edit, each cancelling the one before.
#[test]
fn five_completions_are_typed_and_the_newest_is_judged() {
    let fixture = Fixture::new(&[("A.java", CALL)], &[]);
    let (mut session, seen) = scripted(&fixture, json!({"textDocumentSync": 2}), |m| {
        Some(match m["method"].as_str() {
            Some("textDocument/completion") => vec![ok(m, json!([{"label": "getName"}]))],
            _ => Vec::new(),
        })
    });
    let spec = catalog::find("M2").unwrap();
    five_in_flight(&mut session, spec, &completion_site(&fixture), "getName", 1);
    assert_eq!(session.outcomes("M2"), [Outcome::Passed]);
    let columns: Vec<u64> = seen
        .of(&mut session, "textDocument/completion")
        .iter()
        .map(|m| m["params"]["position"]["character"].as_u64().unwrap())
        .collect();
    assert_eq!(columns, [14, 15, 16, 17, 18]);
    let cancels = seen.of(&mut session, "$/cancelRequest");
    assert_eq!(cancels.len(), IN_FLIGHT - 1);
    let edits = seen.of(&mut session, "textDocument/didChange");
    // The clear, four characters and the restore.
    assert_eq!(edits.len(), 6);
    assert_eq!(
        edits[0]["params"]["contentChanges"][0],
        json!({"range": {"start": {"line": 1, "character": 14},
            "end": {"line": 1, "character": 21}}, "text": ""})
    );
    assert_eq!(edits[1]["params"]["contentChanges"][0]["text"], "g");
    assert_eq!(edits[5]["params"]["contentChanges"][0]["text"], CALL);
}

#[test]
fn an_older_answer_from_an_older_text_adds_a_stale_outcome() {
    let fixture = Fixture::new(&[("A.java", CALL)], &[]);
    let mut asked = 0;
    let (mut session, _) = scripted(&fixture, json!({"textDocumentSync": 1}), move |m| {
        Some(match m["method"].as_str() {
            Some("textDocument/completion") => {
                asked += 1;
                // The third was sent after `ge`.
                let label = if asked == 3 { "gzip" } else { "getName" };
                vec![ok(m, json!([{"label": label}]))]
            }
            _ => Vec::new(),
        })
    });
    let spec = catalog::find("M2").unwrap();
    five_in_flight(&mut session, spec, &completion_site(&fixture), "getName", 1);
    assert_eq!(session.outcomes("M2"), [Outcome::Passed, Outcome::Stale]);
    assert_eq!(session.results()[0].outcomes.0[&Outcome::Stale], 1);
}

#[test]
fn a_file_that_cannot_be_read_is_an_error_of_the_completions() {
    let fixture = Fixture::new(&[], &[]);
    let (mut session, _) = scripted(&fixture, json!({}), |_| Some(Vec::new()));
    let spec = catalog::find("M2").unwrap();
    five_in_flight(&mut session, spec, &completion_site(&fixture), "getName", 1);
    assert_eq!(session.outcomes("M2"), [Outcome::Error]);
}

#[test]
fn interleaving_takes_one_of_each_list_in_turn() {
    assert_eq!(
        interleave(vec![vec![1, 2, 3], vec![10], vec![], vec![20, 21]]),
        vec![1, 10, 20, 2, 21, 3]
    );
    assert!(interleave::<u32>(Vec::new()).is_empty());
}

/// A class the server doesn't offer is recorded and left out of the storm.
#[test]
fn the_storm_holds_only_the_request_classes_the_server_offers() {
    let facts = [select("A.java", 1, 14, "getName")];
    let fixture = Fixture::new(&[("A.java", CALL)], &facts);
    let offered = json!({"completionProvider": {}, "foldingRangeProvider": true});
    let (mut session, _) = scripted(&fixture, offered, |_| Some(Vec::new()));
    let calls = storm_calls(&mut session, catalog::find("M4").unwrap(), 1);
    let methods: Vec<&str> = calls.iter().map(|c| c.method()).collect();
    assert_eq!(
        methods,
        ["textDocument/completion", "textDocument/foldingRange"]
    );
    assert_eq!(
        calls[0].params()["position"],
        json!({"line": 1, "character": 14})
    );
    assert!(calls[1].params().get("position").is_none());
    let mut refused: Vec<&str> = session
        .results()
        .iter()
        .map(|r| r.figure.as_str())
        .collect();
    refused.sort_unstable();
    assert_eq!(
        refused,
        [
            "textDocument/definition",
            "textDocument/documentHighlight",
            "textDocument/hover"
        ]
    );
}

/// REQ-3943: a fold that no construct of the file starts isn't an answer to
/// time, and the folds of its bodies are.
#[test]
fn the_storm_judges_folding_ranges_by_the_file_s_folds() {
    let block = json!({"k": "block", "file": "A.java", "kind": "type",
        "range": [0, 8, 3, 1], "head": [0, 0]});
    for (start, outcome) in [(0, Outcome::Passed), (1, Outcome::Failed)] {
        let fixture = Fixture::new(
            &[("A.java", "class A {\n\n\n}\n")],
            std::slice::from_ref(&block),
        );
        let answer = json!([{"startLine": start, "endLine": 2}]);
        let (mut session, _) =
            scripted(&fixture, json!({"foldingRangeProvider": true}), move |m| {
                Some(match m["method"].as_str() {
                    Some("textDocument/foldingRange") => vec![ok(m, answer.clone())],
                    _ => Vec::new(),
                })
            });
        let spec = catalog::find("M4").unwrap();
        let calls = storm_calls(&mut session, spec, 1);
        let call = calls.first().unwrap();
        let answer = session.request(call.method(), call.params().clone());
        record_storm(&mut session, spec, call, answer);
        let recorded = session
            .results()
            .iter()
            .find(|r| r.figure == "textDocument/foldingRange")
            .unwrap();
        assert_eq!(recorded.outcomes.0.keys().collect::<Vec<_>>(), [&outcome]);
    }
}

#[test]
fn early_requests_are_judged_against_the_member_and_the_file() {
    let fixture = Fixture::new(&[("A.java", CALL)], &[]);
    let file = Site {
        file: fixture.dir.path().join("A.java"),
        position: Pos(0, 0),
        expected: Expected::Symbols(vec!["A".to_string()]),
    };
    let offered = json!({"documentSymbolProvider": true, "completionProvider": {}});
    let (mut session, _) = scripted(&fixture, offered, |m| {
        Some(match m["method"].as_str() {
            Some("textDocument/documentSymbol") => vec![ok(m, json!([{"name": "A"}]))],
            Some("textDocument/completion") => vec![ok(m, json!([]))],
            _ => Vec::new(),
        })
    });
    let (symbols, completion) = early_requests(&mut session, &completion_site(&fixture), &file);
    assert_eq!(symbols.0, Outcome::Passed);
    assert_eq!(completion, (Outcome::Failed, None));
}

/// REQ-3944: a server that exits before it registers a request didn't
/// decline to offer it.
#[test]
fn a_crash_before_a_registration_is_a_crash_of_the_early_requests() {
    let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
    let site = |expected| Site {
        file: fixture.dir.path().join("A.java"),
        position: Pos(0, 0),
        expected,
    };
    let member = site(Expected::Label("x".to_string()));
    let file = site(Expected::Symbols(vec!["A".to_string()]));
    let mut dead = fixture.dead_session(json!({}));
    let crashed = (Outcome::Crashed, None);
    assert_eq!(
        early_requests(&mut dead, &member, &file),
        (crashed, crashed)
    );
    let mut broken = fixture.broken_session();
    let error = (Outcome::Error, None);
    assert_eq!(early_requests(&mut broken, &member, &file), (error, error));
}

/// REQ-4012: M3 runs in a session of its own, where nothing else gives it a
/// row when the project has no member select to complete at.
#[test]
fn a_project_without_an_early_site_gives_m3_no_site() {
    let fixture = Fixture::new(&[], &[]);
    let ctx = LaunchContext {
        install: fixture.dir.path().to_path_buf(),
        jdk: None,
        heap: String::new(),
        collector: String::new(),
        state: fixture.dir.path().to_path_buf(),
        project: fixture.dir.path().to_path_buf(),
        port: None,
    };
    let log = fixture.dir.path().join("run0-cold.log");
    let started = before_indexed(&fixture.desc, &ctx, &fixture.facts, &log);
    assert_eq!(started.err(), Some(Outcome::NoSite));
}
