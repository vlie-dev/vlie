// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vlie_bench_harness::lsp_client::answers::lsp_range;
use vlie_bench_harness::{
    facts::{positions::Location, schema::Pos},
    outcome::Outcome,
};
use vlie_bench_servers::servers::Plan;
use vlie_bench_servers::servers::record::ScenarioResult;
use vlie_bench_servers::servers::scenarios::requests::refactoring::{
    UNUSED_IMPORT, adds_back, blank_line, call_range, error_on, extract_actions, import_of,
    inserts, is_deferred, offers_extract, organizes, plant_unused_import, removes_planted,
    renames_exactly, run, wait_error,
};
use vlie_bench_servers_tests::{Fixture, Outcomes};

use crate::support::{edit, group, outcomes, range};

/// An error pulled after the limit is late, however long one request may
/// take.
#[test]
fn an_error_answered_after_the_limit_is_a_timeout() {
    let fixture = Fixture::new(&[], &[]);
    let error = json!({"severity": 1, "range": lsp_range(Pos(0, 0), Pos(0, 1))});
    let mut session = fixture.session(json!({"diagnosticProvider": {}}), move |_| {
        std::thread::sleep(Duration::from_millis(400));
        Some(Ok(json!({"items": [error]})))
    });
    let limit = Duration::from_millis(50);
    let waited = wait_error(&mut session, "file:///p/A.java", 0, Instant::now(), limit);
    assert_eq!(waited, Err(Outcome::Timeout));
}

/// REQ-3944: no action came without its edit because the server crashed,
/// so there is no telling what it offers.
#[test]
fn a_dead_server_s_action_resolve_is_a_crash() {
    let fixture = Fixture::new(&[], &[]);
    let offered = json!({"codeActionProvider": {"resolveProvider": true}});
    let mut session = fixture.dead_session(offered);
    run(&mut session, &Plan::default());
    assert_eq!(session.outcomes("I6"), [Outcome::Crashed]);
}

/// JDT LS answers a rename of two neighbouring occurrences with one edit
/// across both; the text it leaves is the rename's, so it passes.
#[test]
fn a_rename_passes_by_the_text_it_leaves_whatever_its_edits() {
    let text = "int t = 1;\nt = 2;\nint u = 3;\n";
    let occurrences = [
        Location {
            file: PathBuf::from("/p/A.java"),
            range: vlie_bench_harness::facts::schema::Span(0, 4, 0, 5),
        },
        Location {
            file: PathBuf::from("/p/A.java"),
            range: vlie_bench_harness::facts::schema::Span(1, 0, 1, 1),
        },
    ];
    let read = |_: &Path| Some(text.to_string());
    let one = |range: Value, new_text: &str| {
        json!({"documentChanges": [{"textDocument": {"uri": "file:///p/A.java", "version": null},
            "edits": [{"range": range, "newText": new_text}]}]})
    };
    let merged = one(lsp_range(Pos(0, 4), Pos(1, 1)), "tRenamed = 1;\ntRenamed");
    assert!(renames_exactly(&merged, &occurrences, "tRenamed", read).is_some());
    let missed = one(lsp_range(Pos(0, 4), Pos(0, 5)), "tRenamed");
    assert!(renames_exactly(&missed, &occurrences, "tRenamed", read).is_none());
    let wider = one(
        lsp_range(Pos(0, 4), Pos(2, 5)),
        "tRenamed = 1;\ntRenamed = 2;\nint u",
    );
    assert!(renames_exactly(&wider, &occurrences, "tRenamed", read).is_some());
    let unrelated = one(
        lsp_range(Pos(0, 4), Pos(2, 5)),
        "tRenamed = 1;\ntRenamed = 2;\nint uRenamed",
    );
    assert!(renames_exactly(&unrelated, &occurrences, "tRenamed", read).is_none());
}

