// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_bench_harness::facts::check::{
    find_item, hover_names_target, is_incomplete, listed_after_prefix, resolves_with_import,
};
use vlie_bench_harness::facts::import_removal;
use vlie_bench_harness::facts::positions::{Expected, Location, Target};
use vlie_bench_harness::facts::schema::{Pos, Span};
use vlie_bench_harness::java_source::{is_lone_import, statement_end};
use vlie_bench_harness::lsp_client::text::{
    char_before, is_written, keystroke, line_insertion, line_text, offset, pos_of, prefix, replace,
    utf16_len,
};
use vlie_bench_harness::lsp_client::{sync_kind, trigger_context};

#[test]
fn a_keystroke_inserts_after_the_typed_characters_in_utf16_units() {
    let at = Pos(3, 10);
    assert_eq!(keystroke(at, "size", 1), (Pos(3, 10), "s".to_string()));
    assert_eq!(keystroke(at, "size", 3), (Pos(3, 12), "z".to_string()));
    // A character outside the basic plane takes two UTF-16 units.
    assert_eq!(keystroke(at, "𝒳ab", 2), (Pos(3, 12), "a".to_string()));
    assert_eq!(keystroke(at, "éab", 3), (Pos(3, 12), "b".to_string()));
}

#[test]
fn typing_a_name_back_after_deleting_it_restores_the_text() {
    let text = "class A {\n  void f() { list.size(); }\n}\n";
    let at = Pos(1, 18);
    let mut edited = replace(text, at, at.shifted(utf16_len("size")), "").unwrap();
    assert_eq!(edited, "class A {\n  void f() { list.(); }\n}\n");
    for k in 1..=3 {
        let (insert_at, key) = keystroke(at, "size", k);
        edited = replace(&edited, insert_at, insert_at, &key).unwrap();
    }
    assert_eq!(edited, "class A {\n  void f() { list.siz(); }\n}\n");
    let cursor = at.shifted(3);
    assert_eq!(replace(&edited, cursor, cursor, "e").unwrap(), text);
}

#[test]
fn an_offset_counts_utf16_units_and_rejects_a_position_past_the_line() {
    let text = "ab\n𝒳c\n";
    assert_eq!(offset(text, Pos(0, 2)), Some(2));
    assert_eq!(offset(text, Pos(1, 2)), Some(7));
    assert_eq!(offset(text, Pos(1, 3)), Some(8));
    assert_eq!(offset(text, Pos(0, 3)), None);
    assert_eq!(pos_of(text, 7), Pos(1, 2));
}

#[test]
fn the_context_requeries_an_incomplete_list_and_names_a_listed_trigger() {
    let triggers = vec![".".to_string(), "@".to_string()];
    assert_eq!(
        trigger_context(Some('.'), &triggers, false),
        json!({"triggerKind": 2, "triggerCharacter": "."})
    );
    assert_eq!(
        trigger_context(Some(':'), &triggers, false),
        json!({"triggerKind": 1})
    );
    assert_eq!(
        trigger_context(Some('.'), &triggers, true),
        json!({"triggerKind": 3})
    );
    assert_eq!(trigger_context(None, &[], false), json!({"triggerKind": 1}));
}

#[test]
fn a_statement_ends_at_its_first_semicolon_outside_brackets_and_strings() {
    let text = "a.b(x -> { y(); }, \";\") // ;\n  .c();\nd;";
    let end = statement_end(text, 0).unwrap();
    assert_eq!(&text[end - 3..=end], "c();");
    assert_eq!(statement_end("{ f(a.b) }", 6), None);
}

/// REQ-4012: a select inside a call's parentheses ends where the call's
/// statement does, and one in a `for` header has no statement end.
#[test]
fn a_select_inside_parentheses_ends_with_its_statement() {
    let text = "{\n  g(f(a.b), c);\n}";
    let end = statement_end(text, text.find("b)").unwrap()).unwrap();
    assert_eq!(&text[end - 1..=end], ");");
    assert_eq!(end, text.find(");").unwrap() + 1);
    let header = "{\n  for (int i = 0; i < a.n; i++) {\n    x();\n  }\n}";
    assert_eq!(statement_end(header, header.find("n;").unwrap()), None);
}

