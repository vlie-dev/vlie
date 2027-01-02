// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use std::path::PathBuf;
use vlie_bench_servers::servers::record::ScenarioResult;
use vlie_bench_servers_tests::Fixture;
use vlie_bench_servers_tests::registration;

use crate::support::{edit, group, outcomes};
use vlie_bench_harness::lsp_client::answers::lsp_range;
use vlie_bench_harness::{facts::schema::Pos, outcome::Outcome};
use vlie_bench_servers::servers::scenarios::requests::formatting::{
    format_twice, method_lines, moved_line, nearest_lines, on_type_triggers, plant, reformatted,
};

/// REQ-3990: a server that registers on-type formatting after
/// `initialized` formats on the characters the registration names.
#[test]
fn on_type_triggers_are_read_from_a_registration() {
    let registered = [registration(
        "textDocument/onTypeFormatting",
        json!({"firstTriggerCharacter": "\n", "moreTriggerCharacter": ["}"]}),
    )];
    let mut triggers = on_type_triggers(&json!({}), &registered);
    triggers.sort();
    assert_eq!(triggers, ["\n", "}"]);
    let advertised = json!({"documentOnTypeFormattingProvider":
        {"firstTriggerCharacter": ";"}});
    assert_eq!(on_type_triggers(&advertised, &[]), [";"]);
    assert!(on_type_triggers(&json!({}), &[]).is_empty());
}

/// J1 on a file the server is told isn't formatted: `answers` in turn.
fn formatted(answers: Vec<Value>) -> (Outcome, Option<f64>) {
    let fixture = Fixture::new(&[("A.java", TEXT)], &[]);
    let mut answers = answers.into_iter();
    let mut session = fixture.session(json!({}), move |request| {
        assert_eq!(request["method"], "textDocument/formatting");
        answers.next().map(Ok)
    });
    let spec = vlie_bench_servers::servers::catalog::find("J1").unwrap();
    format_twice(&mut session, spec, &fixture.dir.path().join("A.java"))
}

/// REQ-3943: a formatter that returns nothing whatever it's given leaves
/// the second pass empty too, and it formatted nothing.
#[test]
fn formatting_passes_only_when_it_changes_a_file_that_needs_it() {
    for nothing in [json!([]), Value::Null] {
        let sample = formatted(vec![nothing.clone(), nothing]);
        assert_eq!(sample.0, Outcome::Failed);
    }
    let planted = plant(TEXT, 0, ";").unwrap();
    let line = planted.line;
    let fix = json!([{"range": lsp_range(Pos(line, 0), Pos(line, 7)), "newText": ""}]);
    assert_eq!(formatted(vec![fix, json!([])]).0, Outcome::Passed);
}

#[test]
fn a_method_spans_its_line_to_its_closing_brace() {
    for ending in ["\n", "\r\n"] {
        let text = format!("void f() {{\n  String s = \"bad\\{ending}}}");
        assert_eq!(method_lines(&text, Pos(0, 5)), Some((0, 2)));
    }
    let text = "class A {\n  void f() {\n    if (x) { y(); }\n  }\n  abstract void g();\n}\n";
    assert_eq!(method_lines(text, Pos(1, 7)), Some((1, 3)));
    assert_eq!(method_lines(text, Pos(4, 16)), None);
}

const TEXT: &str = "class A {\n  void f() {\n    int x = 1;\n    g(x,\n      2);\n  }\n}\n";

#[test]
fn a_semicolon_deviation_indents_a_whole_statement_seven_more_spaces() {
    let planted = plant(TEXT, 2, ";").unwrap();
    assert_eq!(planted.line, 2);
    assert_eq!(planted.at, Pos(2, 21));
    assert!(planted.text.contains("\n           int x = 1;\n"));
    assert_eq!(planted.width, 4);
    // The continuation `2);` ends a statement that starts above it.
    assert_eq!(plant(TEXT, 3, ";"), None);
}

