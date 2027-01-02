// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The decisions of the edit scenarios that take a value: positions,
//! edits, capabilities and the text they plant or paste.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::{Value, json};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_servers::servers::scenarios::edits::{
    Doc, NEW_BUFFER_ERROR_LINE, NEW_BUFFER_USE_LINE, differing, error_lines, identifier_at,
    new_buffer_text, offers_workspace_diagnostics, offset_at, parameter_insertion, paste_block,
    position_at, save_options, sync_kinds,
};
use vlie_bench_servers_tests::registration;

#[test]
fn an_offset_counts_utf16_columns_and_ends_at_the_line_break() {
    let text = "ab\nx\u{1F600}y\r\n\u{e9}z\n";
    for (line, character, offset) in [
        (0, 0, Some(0)),
        (0, 2, Some(2)),
        (0, 99, Some(2)),
        (1, 1, Some(4)),
        // Inside the surrogate pair, the column goes past the character.
        (1, 2, Some(8)),
        (1, 3, Some(8)),
        (1, 4, Some(9)),
        // A column past a CRLF line ends before the carriage return.
        (1, 99, Some(9)),
        (2, 1, Some(13)),
        // The empty line a final line break leaves, and none after it.
        (3, 0, Some(text.len())),
        (3, 5, Some(text.len())),
        (4, 0, None),
    ] {
        assert_eq!(
            offset_at(text, line, character),
            offset,
            "{line}:{character}"
        );
    }
    assert_eq!(offset_at("", 0, 0), Some(0));
    assert_eq!(offset_at("", 1, 0), None);
}

#[test]
fn a_position_counts_the_utf16_units_since_the_line_start() {
    let text = "ab\nx\u{1F600}y\n\u{e9}z";
    for (offset, position) in [
        (0, (0, 0)),
        (2, (0, 2)),
        (3, (1, 0)),
        (8, (1, 3)),
        (10, (2, 0)),
        (12, (2, 1)),
        (13, (2, 2)),
    ] {
        assert_eq!(position_at(text, offset), position, "offset {offset}");
    }
}

#[test]
fn the_differing_part_leaves_the_common_ends_on_character_boundaries() {
    for (old, new, expected) in [
        ("same", "same", (4, 4, 4)),
        ("", "", (0, 0, 0)),
        ("", "ab", (0, 0, 2)),
        ("ab", "", (0, 2, 0)),
        ("ab", "abc", (2, 2, 3)),
        ("ab", "cab", (0, 0, 1)),
        // The suffix never overlaps the prefix.
        ("aaa", "aa", (2, 3, 2)),
        ("aa", "aaa", (2, 2, 3)),
        ("abc", "xyz", (0, 3, 3)),
        // The characters share their first byte, then their last.
        ("x\u{e9}y", "x\u{e8}y", (1, 3, 3)),
        ("x\u{e9}y", "x\u{a9}y", (1, 3, 3)),
    ] {
        assert_eq!(differing(old, new), expected, "{old:?} -> {new:?}");
    }
}

#[test]
fn an_identifier_ends_at_its_first_other_character() {
    for (text, at, name) in [
        ("x.size()", 2, "size"),
        ("x.$a_1;", 2, "$a_1"),
        ("x.caf\u{e9} + 1", 2, "caf\u{e9}"),
        ("x.end", 2, "end"),
        ("x.()", 2, ""),
        ("x", 1, ""),
    ] {
        assert_eq!(identifier_at(text, at), name, "{text:?} at {at}");
    }
}

fn test_doc(text: &str, full: bool) -> Doc {
    Doc::new(
        "file:///A.java".to_string(),
        PathBuf::from("/A.java"),
        text.to_string(),
        full,
    )
}

fn range(start: (u32, u32), end: (u32, u32)) -> Value {
    json!({"start": {"line": start.0, "character": start.1},
        "end": {"line": end.0, "character": end.1}})
}

#[test]
fn an_incremental_edit_sends_its_range_on_the_old_text() {
    let mut doc = test_doc("a\u{1F600}b\ncd\n", false);
    let changes = doc.edit(5, 8, "X");
    assert_eq!(
        changes,
        json!([{"range": range((0, 3), (1, 1)), "text": "X"}])
    );
    assert_eq!(doc.text(), "a\u{1F600}Xd\n");
    assert_eq!(doc.original(), "a\u{1F600}b\ncd\n");
}

#[test]
fn a_full_edit_sends_the_whole_new_text() {
    let mut doc = test_doc("abc", true);
    assert_eq!(doc.edit(1, 2, ""), json!([{"text": "ac"}]));
    assert_eq!(doc.replace_all("abc"), json!([{"text": "abc"}]));
}

