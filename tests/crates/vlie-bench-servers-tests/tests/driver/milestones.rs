// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_bench_harness::{
    facts::positions::{Expected, Site},
    facts::schema::Pos,
    lsp_client::{Response, WaitError, file_uri},
    outcome::Outcome,
    servers::{Matcher, Milestone},
};
use vlie_bench_servers::servers::milestones::{PLANTED_LINE, passing, plant, poll_within, run};
use vlie_bench_servers::servers::session::Session;
use vlie_bench_servers_tests::{Fixture, Outcomes};

/// A limit a passing probe meets with room to spare, short enough that a
/// probe that never passes ends the test soon.
const LIMIT: Duration = Duration::from_millis(600);

fn error_at(line: u32) -> Value {
    json!({"severity": 1, "range": {
        "start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}}})
}

/// A project whose `A.java` calls `m` of the `B` that `B.java` declares.
fn project() -> Fixture {
    let decl = |kind: &str, name: &str, sym: &str, range: [u32; 4], top: bool| {
        json!({"k": "decl", "file": "B.java", "kind": kind, "name": name, "owner": "B",
            "sym": sym, "name_range": range, "range": range, "access": "public",
            "static": false, "top": top})
    };
    let call = json!({"k": "ref", "file": "A.java", "range": [1, 4, 1, 5], "name": "m",
        "sym": "B#m()", "target_kind": "method", "origin": "source",
        "target_file": "B.java", "qualified": false, "ctx": "other"});
    Fixture::new(
        &[
            ("A.java", "class A {\n    m();\n}\n"),
            ("B.java", "class B {\n    void m() {}\n}\n"),
        ],
        &[
            decl("class", "B", "B", [0, 6, 0, 7], true),
            decl("method", "m", "B#m()", [1, 9, 1, 10], false),
            call,
        ],
    )
}

fn first_file(fixture: &Fixture) -> Site {
    Site {
        file: fixture.dir.path().join("A.java"),
        position: Pos(0, 0),
        expected: Expected::Symbols(vec!["A".to_string()]),
    }
}

/// A fake server's answers to the probes of a server that knows `project`.
fn answer(b: &str, request: &Value) -> Value {
    match request["method"].as_str() {
        Some("textDocument/documentSymbol") => json!([{"name": "A"}]),
        Some("textDocument/definition") => json!({"uri": b, "range": {
            "start": {"line": 1, "character": 9}, "end": {"line": 1, "character": 10}}}),
        Some("textDocument/diagnostic") => json!({"items": [error_at(PLANTED_LINE)]}),
        Some("workspace/symbol") => json!([{"name": "B"}]),
        _ => Value::Null,
    }
}

fn reply(request: &Value, result: Value) -> Value {
    let mut reply = json!({"jsonrpc": "2.0", "id": request["id"]});
    reply["result"] = result;
    reply
}

fn answering(fixture: &Fixture, capabilities: Value) -> Session<'_> {
    let b = file_uri(&fixture.dir.path().join("B.java"));
    fixture.session(capabilities, move |request| Some(Ok(answer(&b, request))))
}

fn time_all(session: &mut Session<'_>, fixture: &Fixture, limit: Duration) {
    let first = first_file(fixture);
    let planted = plant(&first.file).unwrap();
    run(session, &first, &planted, limit);
}

/// REQ-3933: every milestone of the first opened file is timed, with the
/// figures of group A that the first syntax answer also gives.
#[test]
fn a_server_that_answers_every_probe_reaches_every_milestone() {
    let fixture = project();
    let mut session = answering(&fixture, json!({"diagnosticProvider": {}}));
    time_all(&mut session, &fixture, LIMIT);
    let figures: Vec<(&str, &str)> = session
        .results()
        .iter()
        .map(|r| (r.id.as_str(), r.figure.as_str()))
        .collect();
    assert_eq!(
        figures,
        [
            ("B2", "first syntax answer (cold)"),
            ("A2", "initialized to first syntax answer (cold)"),
            ("A3", "first syntax answer, largest file (cold)"),
            ("A4", "spawn to first syntax answer (cold)"),
            ("B3", "first semantic answer (cold)"),
            ("B4", "first diagnostics (cold)"),
            ("B5", "indexed (cold)"),
            ("B6", "settled (cold)"),
        ]
    );
    for result in session.results() {
        assert_eq!(result.outcomes.count(Outcome::Passed), 1, "{}", result.id);
        assert_eq!(result.runs[0].len(), 1, "{}", result.id);
    }
}

/// REQ-3934: a server whose answers fail their checks, or that answers with
/// an error, never reaches the milestone, and says so by a timeout.
#[test]
fn an_answer_that_fails_its_check_reaches_no_milestone() {
    for reply in [Ok(json!([{"name": "Other"}])), Err(json!({"code": 1}))] {
        let fixture = project();
        let answer = reply.clone();
        let mut session = fixture.session(json!({"diagnosticProvider": {}}), move |_| {
            Some(answer.clone())
        });
        time_all(&mut session, &fixture, Duration::from_millis(100));
        for id in ["B2", "B3", "B4", "B5", "B6"] {
            assert_eq!(session.outcomes(id), [Outcome::Timeout], "{id}: {reply:?}");
        }
        // A figure that follows from the syntax answer has no row without it.
        for id in ["A2", "A3", "A4"] {
            assert_eq!(session.outcomes(id), [], "{id}");
        }
    }
}

/// REQ-3944: a server that exits is `crashed` at every milestone left.
#[test]
fn a_server_that_exits_crashes_every_milestone() {
    let fixture = project();
    let mut session = fixture.session(json!({"diagnosticProvider": {}}), |_| None);
    time_all(&mut session, &fixture, Duration::from_secs(60));
    for id in ["B2", "B3", "B4", "B5", "B6"] {
        assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
    }
}

/// Without `diagnosticProvider` the planted error is the first pushed
/// `publishDiagnostics` of its file that has an error on its line.
#[test]
fn a_pushed_error_on_the_planted_line_is_the_first_diagnostics() {
    let fixture = project();
    let b = file_uri(&fixture.dir.path().join("B.java"));
    let mut session = fixture.scripted(json!({}), move |message| {
        if message.get("id").is_some() {
            return vec![reply(message, answer(&b, message))];
        }
        let uri = message["params"]["textDocument"]["uri"].clone();
        if !uri
            .as_str()
            .is_some_and(|u| u.ends_with("VlieBenchPlanted.java"))
        {
            return Vec::new();
        }
        let publish = |uri: &Value, diagnostics: Value| {
            json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
                "params": {"uri": uri, "diagnostics": diagnostics}})
        };
        vec![
            publish(&json!(b), json!([error_at(PLANTED_LINE)])),
            publish(&uri, json!([])),
            publish(&uri, json!([error_at(0)])),
            publish(&uri, json!([error_at(PLANTED_LINE)])),
        ]
    });
    time_all(&mut session, &fixture, LIMIT);
    assert_eq!(session.outcomes("B4"), [Outcome::Passed]);
}

