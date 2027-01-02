// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The decisions of the answer checks at their edges.

use std::path::PathBuf;

use serde_json::{Value, json};
use vlie_bench_harness::facts::check::*;
use vlie_bench_harness::facts::documents::VarHint;
use vlie_bench_harness::facts::positions::Location;
use vlie_bench_harness::facts::schema::Span;

fn range(l: u32, c: u32, el: u32, ec: u32) -> Value {
    json!({"start": {"line": l, "character": c}, "end": {"line": el, "character": ec}})
}

#[test]
fn a_file_uri_decodes_only_complete_hex_escapes() {
    for (uri, path) in [
        ("file:///a/b", Some("/a/b")),
        ("file://localhost/a", Some("/a")),
        ("file:///%41%7a", Some("/Az")),
        ("file:///a%2", Some("/a%2")),
        ("file:///a%", Some("/a%")),
        ("file:///a%zz", Some("/a%zz")),
        ("file:///a%+5", Some("/a%+5")),
        ("file:///a%C3%A9", Some("/a\u{e9}")),
        ("file:///a%ff", None),
        ("untitled:a", None),
        ("/a/b", None),
    ] {
        assert_eq!(uri_path(uri), path.map(PathBuf::from), "{uri}");
    }
}

#[test]
fn a_location_in_an_unreadable_shape_matches_nothing() {
    let expected = Location {
        file: PathBuf::from("/p/A.java"),
        range: Span(1, 4, 1, 5),
    };
    let uri = "file:///p/A.java";
    for (answer, matches) in [
        (
            json!({"targetUri": uri, "targetRange": range(1, 0, 2, 0)}),
            true,
        ),
        (json!({"targetUri": uri}), false),
        (json!({"uri": uri}), false),
        (json!({"range": range(1, 4, 1, 5)}), false),
        (json!({"uri": "jdt:x", "range": range(1, 4, 1, 5)}), false),
        (json!({"uri": uri, "range": {"start": {"line": 1}}}), false),
        (
            json!({"uri": uri, "range": range(1, 4, 1, 5).as_object().map(|_|
                json!({"start": {"line": 4_294_967_296u64, "character": 4},
                    "end": {"line": 1, "character": 5}}))}),
            false,
        ),
        (json!("file:///p/A.java"), false),
        (json!([1, {"uri": uri, "range": range(1, 4, 1, 5)}]), true),
    ] {
        assert_eq!(location_matches(&answer, &expected), matches, "{answer}");
    }
}

#[test]
fn nothing_expected_is_found_in_any_answer() {
    let found = locations_contain(&Value::Null, &[]);
    assert_eq!((found.passed, found.count), (true, 0));
}

#[test]
fn a_label_ends_at_its_first_non_identifier_character() {
    for (label, name) in [
        ("  length()", "length"),
        ("@@Nn(int)", "Nn"),
        ("a_b$c: int", "a_b$c"),
        ("h\u{e9}<T>", "h\u{e9}"),
        ("(x)", ""),
        ("", ""),
    ] {
        assert_eq!(bare(label), name, "{label:?}");
    }
}

#[test]
fn only_an_error_in_a_diagnostic_list_counts() {
    let error = json!({"range": range(3, 0, 3, 1), "severity": 1});
    for (answer, errors) in [
        (json!([error]), 1),
        (json!({"items": [error, error]}), 2),
        (json!({"diagnostics": [error]}), 1),
        (json!({"other": [error]}), 0),
        (json!([{"range": range(3, 0, 3, 1)}]), 0),
        (Value::Null, 0),
    ] {
        assert_eq!(error_count(&answer), errors, "{answer}");
        assert_eq!(error_on_line(&answer, 3), errors > 0, "{answer}");
        assert!(!error_on_line(&answer, 2), "{answer}");
    }
    assert!(!error_on_line(&json!([{"severity": 1}]), 0));
}