/// REQ-4002: a server may offer several types of one simple name in any
/// order, so the fix passes when any deferred candidate, once resolved,
/// inserts the expected import.
#[test]
fn the_import_fix_passes_when_any_candidate_inserts_the_import() {
    let file = Path::new("/p/A.java");
    let candidate = |n: u32, package: &str| json!({"title": format!("Import 'Node' ({package})"), "data": {"id": n}});
    let answer = json!([
        candidate(1, "javax.swing.tree"),
        candidate(2, "org.w3c.dom")
    ]);
    let resolve = |action: &Value| {
        let title = action["title"].as_str()?;
        let package = title.split(['(', ')']).nth(1)?;
        let edit = json!({"changes": {"file:///p/A.java": [{"range":
            lsp_range(Pos(1, 0), Pos(1, 0)), "newText": format!("import {package}.Node;\n")}]}});
        Some(json!({"title": title, "edit": edit}))
    };
    assert!(adds_back(
        &answer,
        file,
        "import org.w3c.dom.Node",
        "Node",
        resolve
    ));
    assert!(!adds_back(
        &answer,
        file,
        "import java.util.Node",
        "Node",
        resolve
    ));
}

/// REQ-4004: I5 asks for an extraction only of a server whose code
/// actions name the extract kind or the whole refactor kind.
#[test]
fn extract_is_offered_only_under_an_extract_or_refactor_kind() {
    let kinds = |k: Value| json!({"codeActionKinds": k, "resolveProvider": true});
    assert!(offers_extract(&kinds(json!([
        "quickfix",
        "refactor.extract"
    ]))));
    assert!(offers_extract(&kinds(json!(["refactor"]))));
    assert!(offers_extract(&kinds(json!(["refactor.extract.variable"]))));
    assert!(!offers_extract(&kinds(json!([
        "quickfix",
        "source.organizeImports",
        "refactor.inline"
    ]))));
    assert!(!offers_extract(&json!({})));
}

#[test]
fn a_blank_line_keeps_every_other_line_in_place() {
    let text = "package a;\nimport b.C;\nclass A {}\n";
    assert_eq!(
        blank_line(text, 1).as_deref(),
        Some("package a;\n\nclass A {}\n")
    );
}

#[test]
fn a_call_range_spans_an_unqualified_call_only() {
    let text = "    int x = size(of(a), b) + 1;\n    y = list.size();\n";
    assert_eq!(
        call_range(text, Pos(0, 12)),
        Some(lsp_range(Pos(0, 12), Pos(0, 26)))
    );
    assert_eq!(call_range(text, Pos(1, 13)), None);
}

#[test]
fn an_action_edit_is_found_in_the_action_or_its_command() {
    let edit = json!({"changes": {"file:///p/A.java": [{"range": lsp_range(Pos(0, 0), Pos(0, 0)),
        "newText": "import b.C;\n"}]}});
    let literal = json!({"title": "Import C", "edit": edit});
    let command = json!({"title": "Import C", "command": "java.apply.workspaceEdit",
        "arguments": [edit]});
    let deferred = json!({"title": "Import C", "data": {"id": 1}});
    let file = Path::new("/p/A.java");
    assert!(inserts(&literal, file, "import b.C"));
    assert!(inserts(&command, file, "import b.C"));
    assert!(!is_deferred(&literal));
    assert!(!is_deferred(&command));
    assert!(is_deferred(&deferred));
    let removing = json!({"edit": {"changes": {"file:///p/A.java": [{"range":
        lsp_range(Pos(1, 0), Pos(2, 0)), "newText": ""}]}}});
    let text = format!("package a;\n{UNUSED_IMPORT}\nclass A {{}}\n");
    assert!(removes_planted(&removing, file, &text));
    assert!(!removes_planted(&literal, file, &text));
}

fn planted_removal() -> Value {
    json!({"changes": {"file:///p/A.java": [{"range": lsp_range(Pos(1, 0), Pos(2, 0)),
        "newText": ""}]}})
}

#[test]
fn a_resolved_action_passes_only_with_an_edit() {
    for (action, passes) in [
        (json!({"edit": {}}), true),
        (json!({"command": {"arguments": [{"changes": {}}]}}), true),
        (json!({"arguments": [{"documentChanges": []}]}), true),
        (json!({"command": {"arguments": ["uri"]}}), false),
        (json!({"title": "x"}), false),
        (Value::Null, false),
    ] {
        assert_eq!(
            vlie_bench_harness::facts::check::action_edit(&action).is_some(),
            passes,
            "{action}"
        );
    }
}

