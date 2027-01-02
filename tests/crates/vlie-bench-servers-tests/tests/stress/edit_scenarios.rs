// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What each edit scenario sends and records against a scripted peer.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_servers::servers::catalog;
use vlie_bench_servers::servers::scenarios::edits::{Doc, Watch, body_edit, pull, pull_until, run};
use vlie_bench_servers::servers::session::Session;
use vlie_bench_servers_tests::{Fixture, Outcomes};

use crate::peer::*;

pub(super) const SOURCE: &str = "class A {\n    void f() {\n        x++;\n    }\n}\n";

/// A project of one file with a statement start on line 2.
pub(super) fn one_file(facts: &[Value]) -> Fixture {
    let mut lines = vec![scope("A.java", 2, 8, "x")];
    lines.extend_from_slice(facts);
    Fixture::new(&[("A.java", SOURCE)], &lines)
}

/// The figures scenario `id` recorded, each with its outcomes.
pub(super) fn figures(session: &Session<'_>, id: &str) -> Vec<(String, Vec<Outcome>)> {
    let mut figures: Vec<(String, Vec<Outcome>)> = session
        .results()
        .iter()
        .filter(|r| r.id == id)
        .map(|r| (r.figure.clone(), r.outcomes.0.keys().copied().collect()))
        .collect();
    figures.sort();
    figures
}

pub(super) fn passed(names: &[&str]) -> Vec<(String, Vec<Outcome>)> {
    let mut figures: Vec<(String, Vec<Outcome>)> = names
        .iter()
        .map(|n| (n.to_string(), vec![Outcome::Passed]))
        .collect();
    figures.sort();
    figures
}

pub(super) const BOTH: &[&str] = &["first diagnostics message", "correct diagnostics"];

/// REQ-3945: a scenario whose capability the server lacks sends nothing.
#[test]
fn a_server_without_capabilities_is_not_offered_the_scenarios_that_need_one() {
    let fixture = one_file(&[]);
    let (mut session, seen) = scripted(&fixture, json!({}), |_| Some(Vec::new()));
    run('C', &mut session, &one_position());
    run('X', &mut session, &one_position());
    for id in ["C1", "C2", "C3", "C4", "C5", "C6", "C7", "C9", "C10", "C11"] {
        assert_eq!(session.outcomes(id), [Outcome::NotOffered], "{id}");
    }
    assert!(seen.of(&mut session, "textDocument/didOpen").is_empty());
    let recorded = session.results().len();
    run('X', &mut session, &one_position());
    assert_eq!(session.results().len(), recorded);
}

#[test]
fn typing_needs_a_syntax_request_and_reopening_needs_symbols() {
    let fixture = one_file(&[]);
    let capabilities = json!({"textDocumentSync": 2});
    let (mut session, _) = scripted(&fixture, capabilities, |m| Some(vec![ok(m, Value::Null)]));
    run('C', &mut session, &one_position());
    for id in ["C1", "C6", "C10", "C11"] {
        assert_eq!(session.outcomes(id), [Outcome::NotOffered], "{id}");
    }
}

#[test]
fn a_reopened_file_is_closed_and_timed_to_its_symbols() {
    let mut class = decl("A.java", "class", "A", "p.A", (0, 6));
    class["top"] = json!(false);
    let fixture = Fixture::new(&[("A.java", SOURCE)], &[class]);
    let capabilities = json!({"textDocumentSync": 2, "documentSymbolProvider": true});
    let (mut session, seen) = scripted(&fixture, capabilities, |m| {
        let symbols = json!([{"name": "A"}]);
        match m["method"].as_str() {
            Some("textDocument/documentSymbol") => Some(vec![ok(m, symbols)]),
            _ => Some(Vec::new()),
        }
    });
    run('C', &mut session, &one_position());
    assert_eq!(session.outcomes("C11"), [Outcome::Passed]);
    // The first open and the explicit reopen both reach the peer.
    let opened = seen.of(&mut session, "textDocument/didOpen");
    let closed = seen.of(&mut session, "textDocument/didClose");
    assert!(opened.len() >= 2 && !closed.is_empty(), "{opened:?}");
}