/// LSP reads an absent active parameter as the first.
#[test]
fn an_absent_active_parameter_is_the_first() {
    let one = json!([{"label": "f(a, b)"}]);
    for (answer, active) in [
        (json!({"signatures": one}), Some(0)),
        (json!({"signatures": one, "activeParameter": null}), Some(0)),
        (json!({"signatures": one, "activeParameter": 1}), Some(1)),
        (
            json!({"signatures": [{"activeParameter": 1}], "activeParameter": 0}),
            Some(1),
        ),
        (
            json!({"signatures": [{"activeParameter": 1}], "activeSignature": 9}),
            Some(1),
        ),
        (json!({"signatures": []}), None),
        (json!({"activeParameter": 0}), None),
        (Value::Null, None),
    ] {
        for index in [0, 1] {
            assert_eq!(
                active_parameter_is(&answer, index),
                active == Some(index),
                "{answer} at {index}"
            );
        }
    }
}

#[test]
fn a_signature_label_names_a_whole_word() {
    for (label, names) in [
        ("get(int)", true),
        ("E get()", true),
        ("List.get", true),
        ("forget()", false),
        ("getter()", false),
        ("get_()", false),
        ("$get()", false),
    ] {
        let answer = json!({"signatures": [{"label": label}]});
        assert_eq!(signature_names(&answer, "get"), names, "{label}");
    }
}

#[test]
fn type_tokens_drop_qualifiers_and_annotations() {
    for (text, tokens) in [
        ("java.lang.@p.T.Nn String", "String"),
        ("java.lang.String @p.T.Nn []", "String [ ]"),
        (
            "@Nn(value = \"(\") List<@a.Nn(1) String>",
            "List < String >",
        ),
        ("a.Outer<a.B>.Inner", "Outer < B > Inner"),
        ("int...", "int [ ]"),
        ("@Nn", ""),
        (". x", "x"),
    ] {
        assert_eq!(type_tokens(text).join(" "), tokens, "{text}");
    }
}

#[test]
fn a_hover_matches_a_type_whether_or_not_it_shows_annotations() {
    for shown in ["@Nn String f()", "String f()"] {
        let hover = json!({"contents": shown});
        assert!(hover_contains(&hover, "java.lang.@p.Nn String"), "{shown}");
        assert!(!hover_contains(&hover, "java.lang.Integer"), "{shown}");
    }
    assert!(!hover_contains(&json!({"contents": "x"}), ""));
    assert!(!hover_contains(&json!({"contents": 1}), "x"));
    assert!(!hover_contains(
        &json!({"contents": {"kind": "markdown"}}),
        "x"
    ));
}

#[test]
fn a_local_or_nested_supertype_is_named_by_its_simple_name() {
    let answer = json!([{"name": "Base"}]);
    for (binary, passes) in [
        ("p.Base", true),
        ("p.Outer$Base", true),
        ("p.Outer$1Base", true),
        ("p.Base$Other", false),
    ] {
        let found = supertypes_contain(&answer, &[binary.to_string()]);
        assert_eq!(found.passed, passes, "{binary}");
    }
}

#[test]
fn missing_symbols_keep_the_expected_order_and_spelling() {
    let answer = json!([{"name": "b()", "children": [{"name": "d"}]}, {"kind": 1}]);
    let names: Vec<String> = ["c", "b", "a", "d"].map(str::to_string).to_vec();
    assert_eq!(missing_symbols(&answer, &names), ["c", "a"]);
    assert_eq!(missing_symbols(&json!({"name": "c"}), &names), names);
}

#[test]
fn a_highlight_covers_a_range_that_starts_inside_it() {
    let expected = [Span(1, 4, 1, 5), Span(2, 0, 2, 1)];
    let both = json!([{"range": range(1, 0, 1, 9)}, {"range": range(2, 0, 2, 1)}, {}]);
    let one = json!([{"range": range(1, 4, 1, 5)}]);
    for (answer, passed, count) in [(both, true, 2), (one, false, 1), (Value::Null, false, 0)] {
        let found = highlights_cover(&answer, &expected);
        assert_eq!((found.passed, found.count), (passed, count), "{answer}");
    }
}