#[test]
fn a_server_that_publishes_no_such_error_times_out() {
    let fixture = project();
    let mut session = answering(&fixture, json!({}));
    time_all(&mut session, &fixture, LIMIT);
    assert_eq!(session.outcomes("B4"), [Outcome::Timeout]);
    assert_eq!(session.outcomes("B5"), [Outcome::Passed]);
}

fn matcher(value: &str) -> Matcher {
    Matcher {
        method: "language/status".to_string(),
        pointer: Some("/type".to_string()),
        equals: Some(json!(value)),
    }
}

/// REQ-3934: a milestone waits for every signal its description names, and
/// one that never comes keeps it from being reached whatever the probe
/// would say.
#[test]
fn a_milestone_waits_for_every_signal_the_description_names() {
    let mut fixture = project();
    fixture
        .desc
        .readiness
        .insert(Milestone::Indexed, vec![matcher("Ready")]);
    fixture
        .desc
        .readiness
        .insert(Milestone::Settled, vec![matcher("Ready"), matcher("Idle")]);
    let b = file_uri(&fixture.dir.path().join("B.java"));
    let mut session = fixture.scripted(json!({"diagnosticProvider": {}}), move |message| {
        if message.get("id").is_none() {
            return Vec::new();
        }
        let mut out = vec![reply(message, answer(&b, message))];
        if message["method"] == "textDocument/documentSymbol" {
            out.push(json!({"jsonrpc": "2.0", "method": "language/status",
                "params": {"type": "Ready"}}));
        }
        out
    });
    time_all(&mut session, &fixture, LIMIT);
    assert_eq!(session.outcomes("B5"), [Outcome::Passed]);
    assert_eq!(session.outcomes("B6"), [Outcome::Timeout]);
}

/// A server that stops answering while a signal is awaited is gone, not
/// late.
#[test]
fn a_server_that_exits_before_a_signal_crashed() {
    let mut fixture = project();
    fixture
        .desc
        .readiness
        .insert(Milestone::Indexed, vec![matcher("Ready")]);
    let mut session = fixture.dead_session(json!({}));
    time_all(&mut session, &fixture, Duration::from_secs(60));
    assert_eq!(session.outcomes("B5"), [Outcome::Crashed]);
}

/// REQ-4012: a project with no call and no type to ask for has no site,
/// which isn't a request the server doesn't offer nor one answered at
/// spawn.
#[test]
fn a_milestone_without_a_probe_has_no_site() {
    let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
    let mut session = answering(&fixture, json!({"diagnosticProvider": {}}));
    time_all(&mut session, &fixture, LIMIT);
    assert_eq!(session.outcomes("B2"), [Outcome::Passed]);
    assert_eq!(session.outcomes("B4"), [Outcome::Passed]);
    for id in ["B3", "B5", "B6"] {
        assert_eq!(session.outcomes(id), [Outcome::NoSite], "{id}");
    }
}

/// A server that can't be read any more never reaches a milestone, so the
/// wait for one ends at once and not at its limit.
#[test]
fn a_wait_for_a_milestone_ends_when_the_server_breaks_the_framing() {
    let fixture = Fixture::new(&[], &[]);
    let mut session = fixture.broken_session();
    let reached = poll_within(&mut session, Duration::from_secs(2), |s| {
        passing(s.request("textDocument/documentSymbol", json!({})), |_| {
            true
        })
    });
    assert_eq!(reached, Err(Outcome::Error));
}