/// A server that answers each pull with what `lines` makes of whether the
/// planted statement is in the text.
pub(super) fn pulling(
    mut lines: impl FnMut(bool) -> Vec<u32> + Send + 'static,
) -> impl FnMut(&Value) -> Option<Vec<Value>> + Send + 'static {
    let mut planted = false;
    move |m| {
        if let Some((_, text)) = whole_text(m) {
            planted = text.contains("vlieBenchPlanted");
        }
        Some(match m["method"].as_str() {
            Some("textDocument/diagnostic") => vec![ok(m, report(&lines(planted)))],
            _ => Vec::new(),
        })
    }
}

const PULL: &str = r#"{"textDocumentSync": 1, "diagnosticProvider": {}}"#;

pub(super) fn pull_capabilities() -> Value {
    serde_json::from_str(PULL).unwrap()
}

/// REQ-3957: the first message and the diagnostics that pass are two
/// figures, for the planted error and for its fix.
#[test]
fn a_planted_error_and_its_fix_each_record_both_diagnostics_figures() {
    let fixture = one_file(&[]);
    let peer = pulling(|planted| if planted { vec![2] } else { vec![] });
    let (mut session, seen) = scripted(&fixture, pull_capabilities(), peer);
    let spec = catalog::find("D1").unwrap();
    body_edit(&mut session, &one_position(), spec, 0);
    assert_eq!(figures(&session, "D1"), passed(BOTH));
    assert_eq!(figures(&session, "D4"), passed(BOTH));
    let changes = seen.of(&mut session, "textDocument/didChange");
    assert_eq!(changes.len(), 2);
    assert_eq!(
        changes[0]["params"]["contentChanges"][0]["text"],
        "class A {\n    void f() {\n        int vlieBenchPlanted = \"text\"; x++;\n    }\n}\n"
    );
    assert_eq!(changes[1]["params"]["contentChanges"][0]["text"], SOURCE);
}

/// The fix is correct when the server returns to javac's errors for the
/// file, which need not be none.
#[test]
fn a_fix_is_correct_at_javac_s_errors_for_the_file() {
    let javac = json!({"k": "diag", "file": "A.java", "line": 1, "col": 0,
        "kind": "error", "key": "compiler.err.x"});
    let warning = json!({"k": "diag", "file": "A.java", "line": 3, "col": 0,
        "kind": "warning", "key": "compiler.warn.x"});
    let fixture = one_file(&[javac, warning]);
    let peer = pulling(|planted| if planted { vec![1, 2] } else { vec![1] });
    let (mut session, _) = scripted(&fixture, pull_capabilities(), peer);
    let spec = catalog::find("D1").unwrap();
    body_edit(&mut session, &one_position(), spec, 0);
    assert_eq!(figures(&session, "D4"), passed(BOTH));
}

#[test]
fn a_statement_start_past_the_file_s_end_is_no_site_for_either_scenario() {
    let fixture = Fixture::new(&[("A.java", SOURCE)], &[scope("A.java", 40, 0, "x")]);
    let (mut session, _) = scripted(&fixture, pull_capabilities(), |_| Some(Vec::new()));
    body_edit(
        &mut session,
        &one_position(),
        catalog::find("D1").unwrap(),
        0,
    );
    for id in ["D1", "D4"] {
        assert_eq!(session.outcomes(id), [Outcome::NoSite], "{id}");
    }
}

/// A server that pushes, on each change, what `pushes` gives for the
/// document's version.
fn pushing(
    mut pushes: impl FnMut(&str, i64) -> Vec<Value> + Send + 'static,
) -> impl FnMut(&Value) -> Option<Vec<Value>> + Send + 'static {
    move |m| {
        if m["method"] != "textDocument/didChange" {
            return Some(Vec::new());
        }
        let document = &m["params"]["textDocument"];
        let uri = document["uri"].as_str().unwrap();
        Some(pushes(uri, document["version"].as_i64().unwrap()))
    }
}

