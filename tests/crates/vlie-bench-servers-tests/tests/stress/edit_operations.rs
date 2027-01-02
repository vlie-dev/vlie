// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edit operations and their failure outcomes against a scripted peer.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_servers::servers::catalog;
use vlie_bench_servers::servers::scenarios::edits::{
    Doc, Watch, body_edit, burst, paste_and_undo, pull, pull_until, run, save, will_save_edits,
};
use vlie_bench_servers_tests::{Fixture, Outcomes};

use crate::peer::*;

use super::edit_scenarios::{BOTH, SOURCE, figures, one_file, passed, pull_capabilities};

/// A new buffer passes when its planted error is reported and the type it
/// uses isn't.
#[test]
fn a_new_buffer_passes_only_with_an_error_on_its_planted_line_alone() {
    let type_decl = || decl("T.java", "class", "T", "p.T", (0, 6));
    for (lines, outcome) in [
        (&[3][..], Outcome::Passed),
        (&[2, 3][..], Outcome::Crashed),
        (&[][..], Outcome::Crashed),
    ] {
        let fixture = Fixture::new(&[("T.java", "class T {}\n")], &[type_decl()]);
        let (mut session, seen) = scripted_until(
            &fixture,
            json!({"textDocumentSync": 1}),
            move |m| {
                let Some((uri, text)) = whole_text(m) else {
                    return Some(Vec::new());
                };
                Some(if text.contains("vlieBenchUse") {
                    vec![publish(&uri, Some(1), lines)]
                } else {
                    Vec::new()
                })
            },
            move |m| {
                outcome != Outcome::Passed
                    && whole_text(m).is_some_and(|(_, text)| text.contains("vlieBenchUse"))
            },
        );
        run('C', &mut session, &one_position());
        assert!(
            figures(&session, "C5").contains(&("correct diagnostics".to_string(), vec![outcome]))
        );
        assert!(figures(&session, "C5").contains(&(
            "first diagnostics message".to_string(),
            vec![Outcome::Passed]
        )));
        if outcome == Outcome::Passed {
            let opened = seen.of(&mut session, "textDocument/didOpen");
            let new = opened
                .iter()
                .find(|o| whole_text(o).unwrap().1.contains("vlieBenchUse"))
                .unwrap();
            let uri = new["params"]["textDocument"]["uri"].as_str().unwrap();
            assert!(uri.ends_with("/VlieBenchNew0x0.java"), "{uri}");
        }
    }
}

/// REQ-3956: the pasted text's errors must equal a fresh open's of it, and
/// the undo's a fresh open's of the original; each is a scenario.
#[test]
fn a_paste_and_its_undo_are_judged_against_fresh_opens() {
    let target = "class A {\n}\n";
    let source = "class S {\n    int pastedField;\n}\n";
    let supers = json!({"k": "super", "file": "A.java", "sym": "p.A", "name": "A",
        "kind": "class", "name_range": [0, 6, 0, 7], "supers": [], "body_end": [1, 0],
        "overridable": ["run"]});
    let fixture = Fixture::new(&[("A.java", target), ("S.java", source)], &[supers]);
    let mut pasted = false;
    let (mut session, seen) = scripted(&fixture, pull_capabilities(), move |m| {
        if let Some((_, text)) = whole_text(m) {
            pasted = text.contains("pastedField");
        }
        Some(match m["method"].as_str() {
            Some("textDocument/diagnostic") => {
                vec![ok(m, report(if pasted { &[1] } else { &[] }))]
            }
            _ => Vec::new(),
        })
    });
    let spec = catalog::find("C7").unwrap();
    paste_and_undo(&mut session, &one_position(), spec, 0);
    assert_eq!(figures(&session, "C7"), passed(BOTH));
    assert_eq!(figures(&session, "C8"), passed(BOTH));
    let changes = seen.of(&mut session, "textDocument/didChange");
    let texts: Vec<String> = changes.iter().map(|c| whole_text(c).unwrap().1).collect();
    assert_eq!(texts[0].lines().count(), 2_002, "the target and 2000 lines");
    assert_eq!(texts[0].lines().nth(1), Some("    int pastedField;"));
    assert_eq!(texts[1], target);
}

