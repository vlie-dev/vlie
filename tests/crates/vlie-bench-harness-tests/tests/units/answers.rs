// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use serde_json::Value;
use std::path::{Path, PathBuf};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::lsp_client::answers::{
    abbreviation, apply_edits, apply_token_delta, apply_workspace_edit, decode_tokens, edits_for,
    first_uri, lsp_range, offset, position, uri_kind, uri_names_class,
};

fn edit(l: u32, c: u32, el: u32, ec: u32, new_text: &str) -> Value {
    json!({"range": lsp_range(Pos(l, c), Pos(el, ec)), "newText": new_text})
}

#[test]
fn an_offset_counts_utf16_columns_and_clamps_at_the_line_end() {
    let text = "ab\r\n\u{1F600}x\nlast";
    assert_eq!(offset(text, Pos(0, 1)), Some(1));
    assert_eq!(offset(text, Pos(0, 9)), Some(2));
    assert_eq!(offset(text, Pos(1, 2)), Some(8));
    assert_eq!(offset(text, Pos(2, 4)), Some(text.len()));
    assert_eq!(offset(text, Pos(3, 0)), None);
    assert_eq!(position(text, 8), Pos(1, 2));
}

#[test]
fn text_edits_apply_against_the_original_text() {
    let text = "class A {\n  int x;\n}\n";
    let edits = [
        edit(1, 0, 1, 2, "    "),
        edit(0, 6, 0, 7, "B"),
        edit(2, 1, 2, 1, " // end"),
    ];
    assert_eq!(
        apply_edits(text, &edits).as_deref(),
        Some("class B {\n    int x;\n} // end\n")
    );
    let inserts = [edit(0, 0, 0, 0, "a"), edit(0, 0, 0, 0, "b")];
    assert_eq!(apply_edits("x", &inserts).as_deref(), Some("abx"));
    let overlapping = [edit(0, 0, 0, 3, ""), edit(0, 2, 0, 4, "")];
    assert_eq!(apply_edits("abcdef", &overlapping), None);
    assert_eq!(apply_edits("x", &[edit(4, 0, 4, 1, "")]), None);
}

#[test]
fn a_workspace_edit_applies_to_each_file_it_names() {
    let answer = json!({
        "changes": {"file:///p/A.java": [edit(0, 4, 0, 5, "y")]},
        "documentChanges": [{"textDocument": {"uri": "file:///p/B.java", "version": 3},
            "edits": [edit(1, 0, 1, 1, "y")]}, {"kind": "create", "uri": "file:///p/C.java"}],
    });
    let read = |p: &Path| match p.to_str()? {
        "/p/A.java" => Some("int x;".to_string()),
        "/p/B.java" => Some("f(\nx);".to_string()),
        _ => None,
    };
    let applied = apply_workspace_edit(&answer, read).unwrap();
    assert_eq!(
        applied,
        vec![
            (PathBuf::from("/p/A.java"), "int y;".to_string()),
            (PathBuf::from("/p/B.java"), "f(\ny);".to_string()),
        ]
    );
    assert_eq!(edits_for(&answer, Path::new("/p/B.java")).len(), 1);
    let unreadable = json!({"changes": {"file:///p/Z.java": [edit(0, 0, 0, 0, "")]}});
    assert_eq!(apply_workspace_edit(&unreadable, read), None);
}

#[test]
fn a_token_delta_applies_to_the_previous_data() {
    let previous = [0, 0, 3, 1, 0, 1, 2, 4, 2, 0];
    let edits = [
        json!({"start": 5, "deleteCount": 5, "data": [2, 0, 1, 1, 0]}),
        json!({"start": 0, "deleteCount": 0, "data": [0, 0, 1, 0, 0]}),
    ];
    assert_eq!(
        apply_token_delta(&previous, &edits),
        Some(vec![0, 0, 1, 0, 0, 0, 0, 3, 1, 0, 2, 0, 1, 1, 0])
    );
    let past = [json!({"start": 8, "deleteCount": 5})];
    assert_eq!(apply_token_delta(&previous, &past), None);
    assert_eq!(
        decode_tokens(&previous),
        Some(vec![(0, 0, 3, 1, 0), (1, 2, 4, 2, 0)])
    );
    assert_eq!(
        decode_tokens(&[0, 4, 1, 0, 0, 0, 3, 1, 0, 0]),
        Some(vec![(0, 4, 1, 0, 0), (0, 7, 1, 0, 0)])
    );
    assert_eq!(decode_tokens(&[0, 1]), None);
}