/// REQ-3946: a push for an older version than the edit's is stale; one
/// that names the edit's version, a later one or none is judged.
#[test]
fn a_push_for_an_older_version_is_stale() {
    for (version, outcome) in [
        (Some(1), Outcome::Stale),
        (Some(2), Outcome::Passed),
        (None, Outcome::Passed),
    ] {
        let fixture = one_file(&[]);
        let peer = pushing(move |uri, sent| match sent {
            2 => vec![publish(uri, version, &[2])],
            _ => vec![publish(uri, Some(sent), &[])],
        });
        let (mut session, _) = scripted(&fixture, json!({"textDocumentSync": 1}), peer);
        let spec = catalog::find("D1").unwrap();
        body_edit(&mut session, &one_position(), spec, 0);
        assert_eq!(session.outcomes("D1"), [outcome], "version {version:?}");
        assert_eq!(
            session.outcomes("D4"),
            [Outcome::Passed],
            "version {version:?}"
        );
    }
}

/// A push for another file, or one without the planted error, passes
/// nothing; the wait goes on to the one that does.
#[test]
fn a_wait_passes_on_the_watched_file_s_own_correct_push() {
    let fixture = one_file(&[]);
    let peer = pushing(|uri, sent| {
        let other = publish("file:///p/Other.java", Some(1), &[2]);
        match sent {
            2 => vec![
                other,
                publish(uri, Some(sent), &[0]),
                publish(uri, Some(sent), &[2]),
            ],
            _ => vec![publish(uri, Some(sent), &[])],
        }
    });
    let (mut session, _) = scripted(&fixture, json!({"textDocumentSync": 1}), peer);
    let spec = catalog::find("D1").unwrap();
    body_edit(&mut session, &one_position(), spec, 0);
    assert_eq!(figures(&session, "D1"), passed(BOTH));
}

/// REQ-3957: a message that fails its check still times the first message.
#[test]
fn a_wrong_push_before_the_server_exits_times_the_first_message_only() {
    let fixture = one_file(&[]);
    let (mut session, _) = scripted_until(
        &fixture,
        json!({"textDocumentSync": 1}),
        pushing(|uri, sent| vec![publish(uri, Some(sent), &[0])]),
        |message| message["method"] == "textDocument/didChange",
    );
    body_edit(
        &mut session,
        &one_position(),
        catalog::find("D1").unwrap(),
        0,
    );
    let recorded = figures(&session, "D1");
    assert_eq!(
        recorded,
        [
            ("correct diagnostics".to_string(), vec![Outcome::Crashed]),
            (
                "first diagnostics message".to_string(),
                vec![Outcome::Passed]
            ),
        ]
    );
}

/// D3 times the edit in each mode the server offers: pull where it
/// advertises a provider, push where it has pushed or offers no pull.
#[test]
fn each_mode_the_server_offers_records_its_own_figures() {
    let pulled = [
        "pull, first diagnostics message",
        "pull, correct diagnostics",
    ];
    let pushed = [
        "push, first diagnostics message",
        "push, correct diagnostics",
    ];
    let fixture = one_file(&[]);
    let peer = pulling(|planted| if planted { vec![2] } else { vec![] });
    let (mut session, _) = scripted(&fixture, pull_capabilities(), peer);
    run('D', &mut session, &one_position());
    assert_eq!(figures(&session, "D3"), passed(&pulled));

    let peer = pushing(|uri, sent| {
        let lines: &[u32] = if sent % 2 == 0 { &[2] } else { &[] };
        vec![publish(uri, Some(sent), lines)]
    });
    let (mut session, _) = scripted(&fixture, json!({"textDocumentSync": 1}), peer);
    run('D', &mut session, &one_position());
    assert_eq!(figures(&session, "D3"), passed(&pushed));
    assert_eq!(session.outcomes("D5"), [Outcome::NotOffered]);
}