#[test]
fn a_paste_site_past_the_file_s_end_is_no_site_for_both() {
    let supers = json!({"k": "super", "file": "A.java", "sym": "p.A", "name": "A",
        "kind": "class", "name_range": [0, 6, 0, 7], "supers": [], "body_end": [9, 0],
        "overridable": ["run"]});
    let fixture = Fixture::new(&[("A.java", "class A {\n}\n")], &[supers]);
    let (mut session, _) = scripted(&fixture, pull_capabilities(), |_| Some(Vec::new()));
    let spec = catalog::find("C7").unwrap();
    paste_and_undo(&mut session, &one_position(), spec, 0);
    for id in ["C7", "C8"] {
        assert_eq!(session.outcomes(id), [Outcome::NoSite], "{id}");
    }
}

/// C9 sends the text with `didSave` only where asked to, and puts the file
/// back.
#[test]
fn a_save_writes_the_planted_error_then_restores_the_file() {
    for include_text in [false, true] {
        let fixture = one_file(&[]);
        let saved = fixture.dir.path().join("A.java");
        let on_disk = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
        let log = std::sync::Arc::clone(&on_disk);
        let mut planted = false;
        let capabilities = json!({"textDocumentSync": {"change": 1,
            "save": {"includeText": include_text}}, "diagnosticProvider": {}});
        let (mut session, seen) = scripted(&fixture, capabilities, move |m| {
            if let Some((_, text)) = whole_text(m) {
                planted = text.contains("vlieBenchSaved");
            }
            Some(match m["method"].as_str() {
                Some("textDocument/diagnostic") => {
                    vec![ok(m, report(if planted { &[2] } else { &[] }))]
                }
                Some("textDocument/didSave") => {
                    log.lock().push(std::fs::read_to_string(&saved).unwrap());
                    Vec::new()
                }
                _ => Vec::new(),
            })
        });
        save(
            &mut session,
            &one_position(),
            catalog::find("C9").unwrap(),
            0,
        );
        assert_eq!(figures(&session, "C9"), passed(BOTH), "{include_text}");
        let saves = seen.of(&mut session, "textDocument/didSave");
        assert_eq!(saves.len(), 2, "{include_text}");
        assert_eq!(saves[0]["params"].get("text").is_some(), include_text);
        assert_eq!(read(&fixture, "A.java"), SOURCE);
        assert!(on_disk.lock()[0].contains("vlieBenchSaved"));
    }
}

#[test]
fn a_server_that_asks_for_no_save_is_not_offered_one() {
    let fixture = one_file(&[]);
    let (mut session, _) = scripted(&fixture, json!({"textDocumentSync": 2}), |_| {
        Some(Vec::new())
    });
    save(
        &mut session,
        &one_position(),
        catalog::find("C9").unwrap(),
        0,
    );
    assert_eq!(session.outcomes("C9"), [Outcome::NotOffered]);
}