/// REQ-4008: a resolve check asks again as the label's prefix is typed
/// until the list holds the label, so a list cut by ranking measures no
/// resolve failure.
#[test]
fn resolve_asks_after_a_prefix_that_keeps_the_label_listed() {
    let members = ["equals", "getA", "getB", "getC", "getZ", "hashCode"];
    let mut asked = Vec::new();
    let found = listed_after_prefix("getZ", |k| {
        asked.push(k);
        let typed = prefix("getZ", k);
        let items: Vec<Value> = members
            .iter()
            .filter(|m| m.starts_with(&typed))
            .take(3)
            .map(|m| json!({"label": m}))
            .collect();
        Some(json!({"isIncomplete": true, "items": items}))
    });
    assert_eq!(found, Some((4, json!({"label": "getZ"}))));
    assert_eq!(asked, [0, 1, 2, 3, 4]);
    let found = listed_after_prefix("equals", |_| Some(json!([{"label": "equals"}])));
    assert_eq!(found.map(|(k, _)| k), Some(0));
    assert_eq!(listed_after_prefix("gone", |_| Some(json!([]))), None);
}

#[test]
fn a_sync_kind_reads_from_a_number_or_options() {
    assert_eq!(sync_kind(&json!({"textDocumentSync": 1})), 1);
    assert_eq!(sync_kind(&json!({"textDocumentSync": {"change": 2}})), 2);
    assert_eq!(sync_kind(&json!({})), 0);
}

#[test]
fn an_item_naming_the_package_wins_and_its_import_edit_is_found() {
    let answer = json!({"isIncomplete": true, "items": [
        {"label": "List", "detail": "java.awt"},
        {"label": "List", "detail": "java.util",
         "additionalTextEdits": [{"newText": "import java.util.List;\n"}]},
    ]});
    let item = find_item(&answer, "List", "java.util").unwrap();
    assert!(resolves_with_import(&item, &Value::Null, "java.util"));
    assert!(!resolves_with_import(
        &answer["items"][0],
        &Value::Null,
        "java.util"
    ));
    assert!(is_incomplete(&Ok(answer)));
}

fn used_at(line: u32) -> Location {
    Location {
        file: "/p/A.java".into(),
        range: Span(line, 8, line, 12),
    }
}

fn imported(class: Option<&str>, uses: Vec<Location>) -> Expected {
    Expected::Target(Target {
        name: "List".to_string(),
        location: None,
        class_name: class.map(str::to_string),
        type_text: None,
        occurrences: uses,
    })
}

#[test]
fn a_statement_end_is_not_taken_from_inside_a_literal_or_a_comment() {
    for ending in ["\n", "\r\n"] {
        let text = format!("a.b + \"bad\\{ending}valid;");
        assert_eq!(statement_end(&text, 2), text.find(';'));
    }
    let unicode = "a.b + \"\\é\";";
    assert_eq!(statement_end(unicode, 2), unicode.find(';'));
    for (text, end) in [
        ("a.b(';', x);", Some(11)),
        ("a.b(\"\\\";\");", Some(10)),
        ("a.b /* ; */ ;", Some(12)),
        ("a.b // ;\n;", Some(9)),
        // A text block's lines are part of the literal, quotes and all.
        ("a.b + \"\"\"\n  x;\n  \\\"\"\" ;\n  \"\"\";", Some(29)),
        ("a.b + \"\"\"\n  x;", None),
        ("a.b /* ;", None),
        ("a.b // ;", None),
        ("a.b }", None),
        ("a.b", None),
    ] {
        assert_eq!(statement_end(text, 2), end, "{text:?}");
    }
}

#[test]
fn a_resolve_passes_with_a_label_or_an_import_of_the_package() {
    for (resolved, passes) in [
        (json!({"label": "size"}), true),
        (json!({"label": 1}), false),
        (json!({}), false),
        (Value::Null, false),
    ] {
        assert_eq!(
            vlie_bench_harness::facts::check::completion_label(&resolved),
            passes,
            "{resolved}"
        );
    }
    let import = |text: &str| json!({"additionalTextEdits": [{"newText": text}]});
    let none = json!({"label": "List"});
    for (resolved, listed, passes) in [
        (import("import java.util.List;\n"), none.clone(), true),
        (none.clone(), import("import java.util.List;\n"), true),
        (import("import java.awt.List;\n"), none.clone(), false),
        // The package without an import declaration adds no import.
        (import("java.util.List"), none.clone(), false),
        (none.clone(), none, false),
    ] {
        assert_eq!(
            resolves_with_import(&resolved, &listed, "java.util"),
            passes,
            "{resolved} listed as {listed}"
        );
    }
}