#[test]
fn replacing_the_whole_text_sends_only_what_differs() {
    let mut doc = test_doc("one\ntwo\nthree\n", false);
    let changes = doc.replace_all("one\nTWO!\nthree\n");
    assert_eq!(
        changes,
        json!([{"range": range((1, 0), (1, 3)), "text": "TWO!"}])
    );
    assert_eq!(doc.text(), "one\nTWO!\nthree\n");
}

#[test]
fn an_edit_then_its_undo_returns_to_the_original() {
    let mut doc = test_doc("class A {\n}\n", false);
    doc.edit(10, 10, "  int x;\n");
    let undo = doc.replace_all("class A {\n}\n");
    assert_eq!(undo, json!([{"range": range((1, 0), (2, 0)), "text": ""}]));
    assert_eq!(doc.text(), doc.original());
}

#[test]
fn the_sync_kind_reads_as_a_number_or_an_options_object() {
    for (capabilities, kind) in [
        (json!({"textDocumentSync": 1}), 1),
        (json!({"textDocumentSync": 2}), 2),
        (json!({"textDocumentSync": {"change": 2}}), 2),
        (json!({"textDocumentSync": {"openClose": true}}), 0),
        (json!({"textDocumentSync": -1}), 0),
        (json!({"textDocumentSync": true}), 0),
        (json!({}), 0),
    ] {
        assert_eq!(
            vlie_bench_harness::lsp_client::sync_kind(&capabilities),
            kind,
            "{capabilities}"
        );
    }
}

#[test]
fn an_incremental_server_is_typed_in_both_ways_and_a_full_one_in_one() {
    assert_eq!(sync_kinds(1), vec![true]);
    assert_eq!(sync_kinds(2), vec![false, true]);
    assert!(sync_kinds(0).is_empty());
    assert!(sync_kinds(3).is_empty());
}

#[test]
fn the_save_options_read_whether_the_text_is_wanted() {
    for (save, expected) in [
        (json!(true), Some(false)),
        (json!({}), Some(false)),
        (json!({"includeText": false}), Some(false)),
        (json!({"includeText": true}), Some(true)),
        (json!(false), None),
        (Value::Null, None),
    ] {
        let capabilities = json!({"textDocumentSync": {"change": 2, "save": save}});
        assert_eq!(save_options(&capabilities), expected, "{capabilities}");
    }
    assert_eq!(save_options(&json!({"textDocumentSync": 2})), None);
    assert_eq!(save_options(&json!({})), None);
}

#[test]
fn a_parameter_goes_after_the_paren_with_a_comma_when_needed() {
    let first = "int vlieBenchAdded";
    let more = "int vlieBenchAdded, ";
    for (line, after, insert) in [
        ("void f(int a) {}", "void f(", more),
        ("void f() {}", "void f(", first),
        ("void f( ) {}", "void f(", first),
        ("void f(/* none */) {}", "void f(", first),
        ("void f /* ( */ (int a) {}", "void f /* ( */ (", more),
        ("void f(@A(\"x\") int a) {}", "void f(", more),
    ] {
        let (at, text) = parameter_insertion(line, Pos(0, 5)).unwrap();
        assert_eq!((&line[..at], text.as_str()), (after, insert), "{line}");
    }
    assert_eq!(parameter_insertion("int f;", Pos(0, 4)), None);
    assert_eq!(parameter_insertion("void f() {}", Pos(1, 0)), None);
}

#[test]
fn a_new_buffer_takes_the_package_and_errs_on_its_own_line() {
    for (existing, package) in [
        ("// c\npackage a.b;\nclass T {}\n", "package a.b;"),
        ("package a.b ;\n", "package a.b;"),
        ("package a.b; // c\n", "package a.b;"),
        ("package a.b; class T {}\n", "package a.b;"),
        ("class T {}\n", ""),
    ] {
        let text = new_buffer_text(existing, "N", "T");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], package, "{existing:?}");
        assert_eq!(lines[1], "class N {", "{existing:?}");
        assert_eq!(lines[NEW_BUFFER_USE_LINE as usize], "    T vlieBenchUse;");
        assert_eq!(
            lines[NEW_BUFFER_ERROR_LINE as usize],
            "    int vlieBenchError = \"text\";"
        );
    }
}

fn lines(block: &str) -> Vec<&str> {
    block.lines().collect()
}

#[test]
fn the_paste_block_takes_bodies_in_order_and_pads_to_the_count() {
    let a = "package p;\nclass A {\n  void f() {\n    x();\n  }\n}\n";
    let b = "class B {\r\n  int y;\r\n}\r\n";
    assert_eq!(
        paste_block(&[a, b], 6),
        "  void f() {\n    x();\n  }\n  int y;\n\n\n"
    );
    // A source with no opening brace gives nothing.
    assert_eq!(paste_block(&["package p;\n", b], 1), "  int y;\n");
    assert_eq!(paste_block(&[], 2), "\n\n");
}