/// A probe may take longer than what is left of the milestone's time, and
/// an answer after that time didn't reach it.
#[test]
fn a_probe_answered_after_the_limit_is_a_timeout() {
    let fixture = Fixture::new(&[], &[]);
    let mut session = fixture.session(json!({}), |_| {
        std::thread::sleep(Duration::from_millis(400));
        Some(Ok(json!([])))
    });
    let reached = poll_within(&mut session, Duration::from_millis(50), |s| {
        passing(s.request("textDocument/documentSymbol", json!({})), |_| {
            true
        })
    });
    assert_eq!(reached, Err(Outcome::Timeout));
}

/// An answer not yet there, or a request that timed out, is asked again; a
/// server that crashed or erred isn't.
#[test]
fn a_probe_is_repeated_only_while_the_server_can_be_asked() {
    let fixture = Fixture::new(&[], &[]);
    let mut session = fixture.session(json!({}), |_| Some(Ok(Value::Null)));
    for first in [Ok(None), Err(Outcome::Timeout)] {
        let mut asked = 0;
        let reached = poll_within(&mut session, Duration::from_secs(5), |_| {
            asked += 1;
            if asked == 1 {
                first
            } else {
                Ok(Some(Instant::now()))
            }
        });
        assert!(reached.is_ok(), "{first:?}");
        assert_eq!(asked, 2, "{first:?}");
    }
    for outcome in [Outcome::Crashed, Outcome::Error, Outcome::Failed] {
        let mut asked = 0;
        let reached = poll_within(&mut session, Duration::from_secs(5), |_| {
            asked += 1;
            Err(outcome)
        });
        assert_eq!((reached, asked), (Err(outcome), 1));
    }
}

/// With no time left the probe still runs once, and an answer that came
/// before the deadline counts.
#[test]
fn a_spent_limit_asks_once() {
    let fixture = Fixture::new(&[], &[]);
    let mut session = fixture.session(json!({}), |_| Some(Ok(Value::Null)));
    let early = Instant::now();
    let reached = poll_within(&mut session, Duration::ZERO, |_| Ok(Some(early)));
    assert_eq!(reached, Ok(early));
    let mut asked = 0;
    let reached = poll_within(&mut session, Duration::ZERO, |_| {
        asked += 1;
        Ok(None)
    });
    assert_eq!((reached, asked), (Err(Outcome::Timeout), 1));
}

#[test]
fn only_an_answer_that_passes_its_check_gives_its_first_byte() {
    let first = Instant::now();
    let response = |result: Result<Value, Value>| Response {
        result,
        sent: first,
        first,
        last: first + Duration::from_secs(1),
    };
    let one = |v: &Value| v == &json!(1);
    assert_eq!(passing(Ok(response(Ok(json!(1)))), one), Ok(Some(first)));
    assert_eq!(passing(Ok(response(Ok(json!(2)))), one), Ok(None));
    let refused = response(Err(json!(1)));
    assert_eq!(
        passing(Ok(refused), one),
        Ok(None),
        "an error isn't checked"
    );
    for (error, outcome) in [
        (WaitError::Timeout.into(), Outcome::Timeout),
        (WaitError::Exited.into(), Outcome::Crashed),
        (WaitError::Malformed.into(), Outcome::Error),
        (anyhow::anyhow!("no pipe"), Outcome::Error),
    ] {
        assert_eq!(passing(Err(error), one), Err(outcome));
    }
}

/// The planted class takes the package of the file beside it, so the build
/// compiles it, and its error is on the line the probes look at.
#[test]
fn the_planted_file_takes_the_first_files_package_and_errs_on_its_line() {
    for (source, package) in [
        ("package a.b;\nclass A {}\n", "package a.b;"),
        ("// header\n  package a.b ;\nclass A {}\n", "package a.b;"),
        ("package a.b;\r\nclass A {}\r\n", "package a.b;"),
        ("package a.b; // note\nclass A {}\n", "package a.b;"),
        ("package a.b; class A {}\n", "package a.b;"),
        ("class A {}\n", ""),
        ("// package x;\nclass A {}\n", ""),
        ("packaged x;\n", ""),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("A.java");
        std::fs::write(&first, source).unwrap();
        let planted = plant(&first).unwrap();
        assert_eq!(planted, dir.path().join("VlieBenchPlanted.java"));
        let text = std::fs::read_to_string(planted).unwrap();
        let expected =
            format!("{package}\nclass VlieBenchPlanted {{\n    int value = \"text\";\n}}\n");
        assert_eq!(text, expected, "{source:?}");
        assert_eq!(
            text.lines().nth(PLANTED_LINE as usize),
            Some("    int value = \"text\";")
        );
    }
}

#[test]
fn nothing_is_planted_beside_a_file_that_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let error = plant(&dir.path().join("Missing.java")).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(!dir.path().join("VlieBenchPlanted.java").exists());
}