#[test]
fn an_incoming_call_without_a_readable_caller_counts_for_nothing() {
    let answer = json!([
        {"from": {}, "fromRanges": [range(1, 0, 1, 1)]},
        {"from": {"uri": "jdt:x"}, "fromRanges": [range(1, 0, 1, 1)]},
        {"from": {"uri": "file:///p/A.java"}},
        {"from": {"uri": "file:///p/A.java"}, "fromRanges": [1, range(2, 0, 2, 1)]},
    ]);
    let expected = [Location {
        file: PathBuf::from("/p/A.java"),
        range: Span(2, 0, 2, 1),
    }];
    let found = incoming_calls_contain(&answer, &expected);
    assert_eq!((found.passed, found.count), (true, 1));
}

/// A link with no target is read from the text its range covers, counted in
/// UTF-16 units.
#[test]
fn a_links_range_is_read_in_utf_16_units() {
    let text = "a\n// \u{1F600} http://x\r\nz";
    for (at, passes) in [
        (range(1, 6, 1, 14), true),
        (range(1, 4, 1, 14), false),
        (range(1, 6, 1, 99), false),
        (range(9, 0, 9, 1), false),
        (range(1, 14, 1, 6), false),
    ] {
        let found = links_match(&json!([{"range": at}]), text, &["http://x".to_string()]);
        assert_eq!(found.passed, passes, "{at}");
    }
    let last = links_match(
        &json!([{"range": range(2, 0, 2, 1)}]),
        text,
        &["z".to_string()],
    );
    assert!(last.passed, "the end of the last line");
}

#[test]
fn a_url_written_twice_needs_two_links() {
    let urls = ["http://a", "http://a/", "http://b"].map(str::to_string);
    let link = |u: &str| json!({"target": u});
    let right = json!([link("http://b"), link("http://a"), link("http://a")]);
    let wrong = json!([link("http://b"), link("http://b"), link("http://a")]);
    assert!(links_match(&right, "", &urls).passed);
    assert!(!links_match(&wrong, "", &urls).passed);
}

#[test]
fn a_hint_without_a_position_or_a_readable_label_covers_nothing() {
    let expected = [VarHint {
        line: 0,
        type_name: "A".into(),
    }];
    for answer in [
        json!([{"label": "A"}]),
        json!([{"position": {"line": 0, "character": 0}}]),
        json!([{"position": {"line": 0, "character": 0}, "label": 1}]),
        json!([{"position": {"line": 0, "character": 0}, "label": [{"tooltip": "A"}]}]),
    ] {
        assert!(!hints_cover(&answer, &expected).passed, "{answer}");
    }
    assert!(hints_cover(&Value::Null, &[]).passed);
}

#[test]
fn an_inline_value_states_its_name_or_covers_it() {
    let crlf = inline_values_cover(
        &json!([{"range": range(0, 3, 0, 5)}]),
        "ab cd\r\n",
        &["cd".to_string()],
    );
    assert!(crlf.passed);
    let beyond = inline_values_cover(
        &json!([{"range": range(0, 3, 0, 6)}]),
        "ab cd\r\n",
        &["cd".to_string()],
    );
    assert!(!beyond.passed);
    let text = "ab cd";
    let names = ["cd".to_string()];
    for (entry, covers) in [
        (
            json!({"variableName": "cd", "range": range(0, 0, 0, 2)}),
            true,
        ),
        (
            json!({"variableName": "ab", "range": range(0, 3, 0, 5)}),
            false,
        ),
        (json!({"expression": "cd"}), true),
        (json!({"text": "cd = 1", "variableName": "ab"}), true),
        (json!({"range": range(0, 3, 0, 5)}), true),
        (json!({"range": range(0, 2, 0, 5)}), false),
        (json!({}), false),
    ] {
        let found = inline_values_cover(&json!([entry]), text, &names);
        assert_eq!(found.passed, covers, "{entry}");
    }
}

#[test]
fn the_slash_before_a_drive_letter_is_not_part_of_the_path() {
    for (uri, path) in [
        ("file:///C:/src/A.java", "C:/src/A.java"),
        ("file:///c%3A/src/A.java", "c:/src/A.java"),
        ("file:///C/src/A.java", "/C/src/A.java"),
        ("file:///1:/src/A.java", "/1:/src/A.java"),
    ] {
        assert_eq!(
            vlie_bench_harness::facts::check::uri_path(uri),
            Some(std::path::PathBuf::from(path)),
            "input: {uri:?}"
        );
    }
}