#[test]
fn organize_imports_passes_only_when_an_action_removes_the_planted_import() {
    let file = Path::new("/p/A.java");
    let text = format!("package a;\n{UNUSED_IMPORT}\nclass A {{}}\n");
    let direct = json!([{"title": "Organize", "edit": planted_removal()}]);
    let deferred = json!([{"title": "Organize", "data": 1}]);
    let unrelated = json!([{"title": "Other", "edit": {"changes": {"file:///p/A.java": []}}}]);
    let resolved = |_: &Value| Some(json!({"edit": planted_removal()}));
    let unresolved = |_: &Value| None;
    assert!(organizes(&direct, file, &text, unresolved));
    assert!(organizes(&deferred, file, &text, resolved));
    assert!(!organizes(&deferred, file, &text, unresolved));
    assert!(!organizes(&unrelated, file, &text, resolved));
    assert!(!organizes(&json!([]), file, &text, resolved));
    assert!(!organizes(&Value::Null, file, &text, resolved));
    let elsewhere = Path::new("/p/B.java");
    assert!(!organizes(&direct, elsewhere, &text, unresolved));
}

#[test]
fn only_extract_kinds_are_extract_actions() {
    let answer = json!([
        {"kind": "refactor.extract"},
        {"kind": "refactor.extract.variable"},
        {"kind": "refactor.extractor"},
        {"kind": "refactor.inline"},
        {"kind": "refactor"},
        {"title": "no kind"},
    ]);
    let kinds: Vec<Value> = extract_actions(&answer)
        .iter()
        .map(|a| a["kind"].clone())
        .collect();
    assert_eq!(kinds, ["refactor.extract", "refactor.extract.variable"]);
    assert!(extract_actions(&Value::Null).is_empty());
}

#[test]
fn the_error_taken_is_the_first_severity_one_on_the_line() {
    let at = |line, severity, message: &str| json!({"severity": severity, "message": message, "range": lsp_range(Pos(line, 0), Pos(line, 1))});
    let list = json!([
        at(1, 2, "warning"),
        at(2, 1, "other line"),
        at(1, 1, "first"),
        at(1, 1, "second")
    ]);
    for answer in [
        list.clone(),
        json!({"items": list}),
        json!({"diagnostics": list}),
    ] {
        let found = error_on(&answer, 1).unwrap();
        assert_eq!(found["message"], "first", "{answer}");
        assert_eq!(error_on(&answer, 5), None);
    }
    assert_eq!(error_on(&Value::Null, 1), None);
    assert_eq!(error_on(&json!({"kind": "unchanged"}), 1), None);
}

#[test]
fn an_unused_import_goes_before_the_first_import() {
    let text = "package a;\n\nimport b.C;\nimport b.D;\n";
    let (planted, line) = plant_unused_import(text).unwrap();
    assert_eq!(line, 2);
    assert_eq!(
        planted,
        format!("package a;\n\n{UNUSED_IMPORT}\nimport b.C;\nimport b.D;\n")
    );
    assert_eq!(plant_unused_import("package a;\n  import x.Y;\n"), None);
    assert_eq!(import_of("a.Outer$Inner"), "import a.Outer.Inner");
    assert_eq!(blank_line(text, 9), None);
    assert_eq!(blank_line("a\nb", 1).as_deref(), Some("a\n"));
}

#[test]
fn a_call_ends_at_its_parenthesis_outside_literals_and_comments() {
    for ending in ["\n", "\r\n"] {
        let text = format!("f(\"bad\\{ending});");
        assert_eq!(
            call_range(&text, Pos(0, 0)),
            Some(lsp_range(Pos(0, 0), Pos(1, 1)))
        );
    }
    for (text, end) in [
        ("f(\")\", x);", Some(9)),
        ("f(')');", Some(6)),
        ("f(a /* ) */);", Some(12)),
        ("f(a, // )\n);", Some(11)),
        ("f((a));", Some(6)),
        ("f(a", None),
        ("f", None),
        ("f + g(x)", None),
    ] {
        let expected = end.map(|end| {
            let before = &text[..end];
            let line = before.matches('\n').count() as u32;
            let column = before.len() - before.rfind('\n').map_or(0, |i| i + 1);
            lsp_range(Pos(0, 0), Pos(line, column as u32))
        });
        assert_eq!(call_range(text, Pos(0, 0)), expected, "{text:?}");
    }
    assert_eq!(call_range("a::f(x)", Pos(0, 3)), None);
    assert_eq!(call_range("f(x)", Pos(3, 0)), None);
}