/// REQ-3990: D5 passes only on a report that holds the planted file's
/// error.
#[test]
fn a_workspace_report_passes_only_with_the_planted_file_s_error() {
    let item = |name: &str, lines: &[u32]| {
        json!({"uri": format!("file:///p/{name}.java"), "kind": "full",
            "items": errors(lines)})
    };
    for (items, outcome) in [
        (json!([item("VlieBenchPlanted", &[2])]), Outcome::Passed),
        (json!([item("VlieBenchPlanted", &[])]), Outcome::Failed),
        (json!([item("Other", &[2])]), Outcome::Failed),
        (json!([]), Outcome::Failed),
    ] {
        let fixture = Fixture::new(&[], &[]);
        let capabilities = json!({"diagnosticProvider": {"workspaceDiagnostics": true}});
        let result = json!({"items": items});
        let (mut session, _) = scripted(&fixture, capabilities, move |m| {
            Some(vec![ok(m, result.clone())])
        });
        run('D', &mut session, &one_position());
        assert_eq!(
            figures(&session, "D5"),
            [
                ("correct diagnostics".to_string(), vec![outcome]),
                (
                    "first diagnostics message".to_string(),
                    vec![Outcome::Passed]
                ),
            ],
            "{items}"
        );
    }
}

#[test]
fn a_workspace_request_answered_with_an_error_fails_both_figures() {
    let fixture = Fixture::new(&[], &[]);
    let capabilities = json!({"diagnosticProvider": {"workspaceDiagnostics": true}});
    let (mut session, _) = scripted(&fixture, capabilities, |m| Some(vec![error(m, -32603)]));
    run('D', &mut session, &one_position());
    assert_eq!(session.outcomes("D5"), [Outcome::Error]);
}

/// A server asking to be asked again is asked again; any other error ends
/// the wait.
#[test]
fn a_pull_asks_again_after_content_modified_and_server_cancelled() {
    for (code, expected) in [
        (-32801, Ok(None)),
        (-32802, Ok(None)),
        (-32800, Err(Outcome::Error)),
        (-32603, Err(Outcome::Error)),
    ] {
        let fixture = Fixture::new(&[], &[]);
        let (mut session, _) = scripted(&fixture, json!({}), move |m| Some(vec![error(m, code)]));
        let pulled = pull(&mut session, "file:///p/A.java", Duration::from_secs(5));
        assert_eq!(pulled, expected, "code {code}");
    }
}

/// Only the files still failing their check are asked about again.
#[test]
fn a_pull_asks_only_for_the_files_still_failing() {
    let fixture = Fixture::new(&[], &[]);
    let mut asked = 0;
    let (mut session, seen) = scripted(&fixture, json!({}), move |m| {
        asked += 1;
        Some(match asked {
            2 => vec![error(m, -32801)],
            _ => vec![ok(m, report(&[]))],
        })
    });
    let watches = [
        Watch::new("file:///p/A.java".to_string(), None, |_| true),
        Watch::new("file:///p/B.java".to_string(), None, |_| true),
    ];
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut passing = [None, None];
    let mut first = None;
    let waited = pull_until(&mut session, &watches, &mut passing, &mut first, deadline);
    assert_eq!(waited, Ok(()));
    assert!(passing.iter().all(Option::is_some) && first == passing[0]);
    let uris: Vec<Value> = seen
        .of(&mut session, "textDocument/diagnostic")
        .iter()
        .map(|m| m["params"]["textDocument"]["uri"].clone())
        .collect();
    assert_eq!(
        uris,
        ["file:///p/A.java", "file:///p/B.java", "file:///p/B.java"]
    );
}

#[test]
fn a_document_is_restored_only_when_it_changed() {
    let fixture = one_file(&[]);
    let (mut session, seen) = scripted(&fixture, json!({}), |_| Some(Vec::new()));
    let mut doc = Doc::open(&mut session, &path(&fixture, "A.java"), true).unwrap();
    assert!(doc.restore(&mut session).unwrap().is_none());
    assert!(seen.of(&mut session, "textDocument/didChange").is_empty());
    doc.edit(0, 0, "x");
    assert!(doc.restore(&mut session).unwrap().is_some());
    assert_eq!(seen.of(&mut session, "textDocument/didChange").len(), 1);
    assert_eq!(doc.text(), SOURCE);
    assert!(Doc::open(&mut session, &path(&fixture, "No.java"), true).is_err());
}

/// A project whose `B.java` imports `p.T` on line 1 and uses it on line 3.
fn importing(uses: bool) -> Fixture {
    let text = "package q;\nimport p.T;\nclass B {\n    T t;\n}\n";
    let mut facts = vec![import("B.java", (1, 7), "p.T")];
    let mut usage = reference("B.java", (3, 4), "T", "p.T", "T.java");
    usage["target_file"] = Value::Null;
    usage.as_object_mut().unwrap().remove("target_file");
    if uses {
        facts.push(usage);
    }
    Fixture::new(&[("B.java", text)], &facts)
}