/// `willSaveWaitUntil` is answered by edits or `null`; only valid edits are
/// applied.
#[test]
fn will_save_edits_are_applied_and_other_answers_fail() {
    let at = json!({"line": 0, "character": 0});
    let insert = json!([{"range": {"start": at, "end": at}, "newText": "// a\n"}, {"range": {"start": at, "end": at}, "newText": "// b\n"}]);
    for (answer, outcome, changed) in [
        (insert, Outcome::Passed, true),
        (Value::Null, Outcome::Passed, false),
        (json!([]), Outcome::Passed, false),
        (json!([{"newText": "x"}]), Outcome::Failed, false),
        (json!({"changes": {}}), Outcome::Failed, false),
    ] {
        let fixture = one_file(&[]);
        let result = answer.clone();
        let (mut session, seen) = scripted(&fixture, json!({}), move |m| {
            Some(match m["method"].as_str() {
                Some("textDocument/willSaveWaitUntil") => vec![ok(m, result.clone())],
                _ => Vec::new(),
            })
        });
        let mut doc = Doc::open(&mut session, &path(&fixture, "A.java"), true).unwrap();
        let spec = catalog::find("C9").unwrap();
        will_save_edits(&mut session, spec, 0, &mut doc);
        assert_eq!(session.outcomes("C9"), [outcome], "{answer}");
        assert_eq!(doc.text() != SOURCE, changed, "{answer}");
        if changed {
            assert_eq!(doc.text(), format!("// a\n// b\n{SOURCE}"));
        }
        let changes = seen.of(&mut session, "textDocument/didChange");
        assert_eq!(changes.len(), usize::from(changed), "{answer}");
    }
}

/// REQ-3952: the member is deleted and typed back, with a completion at
/// each typed prefix's UTF-16 end.
#[test]
fn completion_is_asked_after_each_of_three_typed_characters() {
    let text = "class A {\n    int n = s./*\u{1F600}*/length();\n}\n";
    let column = "    int n = s./*".len() as u32 + 2 + 2;
    let fixture = Fixture::new(
        &[("A.java", text)],
        &[select("A.java", 1, column, "length")],
    );
    let capabilities = json!({"textDocumentSync": 1, "completionProvider": {}});
    let (mut session, seen) = scripted(&fixture, capabilities, |m| {
        Some(match m["method"].as_str() {
            Some("textDocument/completion") => {
                vec![ok(m, json!([{"label": "length"}]))]
            }
            _ => Vec::new(),
        })
    });
    run('C', &mut session, &one_position());
    assert_eq!(session.outcomes("C2"), [Outcome::Passed]);
    let asked: Vec<u64> = seen
        .of(&mut session, "textDocument/completion")
        .iter()
        .map(|m| m["params"]["position"]["character"].as_u64().unwrap())
        .collect();
    let column = u64::from(column);
    assert_eq!(asked, [column + 1, column + 2, column + 3]);
}

#[test]
fn a_member_select_with_no_name_in_the_text_is_no_site_for_completion() {
    let fixture = Fixture::new(&[("A.java", "x.();\n")], &[select("A.java", 0, 2, "a")]);
    let capabilities = json!({"textDocumentSync": 1, "completionProvider": {}});
    let (mut session, _) = scripted(&fixture, capabilities, |_| Some(Vec::new()));
    run('C', &mut session, &one_position());
    assert_eq!(session.outcomes("C2"), [Outcome::NoSite]);
}

/// REQ-3943: the answer after the burst must equal a fresh open's, whatever
/// order its list is in.
#[test]
fn a_burst_passes_only_when_its_answer_equals_a_fresh_open_s() {
    let folds = |lines: [u32; 2]| json!(lines.map(|l| json!({"startLine": l, "endLine": l + 1})));
    for (fresh, outcome) in [([2, 1], Outcome::Passed), ([1, 3], Outcome::Failed)] {
        let fixture = one_file(&[]);
        let mut asked = 0;
        let first = folds([1, 2]);
        let second = folds(fresh);
        let capabilities = json!({"textDocumentSync": 2, "foldingRangeProvider": true});
        let (mut session, seen) = scripted(&fixture, capabilities, move |m| {
            Some(match m["method"].as_str() {
                Some("textDocument/foldingRange") => {
                    asked += 1;
                    let answer = if asked == 1 { &first } else { &second };
                    vec![ok(m, answer.clone())]
                }
                _ => Vec::new(),
            })
        });
        let spec = catalog::find("C10").unwrap();
        burst(&mut session, &one_position(), spec, 0);
        assert_eq!(session.outcomes("C10"), [outcome], "{fresh:?}");
        // 100 keystrokes and the restore.
        let changes = seen.of(&mut session, "textDocument/didChange");
        assert_eq!(changes.len(), 101);
    }
}