/// REQ-4006: a newline typed after a statement leaves every other line
/// alone (REQ-9972), so J3 judges the new, empty line: its indentation
/// must match the statement's.
#[test]
fn a_newline_is_judged_by_the_new_lines_indentation() {
    let planted = plant(TEXT, 0, "\n").unwrap();
    assert_eq!(planted.at, Pos(3, 0));
    assert_eq!(planted.line, 3);
    assert!(planted.text.contains("\n    int x = 1;\n\n    g(x,"));
    assert_eq!((planted.content.as_str(), planted.width), ("", 4));
    let indent = json!([{"range": lsp_range(Pos(3, 0), Pos(3, 0)), "newText": "    "}]);
    let tab = json!([{"range": lsp_range(Pos(3, 0), Pos(3, 0)), "newText": "\t"}]);
    let shallow = json!([{"range": lsp_range(Pos(3, 0), Pos(3, 0)), "newText": "  "}]);
    assert!(planted.fixed_by(indent.as_array().unwrap()));
    assert!(planted.fixed_by(tab.as_array().unwrap()));
    assert!(!planted.fixed_by(shallow.as_array().unwrap()));
    assert!(!planted.fixed_by(&[]));
}

#[test]
fn a_brace_deviation_moves_a_nested_brace_to_column_zero() {
    let planted = plant(TEXT, 0, "}").unwrap();
    assert_eq!((planted.line, planted.at, planted.width), (5, Pos(5, 1), 2));
    assert!(planted.text.contains("      2);\n}\n}\n"));
}

#[test]
fn the_deviation_is_fixed_only_by_edits_restoring_the_indentation() {
    let planted = plant(TEXT, 2, ";").unwrap();
    let restore = json!([{"range": lsp_range(Pos(2, 0), Pos(2, 7)), "newText": ""}]);
    let reindent = json!([{"range": lsp_range(Pos(2, 0), Pos(2, 11)), "newText": "\t"}]);
    let partial = json!([{"range": lsp_range(Pos(2, 0), Pos(2, 3)), "newText": ""}]);
    assert!(planted.fixed_by(restore.as_array().unwrap()));
    assert!(planted.fixed_by(reindent.as_array().unwrap()));
    assert!(!planted.fixed_by(partial.as_array().unwrap()));
    assert!(!planted.fixed_by(&[]));
}

#[test]
fn a_first_format_passes_only_when_its_edits_apply_and_change_the_text() {
    for (answer, expected) in [
        (json!([edit((0, 0), (0, 1), "b")]), Some("b")),
        (json!([edit((0, 0), (0, 1), "a")]), None),
        (json!([edit((3, 0), (3, 1), "b")]), None),
        (json!([]), None),
        (Value::Null, None),
    ] {
        assert_eq!(reformatted("a", &answer).as_deref(), expected, "{answer}");
    }
}

#[test]
fn a_method_end_moves_with_the_lines_the_edits_add() {
    for (last, before, after, moved) in [
        (5, 10, 12, Some(7)),
        (5, 10, 8, Some(3)),
        (5, 10, 10, Some(5)),
        (1, 10, 8, None),
        (u32::MAX, 1, 2, None),
    ] {
        assert_eq!(
            moved_line(last, before, after),
            moved,
            "{last}: {before} to {after}"
        );
    }
}

#[test]
fn the_file_nearest_a_length_is_taken_and_ties_go_by_path() {
    let files = |lengths: &[(usize, &str)]| -> Vec<(usize, PathBuf)> {
        lengths
            .iter()
            .map(|(n, f)| (*n, PathBuf::from(f)))
            .collect()
    };
    for (lengths, nearest) in [
        (&[(10, "a"), (990, "b"), (2000, "c")][..], Some("b")),
        (&[(1010, "z"), (990, "y")], Some("y")),
        (&[], None),
    ] {
        assert_eq!(
            nearest_lines(files(lengths), 1000),
            nearest.map(PathBuf::from),
            "{lengths:?}"
        );
    }
}

#[test]
fn a_method_end_is_not_found_inside_a_literal_a_comment_or_its_parameters() {
    for (text, lines) in [
        ("void f() {\n  g(\"}\");\n  h('}');\n}\n", Some((0, 3))),
        ("void f() { // }\n  /* } */\n}\n", Some((0, 2))),
        ("void f(@A({1}) int a) {\n}\n", Some((0, 1))),
        ("void f(@A(\";\") int a) {\n}\n", Some((0, 1))),
        ("void f() {\n", None),
        ("void f();", None),
        ("void f", None),
    ] {
        assert_eq!(method_lines(text, Pos(0, 5)), lines, "{text:?}");
    }
    assert_eq!(method_lines("", Pos(2, 0)), None);
}