/// REQ-3956: removing an import must err at each use, and adding it back
/// must clear them; the emptied line keeps every use on its line.
#[test]
fn a_removed_import_errs_at_its_uses_until_it_is_added_back() {
    let fixture = importing(true);
    let mut imported = true;
    let capabilities = pull_capabilities();
    let (mut session, seen) = scripted(&fixture, capabilities, move |m| {
        if let Some((_, text)) = whole_text(m) {
            imported = text.contains("import p.T;");
        }
        Some(match m["method"].as_str() {
            Some("textDocument/diagnostic") => {
                vec![ok(m, report(if imported { &[] } else { &[3] }))]
            }
            _ => Vec::new(),
        })
    });
    run('C', &mut session, &one_position());
    assert_eq!(
        figures(&session, "C4"),
        passed(&[
            "import removed, first diagnostics message",
            "import removed, correct diagnostics",
            "import added back, first diagnostics message",
            "import added back, correct diagnostics",
        ])
    );
    let removed = "package q;\n\nclass B {\n    T t;\n}\n";
    let changes = seen.of(&mut session, "textDocument/didChange");
    assert!(
        changes
            .iter()
            .any(|c| c["params"]["contentChanges"][0]["text"] == removed),
        "{changes:?}"
    );
}

#[test]
fn an_import_no_line_uses_is_no_site() {
    // The imported-type sites need a use, so the project has none.
    let fixture = importing(false);
    let (mut session, _) = scripted(&fixture, pull_capabilities(), |m| {
        Some(vec![ok(m, report(&[]))])
    });
    run('C', &mut session, &one_position());
    assert!(session.outcomes("C4").is_empty());
}

/// A project whose `A.f` is called from `B.java`, on line 1.
fn calling(method_line: &str) -> Fixture {
    let a = format!("class A {{\n{method_line}\n}}\n");
    let b = "class B {\n    void g() { new A().f(); }\n}\n";
    let facts = [
        decl("A.java", "method", "f", "A.f()", (1, 9)),
        call("B.java", (1, 23), "A.f()", "A.java"),
    ];
    Fixture::new(&[("A.java", &a), ("B.java", b)], &facts)
}

/// REQ-3956, REQ-3994: a changed signature must err at every call in every
/// dependent, and its restore must clear them, leaving the files closed.
#[test]
fn a_signature_edit_waits_for_every_call_s_error_and_closes_dependents() {
    let fixture = calling("    void f() {}");
    let b = uri(&fixture, "B.java");
    let mut changed = false;
    let dependent = b.clone();
    let (mut session, seen) = scripted(&fixture, pull_capabilities(), move |m| {
        if let Some((_, text)) = whole_text(m)
            && text.contains("class A")
        {
            changed = text.contains("vlieBenchAdded");
        }
        Some(match m["method"].as_str() {
            Some("textDocument/diagnostic") => {
                assert_eq!(m["params"]["textDocument"]["uri"], dependent.as_str());
                vec![ok(m, report(if changed { &[1] } else { &[] }))]
            }
            _ => Vec::new(),
        })
    });
    run('D', &mut session, &one_position());
    assert_eq!(figures(&session, "D2"), passed(BOTH));
    let closed = seen.of(&mut session, "textDocument/didClose");
    assert!(
        closed
            .iter()
            .any(|c| c["params"]["textDocument"]["uri"] == b.as_str()),
        "{closed:?}"
    );
}

/// Every way out of a signature edit closes the dependents it opened.
#[test]
fn a_method_with_no_parameter_list_is_no_site_and_leaves_nothing_open() {
    let fixture = calling("    int  f;");
    let (mut session, _) = scripted(&fixture, pull_capabilities(), |m| {
        Some(vec![ok(m, report(&[]))])
    });
    run('D', &mut session, &one_position());
    assert_eq!(session.outcomes("D2"), [Outcome::NoSite]);
    assert!(
        !session
            .client
            .open_documents()
            .contains(&uri(&fixture, "B.java"))
    );
}