#[test]
fn an_abbreviation_is_the_capital_letters() {
    assert_eq!(abbreviation("ObjectMapper").as_deref(), Some("OM"));
    assert_eq!(abbreviation("JsonParserBase").as_deref(), Some("JPB"));
    assert_eq!(abbreviation("Util"), None);
}

#[test]
fn a_definition_uri_names_its_class_and_kind() {
    let jdt = "jdt://contents/jackson-core-2.18.jar/com.fasterxml.jackson.core/\
               JsonParser.class?=jackson-databind/%5C/m2";
    let source = "file:///home/u/.cache/src/com/fasterxml/jackson/core/JsonParser.java";
    let decompiled = "file:///tmp/decompiled/java/util/Map.class";
    assert!(uri_names_class(
        jdt,
        "com.fasterxml.jackson.core.JsonParser"
    ));
    assert!(uri_names_class(
        source,
        "com.fasterxml.jackson.core.JsonParser$Feature"
    ));
    assert!(uri_names_class(decompiled, "java.util.Map"));
    assert!(uri_names_class(
        "jdt://java%2Futil/Map.class",
        "java.util.Map"
    ));
    assert!(!uri_names_class(source, "com.fasterxml.jackson.core.Json"));
    assert!(!uri_names_class(decompiled, "java.lang.Map"));
    // `HashMap` ends in `Map`, and no class at all is in every name.
    let longer = "file:///tmp/decompiled/java/util/HashMap.class";
    assert!(!uri_names_class(longer, "java.util.Map"));
    assert!(!uri_names_class(source, ""));
    assert_eq!(uri_kind(jdt), "jdt");
    assert_eq!(uri_kind(source), "file .java");
    assert_eq!(uri_kind(decompiled), "file .class");
    assert_eq!(
        first_uri(&json!([{"targetUri": "jdt://x", "targetRange": {}}])),
        Some("jdt://x")
    );
}

#[test]
fn a_hostile_token_delta_or_token_data_is_refused() {
    let previous = [0, 0, 3, 1, 0];
    for delta in [
        json!({"start": u64::MAX, "deleteCount": 1}),
        json!({"start": 1, "deleteCount": u64::MAX}),
        json!({"start": 0}),
        json!({"deleteCount": 0}),
        json!({"start": 0, "deleteCount": 0, "data": [-1]}),
        json!({"start": 0, "deleteCount": 0, "data": 1}),
    ] {
        assert_eq!(
            apply_token_delta(&previous, std::slice::from_ref(&delta)),
            None,
            "{delta}"
        );
    }
    let overlapping = [
        json!({"start": 0, "deleteCount": 3}),
        json!({"start": 2, "deleteCount": 1}),
    ];
    assert_eq!(apply_token_delta(&previous, &overlapping), None);
    let max = u64::MAX;
    assert_eq!(decode_tokens(&[1, 0, 1, 0, 0, max, 0, 1, 0, 0]), None);
    assert_eq!(decode_tokens(&[0, 1, 1, 0, 0, 0, max, 1, 0, 0]), None);
    assert_eq!(decode_tokens(&[]), Some(Vec::new()));
}

#[test]
fn a_text_edit_that_names_no_valid_span_applies_to_nothing() {
    let reversed = edit(0, 2, 0, 1, "");
    let no_text = json!({"range": lsp_range(Pos(0, 0), Pos(0, 1))});
    let no_range = json!({"newText": "x"});
    let number = json!({"range": lsp_range(Pos(0, 0), Pos(0, 1)), "newText": 1});
    for bad in [reversed, no_text, no_range, number] {
        assert_eq!(
            apply_edits("abc", std::slice::from_ref(&bad)),
            None,
            "{bad}"
        );
    }
    let snippet = json!({"range": lsp_range(Pos(0, 0), Pos(0, 1)), "snippet": {"value": "z"}});
    assert_eq!(apply_edits("abc", &[snippet]).as_deref(), Some("zbc"));
}