#[test]
fn a_hover_on_a_jdk_type_names_the_type() {
    let used = imported(Some("java.util.List"), Vec::new());
    for (answer, passes) in [
        (json!({"contents": "interface java.util.List<E>"}), true),
        (
            json!({"contents": {"kind": "markdown", "value": "List<String> x"}}),
            true,
        ),
        (json!({"contents": "ArrayList"}), false),
        (json!({"contents": ""}), false),
        (Value::Null, false),
    ] {
        assert_eq!(hover_names_target(&answer, &used), passes, "{answer}");
    }
    let named = json!({"contents": "List"});
    assert!(!hover_names_target(&named, &Expected::Empty));
}

#[test]
fn an_import_removal_asks_at_the_first_use_below_the_import() {
    let expected = imported(
        Some("java.util.List"),
        vec![
            Location {
                file: "/p/Other.java".into(),
                range: Span(3, 0, 3, 4),
            },
            used_at(7),
            used_at(1),
        ],
    );
    let removal = import_removal(&expected, std::path::Path::new("/p/A.java"), 2).unwrap();
    // The removed line moves the use on line 7 to line 6.
    assert_eq!(
        (removal.name, removal.package, removal.cursor),
        ("List", "java.util", Pos(6, 12))
    );
    assert_eq!(
        import_removal(&expected, std::path::Path::new("/p/A.java"), 7),
        None
    );
    assert_eq!(
        import_removal(&Expected::Empty, std::path::Path::new("/p/A.java"), 0),
        None
    );
    let unnamed = imported(None, vec![used_at(3)]);
    assert_eq!(
        import_removal(&unnamed, std::path::Path::new("/p/A.java"), 0)
            .unwrap()
            .package,
        ""
    );
}

#[test]
fn only_a_line_of_one_import_is_removed() {
    for (line, lone) in [
        ("import java.util.List;", true),
        ("  import static a.B.c;  \r", true),
        ("import a.B; import c.D;", false),
        ("import a.B", false),
        ("imports.add(x);", false),
        ("// import a.B;", false),
        ("", false),
    ] {
        assert_eq!(is_lone_import(line), lone, "{line:?}");
    }
}

#[test]
fn a_line_is_inserted_with_the_indentation_of_its_statement() {
    let text = "{\n    return;\n\tx; y;\n}";
    for (at, line, inserted, end) in [
        (Pos(1, 4), "foo;", "foo;\n    ", Pos(2, 4)),
        (Pos(2, 1), "", "\n\t", Pos(3, 1)),
        // Text before the position leaves no indentation to copy.
        (Pos(2, 4), "z;", "z;\n", Pos(3, 0)),
        (Pos(1, 6), "z;", "z;\n", Pos(2, 0)),
    ] {
        assert_eq!(
            line_insertion(text, at, line),
            Some((inserted.to_string(), end)),
            "{at:?}"
        );
    }
    assert_eq!(line_insertion(text, Pos(9, 0), "z;"), None);
    assert_eq!(line_insertion(text, Pos(u32::MAX, 0), "z;"), None);
}

#[test]
fn the_text_around_a_position_is_read_by_utf16_columns() {
    let text = "𝒳.a\nb\n";
    assert_eq!(char_before(text, Pos(0, 3)), Some('.'));
    assert_eq!(char_before(text, Pos(1, 0)), Some('\n'));
    assert_eq!(char_before(text, Pos(0, 0)), None);
    assert_eq!(char_before(text, Pos(5, 0)), None);
    assert_eq!(line_text(text, 0), Some("𝒳.a"));
    assert_eq!(line_text(text, 1), Some("b"));
    assert_eq!(line_text(text, 2), Some(""));
    assert_eq!(line_text(text, 3), None);
    assert_eq!(line_text("abc\r\n", 0), Some("abc"));
    assert_eq!(offset("abc\r\n", Pos(0, 4)), None);
    for (at, name, written) in [
        (Pos(0, 3), "a", true),
        (Pos(0, 3), "b", false),
        (Pos(0, 3), "ab", false),
        (Pos(1, 0), "b", true),
        (Pos(4, 0), "b", false),
    ] {
        assert_eq!(is_written(text, at, name), written, "{name} at {at:?}");
    }
}

#[test]
fn a_replacement_rejects_a_reversed_range_and_one_outside_the_text() {
    assert_eq!(replace("abc", Pos(0, 2), Pos(0, 1), "x"), None);
    assert_eq!(replace("abc", Pos(0, 1), Pos(1, 0), "x"), None);
    assert_eq!(replace("abc", Pos(0, 1), Pos(0, 1), "x").unwrap(), "axbc");
}