fn crash_fixture() -> Fixture {
    let class = decl("A.java", "class", "A", "p.A", (0, 6));
    let supers = json!({"k": "super", "file": "A.java", "sym": "p.A", "name": "A",
        "kind": "class", "name_range": [0, 6, 0, 7], "supers": [], "body_end": [2, 0],
        "overridable": ["run"]});
    Fixture::new(
        &[("A.java", "class A {\n    int x;\n}\n")],
        &[class, scope("A.java", 1, 4, "x"), supers],
    )
}

#[test]
fn every_edit_scenario_of_a_dead_server_records_a_crash() {
    let fixture = crash_fixture();
    let capabilities = json!({"textDocumentSync": {"change": 2, "save": true},
        "foldingRangeProvider": true, "documentSymbolProvider": true,
        "diagnosticProvider": {}});
    let mut session = fixture.dead_session(capabilities);
    run('C', &mut session, &one_position());
    run('D', &mut session, &one_position());
    for id in [
        "C1", "C5", "C6", "C7", "C8", "C9", "C10", "C11", "D1", "D3", "D4",
    ] {
        assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
    }
}

#[test]
fn a_paste_into_a_dead_server_is_a_crash_of_its_undo_too() {
    let fixture = crash_fixture();
    let mut session = fixture.dead_session(pull_capabilities());
    paste_and_undo(
        &mut session,
        &one_position(),
        catalog::find("C7").unwrap(),
        0,
    );
    for id in ["C7", "C8"] {
        assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
    }
}

#[test]
fn a_crash_on_the_planted_error_is_a_crash_of_its_fix_too() {
    let fixture = one_file(&[]);
    let mut session = fixture.session(pull_capabilities(), |_| None);
    body_edit(
        &mut session,
        &one_position(),
        catalog::find("D1").unwrap(),
        0,
    );
    for id in ["D1", "D4"] {
        assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
    }
}

#[test]
fn a_save_leaves_the_file_as_it_was_when_the_server_crashes() {
    let fixture = one_file(&[]);
    let mut session = fixture.session(
        json!({"textDocumentSync": {"change": 2, "save": true},
        "diagnosticProvider": {}}),
        |_| None,
    );
    save(
        &mut session,
        &one_position(),
        catalog::find("C9").unwrap(),
        0,
    );
    assert_eq!(session.outcomes("C9"), [Outcome::Crashed]);
    assert_eq!(read(&fixture, "A.java"), SOURCE);
}

#[test]
fn an_empty_syntax_answer_is_no_keystroke_time() {
    let fixture = crash_fixture();
    let mut session = fixture.session(
        json!({"textDocumentSync": 2,
        "foldingRangeProvider": true}),
        |_| Some(Ok(json!([]))),
    );
    burst(
        &mut session,
        &one_position(),
        catalog::find("C10").unwrap(),
        0,
    );
    assert_eq!(session.outcomes("C10"), [Outcome::Failed]);
}

#[test]
fn a_pull_answered_after_the_limit_is_a_timeout() {
    let fixture = Fixture::new(&[], &[]);
    let mut session = fixture.session(pull_capabilities(), |_| {
        std::thread::sleep(Duration::from_millis(100));
        Some(Ok(report(&[])))
    });
    let uri = "file:///p/A.java";
    let watches = [Watch::new(uri.to_string(), None, |_| true)];
    let deadline = Instant::now() + Duration::from_millis(10);
    assert_eq!(
        pull_until(&mut session, &watches, &mut [None], &mut None, deadline),
        Err(Outcome::Timeout)
    );
    assert_eq!(
        pull(&mut session, uri, Duration::from_millis(10)),
        Err(Outcome::Timeout)
    );
}