/// I1 to I6 on the project, against a server that is right when `right`.
fn refactor(right: bool) -> Vec<ScenarioResult> {
    let capabilities = json!({"renameProvider": {"prepareProvider": true},
        "codeActionProvider": {"resolveProvider": true,
            "codeActionKinds": ["quickfix", "source.organizeImports", "refactor.extract"]},
        "diagnosticProvider": {}});
    group('I', capabilities, move |method, params| {
        let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
        let changes = |edits: Value| {
            let mut changes = serde_json::Map::new();
            changes.insert(uri.to_string(), edits);
            json!({ "changes": changes })
        };
        match method {
            // The local `total` is declared on line 11 and used on line 15.
            "textDocument/prepareRename" if right => range((15, 13), (15, 18)),
            "textDocument/rename" => {
                let mut edits = vec![edit((11, 12), (11, 17), "totalRenamed")];
                if right {
                    edits.push(edit((15, 13), (15, 18), "totalRenamed"));
                }
                changes(json!(edits))
            }
            "textDocument/diagnostic" => {
                json!({"items": [{"severity": 1, "range": range((10, 8), (10, 14))}]})
            }
            "textDocument/codeAction" if !right => json!([]),
            "textDocument/codeAction" => match params["context"]["only"][0].as_str() {
                None => json!([{"title": "Import 'Widget'",
                    "edit": changes(json!([edit((1, 0), (1, 0), "import q.Widget;\n")]))}]),
                Some("source.organizeImports") => json!([{"title": "Organize imports",
                    "edit": changes(json!([edit((1, 0), (2, 0), "")]))}]),
                Some(_) => json!([{"title": "Extract", "kind": "refactor.extract.variable",
                    "data": uri}]),
            },
            "codeAction/resolve" => {
                assert_eq!(params["title"], "Extract");
                let mut action = params.clone();
                action["edit"] = json!({"changes": {}});
                action
            }
            _ => Value::Null,
        }
    })
}

#[test]
fn every_group_i_scenario_passes_a_right_server_and_fails_a_wrong_one() {
    let results = refactor(true);
    for id in ["I1", "I2", "I3", "I4", "I5", "I6"] {
        let found = outcomes(&results, id);
        assert!(found.contains(&Outcome::Passed), "{id}: {found:?}");
    }
    let results = refactor(false);
    for id in ["I1", "I2", "I3", "I4", "I5"] {
        let found = outcomes(&results, id);
        assert!(!found.contains(&Outcome::Passed), "{id}: {found:?}");
        assert!(found.contains(&Outcome::Failed), "{id}: {found:?}");
    }
    // No action came to resolve.
    assert_eq!(outcomes(&results, "I6"), [Outcome::NotOffered]);
}

#[test]
fn a_group_i_request_the_server_does_not_offer_is_not_offered() {
    let results = group('I', json!({}), |_, _| Value::Null);
    for id in ["I1", "I2", "I3", "I4", "I5", "I6"] {
        assert_eq!(outcomes(&results, id), [Outcome::NotOffered], "{id}");
    }
    let bare =
        json!({"renameProvider": true, "codeActionProvider": true, "diagnosticProvider": {}});
    let results = group('I', bare, |method, _| {
        if method == "textDocument/diagnostic" {
            json!({"kind": "full", "items": [{"severity": 1, "range": {
                "start": {"line": 10, "character": 8}, "end": {"line": 10, "character": 14}}}]})
        } else {
            Value::Null
        }
    });
    // Renaming without `prepareRename`, and actions without resolve or an
    // extract kind (REQ-4004).
    for id in ["I1", "I5", "I6"] {
        assert_eq!(outcomes(&results, id), [Outcome::NotOffered], "{id}");
    }
}