#[test]
fn planting_skips_lines_that_take_no_deviation() {
    for (text, ch) in [
        ("{\n  // a;\n}", ";"),
        ("{\n   * a;\n}", ";"),
        ("a\n  b;", ";"),
        ("b;", ";"),
        ("{\n}", "}"),
        ("{\n  x();\n  };", "}"),
        ("", "\n"),
    ] {
        assert_eq!(plant(text, 0, ch), None, "{text:?} {ch:?}");
    }
    // The line above may be blank, and a CRLF line keeps its ending.
    let planted = plant("{\r\n\r\n\tx();\r\n}", 0, "\n").unwrap();
    assert_eq!(planted.text, "{\r\n\r\n\tx();\r\n\r\n}");
    assert_eq!((planted.at, planted.width), (Pos(3, 0), 4));
}

/// The outcome of group J's formatting scenarios against `formatter`, which
/// answers each request.
fn group_j(formatter: impl FnMut(&str, &Value) -> Value + Send + 'static) -> Vec<ScenarioResult> {
    let capabilities = json!({"documentFormattingProvider": true,
        "documentRangeFormattingProvider": true,
        "documentOnTypeFormattingProvider": {"firstTriggerCharacter": ";",
            "moreTriggerCharacter": ["}"]}});
    group('J', capabilities, formatter)
}

/// J1's planted line is the first `;` line after an ending line, line 1. J3
/// plants at or after the local use, so restore the line identified by the
/// request position.
#[test]
fn formatting_scenarios_pass_a_right_formatter_and_fail_a_silent_one() {
    let mut calls = 0;
    let mut ranged = false;
    let results = group_j(move |method, params| match method {
        "textDocument/formatting" => {
            calls += 1;
            // J1 asks about two files, the same one here, twice each; J4
            // formats once untimed and expects nothing from the second.
            match calls {
                1 | 3 => json!([edit((1, 0), (1, 7), "")]),
                _ => json!([]),
            }
        }
        "textDocument/rangeFormatting" if !ranged => {
            ranged = true;
            json!([edit((10, 0), (10, 7), "")])
        }
        "textDocument/onTypeFormatting" => {
            let line = params["position"]["line"].as_u64().unwrap() as u32;
            match params["ch"].as_str() {
                Some(";") => json!([edit((line, 0), (line, 7), "")]),
                _ => {
                    let original = crate::support::TEXT.lines().nth(line as usize).unwrap();
                    let indent = &original[..original.len() - original.trim_start().len()];
                    json!([edit((line, 0), (line, 0), indent)])
                }
            }
        }
        _ => json!([]),
    });
    for id in ["J1", "J4"] {
        assert_eq!(outcomes(&results, id), [Outcome::Passed], "{id}");
    }
    assert_eq!(outcomes(&results, "J2"), [Outcome::Passed]);
    // A newline isn't among this server's triggers.
    assert_eq!(
        outcomes(&results, "J3"),
        [Outcome::Passed, Outcome::NotOffered]
    );

    let results = group_j(|_, _| json!([]));
    for id in ["J1", "J2"] {
        assert_eq!(outcomes(&results, id), [Outcome::Failed], "{id}");
    }
    assert_eq!(
        outcomes(&results, "J3"),
        [Outcome::Failed, Outcome::NotOffered]
    );
    assert_eq!(outcomes(&results, "J4"), [Outcome::Passed]);
}

#[test]
fn a_file_that_formats_again_and_again_is_not_formatted() {
    let results = group_j(|method, _| match method {
        "textDocument/formatting" => json!([edit((0, 0), (0, 0), " ")]),
        _ => Value::Null,
    });
    for id in ["J1", "J4"] {
        assert_eq!(outcomes(&results, id), [Outcome::Failed], "{id}");
    }
    let results = group_j(|_, _| json!([edit((99, 0), (99, 1), "")]));
    for id in ["J1", "J4"] {
        assert_eq!(outcomes(&results, id), [Outcome::Failed], "{id}");
    }
}

#[test]
fn a_group_j_request_the_server_does_not_offer_is_not_offered() {
    let results = group('J', json!({}), |_, _| Value::Null);
    for id in ["J1", "J2", "J3", "J4"] {
        assert_eq!(outcomes(&results, id), [Outcome::NotOffered], "{id}");
    }
}