#[test]
fn a_cut_block_closes_the_braces_it_leaves_open() {
    let a = "class A {\n  void f() {\n    if (x) {\n      y();\n    }\n  }\n}\n";
    for (count, expected) in [
        (1, vec![""]),
        (2, vec!["  void f() {", "}"]),
        (4, vec!["  void f() {", "    if (x) {", "}", "}"]),
        (
            5,
            vec!["  void f() {", "    if (x) {", "      y();", "    }", "  }"],
        ),
    ] {
        assert_eq!(lines(&paste_block(&[a], count)), expected, "count {count}");
    }
}

/// A brace in a comment or a literal opens nothing, so it neither ends the
/// body early nor leaves a brace to close.
#[test]
fn braces_outside_code_do_not_count_in_a_paste() {
    let a = "class A {\n  String s = \"{\"; // {\n  char c = '}';\n  /* } */\n  int y;\n}\n";
    assert_eq!(
        lines(&paste_block(&[a], 5)),
        [
            "  String s = \"{\"; // {",
            "  char c = '}';",
            "  /* } */",
            "  int y;",
            "",
        ]
    );
}

/// A block cut inside a comment or a text block would comment out the
/// closing braces and the lines after it.
#[test]
fn a_paste_is_never_cut_inside_a_comment_or_a_text_block() {
    for ending in ["\n", "\r\n"] {
        let source = format!("class A {{\n  String s = \"bad\\{ending}  int y;\n}}\n");
        assert_eq!(
            lines(&paste_block(&[&source], 2)),
            ["  String s = \"bad\\", "  int y;"]
        );
    }
    let comment = "class A {\n  int y;\n  /**\n   * doc\n   */\n  int z;\n}\n";
    assert_eq!(lines(&paste_block(&[comment], 3)), ["  int y;", "", ""]);
    assert_eq!(
        lines(&paste_block(&["class A {\n  int y;\n  /* unfinished"], 3)),
        ["  int y;", "", ""]
    );
    let block = "class A {\n  int y;\n  String s = \"\"\"\n      {\n      \"\"\";\n}\n";
    assert_eq!(lines(&paste_block(&[block], 3)), ["  int y;", "", ""]);
    // The braces of the last whole line are the ones closed.
    let open = "class A {\n  void f() {\n  } /*\n  */\n}\n";
    assert_eq!(lines(&paste_block(&[open], 2)), ["  void f() {", "}"]);
    assert_eq!(
        lines(&paste_block(&[open], 3)),
        ["  void f() {", "  } /*", "  */"]
    );
}

/// The class's header is the first line whose code ends in a brace.
#[test]
fn a_comment_ending_in_a_brace_is_no_class_header() {
    let a = "// like {\nclass A { // the type\n  int y;\n}\n";
    assert_eq!(paste_block(&[a], 1), "  int y;\n");
}

#[test]
fn workspace_diagnostics_are_offered_by_the_provider_or_a_registration() {
    let registered = |wanted: bool| {
        [registration(
            "textDocument/diagnostic",
            json!({"identifier": "vlie", "workspaceDiagnostics": wanted}),
        )]
    };
    let advertised = json!({"diagnosticProvider": {"workspaceDiagnostics": true}});
    assert!(offers_workspace_diagnostics(&json!({}), &registered(true)));
    assert!(offers_workspace_diagnostics(&advertised, &[]));
    assert!(!offers_workspace_diagnostics(
        &advertised,
        &registered(false)
    ));
    assert!(!offers_workspace_diagnostics(
        &json!({}),
        &registered(false)
    ));
    assert!(!offers_workspace_diagnostics(
        &json!({"diagnosticProvider": {}}),
        &[]
    ));
    assert!(!offers_workspace_diagnostics(&json!({}), &[]));
}

#[test]
fn error_lines_are_the_start_lines_of_errors_in_a_pull_or_a_push() {
    let diagnostic = |line: u64, severity: Value| {
        json!({"severity": severity, "range": {"start": {"line": line, "character": 0},
            "end": {"line": line + 1, "character": 1}}})
    };
    let items = json!([
        diagnostic(3, json!(1)),
        diagnostic(3, json!(1)),
        diagnostic(4, json!(2)),
        diagnostic(5, Value::Null),
        diagnostic(u64::from(u32::MAX) + 1, json!(1)),
        {"severity": 1},
    ]);
    for answer in [
        json!({"kind": "full", "items": items}),
        json!({"uri": "file:///a", "diagnostics": items}),
    ] {
        assert_eq!(error_lines(&answer), BTreeSet::from([3]), "{answer}");
    }
    assert!(error_lines(&json!({"kind": "unchanged"})).is_empty());
    assert!(error_lines(&Value::Null).is_empty());
}
