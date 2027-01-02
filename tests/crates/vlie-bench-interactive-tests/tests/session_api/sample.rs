// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The requests a session times, what it counts, and the identifiers it asks at.

use serde_json::{Value, json};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_interactive::lsp::Class;
use vlie_bench_interactive::lsp::sample::{
    METHODS, PRIVATE_REFERENCES, Sampled, identifiers, position, sample, word_at,
};

use super::scripted::{Log, answering};

const URI: &str = "file:///Box.java";
const SHORT: &str = "file:///Short.java";
/// Three identifiers: `Box`, `size` and `grow`.
const TEXT: &str = "class Box { int size; void grow() {} }";

fn asked(
    positions: usize,
    private: &[Pos],
    short: Option<&str>,
    checks_only: bool,
) -> (Sampled, Log) {
    let (mut client, log) = answering(|_| Ok(Value::Null));
    let sampled = sample(
        &mut client,
        URI,
        TEXT,
        positions,
        private,
        short,
        checks_only,
    )
    .unwrap();
    (sampled, log)
}

/// A method that takes a document is asked up to five times, and one that
/// takes a position once at each identifier.
#[test]
fn each_shape_is_asked_its_own_number_of_times() {
    for (positions, documents, at) in [(1, 1, 1), (2, 2, 2), (20, 5, 3)] {
        let (sampled, _log) = asked(positions, &[Pos(0, 16)], Some(SHORT), false);
        for (method, expected) in [
            ("textDocument/documentSymbol", documents),
            ("textDocument/inlayHint", documents),
            ("textDocument/hover", at),
            ("textDocument/codeAction", at),
            ("workspace/symbol", at),
            (PRIVATE_REFERENCES, 1),
        ] {
            assert_eq!(
                sampled.samples[method].len(),
                expected,
                "{positions} positions: {method}"
            );
        }
        assert_eq!(sampled.samples.len(), METHODS.len(), "{positions}");
    }
}

/// Each method gets the params its protocol shape has.
#[test]
fn a_request_carries_the_params_of_its_method() {
    let (_, log) = asked(1, &[Pos(0, 16)], Some(SHORT), false);
    let document = json!({"uri": URI});
    let here = json!({"line": 0, "character": 6});
    let zero = json!({"line": 0, "character": 0});
    let whole = json!({"start": zero, "end": {"line": 0, "character": 38}});
    for (method, expected) in [
        (
            "textDocument/documentSymbol",
            json!({"textDocument": document}),
        ),
        (
            "textDocument/hover",
            json!({"textDocument": document, "position": here}),
        ),
        (
            "textDocument/selectionRange",
            json!({"textDocument": document, "positions": [here]}),
        ),
        (
            "textDocument/inlayHint",
            json!({"textDocument": document, "range": whole}),
        ),
        (
            "textDocument/inlineValue",
            json!({"textDocument": document, "range": whole,
                "context": {"frameId": 0, "stoppedLocation": whole}}),
        ),
        (
            "textDocument/codeAction",
            json!({"textDocument": document, "range": {"start": here, "end": here},
                "context": {"diagnostics": []}}),
        ),
        (
            "textDocument/formatting",
            json!({"textDocument": {"uri": SHORT},
                "options": {"tabSize": 4, "insertSpaces": true}}),
        ),
        ("workspace/symbol", json!({"query": "Box"})),
    ] {
        assert_eq!(log.params(method), [expected], "{method}");
    }
    // The private symbol is asked before the workspace request, at the
    // position the facts chose.
    let references = log.params("textDocument/references");
    let at = |position: Value| {
        json!({"textDocument": document, "position": position,
            "context": {"includeDeclaration": false}})
    };
    assert_eq!(
        references,
        [at(json!({"line": 0, "character": 16})), at(here)]
    );
}

/// No document of at most 1,000 lines leaves formatting unasked (REQ-3902),
/// and no private symbol leaves its request unasked (REQ-3900).
#[test]
fn a_request_without_its_subject_is_not_sent() {
    let (sampled, log) = asked(20, &[], None, false);
    assert!(log.params("textDocument/formatting").is_empty());
    assert!(!sampled.samples.contains_key("textDocument/formatting"));
    assert!(!sampled.samples.contains_key(PRIVATE_REFERENCES));
    assert_eq!(sampled.failed_lookups, 0);
    assert_eq!(log.params("textDocument/references").len(), 3);
}

#[test]
fn a_checks_only_sample_marks_presence_without_a_time() {
    let (sampled, _log) = asked(2, &[Pos(0, 16)], Some(SHORT), true);
    assert_eq!(sampled.samples.len(), METHODS.len());
    for (method, samples) in &sampled.samples {
        assert!(samples.iter().all(|&took| took == 0.0), "{method}");
    }
}

/// Hover's answers are timed and its error replies only counted, for a Java
/// and a Kotlin document.
#[test]
fn a_hover_error_is_counted_and_never_timed() {
    for (uri, text) in [
        ("file:///Box.java", "class Box { int size; }"),
        ("file:///Crate.kt", "class Crate { val weight = 1 }"),
    ] {
        for fails in [false, true] {
            let (mut client, _log) = answering(move |request| {
                if fails && request["method"] == "textDocument/hover" {
                    Err(json!({"code": -32603, "message": "failed"}))
                } else {
                    Ok(Value::Null)
                }
            });
            let sampled = sample(&mut client, uri, text, 20, &[], Some(uri), false).unwrap();
            let hover = sampled.samples.get("textDocument/hover").map(Vec::len);
            let errors = sampled.errors.get("textDocument/hover").copied();
            let expected = if fails {
                (None, Some(2))
            } else {
                (Some(2), None)
            };
            assert_eq!((hover, errors), expected, "{uri}, fails: {fails}");
            assert_eq!(sampled.samples["textDocument/definition"].len(), 2, "{uri}");
        }
    }
}

/// A refused `prepareRename` that REQ-1450 permits is an answer to time; any
/// other error is counted.
#[test]
fn only_a_permitted_rename_refusal_is_timed() {
    const PREPARE: &str = "textDocument/prepareRename";
    for (method, code, message, timed) in [
        (PREPARE, -32803, "can't rename a library declaration", true),
        (
            PREPARE,
            -32803,
            "can't rename a library declaration or its override",
            true,
        ),
        (
            PREPARE,
            -32803,
            "can't rename a generated declaration",
            true,
        ),
        (PREPARE, -32803, "can't rename a program's `main`", true),
        (
            PREPARE,
            -32803,
            "can't rename `toString`, which the standard library calls",
            true,
        ),
        (
            PREPARE,
            -32803,
            "can't rename before the workspace is analyzed",
            false,
        ),
        (PREPARE, -32603, "can't rename a library declaration", false),
        (
            "textDocument/hover",
            -32803,
            "can't rename a library declaration",
            false,
        ),
    ] {
        let case = format!("{method} {code} {message}");
        let (mut client, _log) = answering(move |request| {
            if request["method"] == method {
                Err(json!({"code": code, "message": message}))
            } else {
                Ok(Value::Null)
            }
        });
        let sampled = sample(&mut client, URI, TEXT, 1, &[], None, false).unwrap();
        assert_eq!(sampled.samples.contains_key(method), timed, "{case}");
        assert_eq!(
            sampled.errors.get(method).copied(),
            (!timed).then_some(1),
            "{case}"
        );
    }
}

/// A private-references error is a failed lookup, not an error reply.
#[test]
fn a_private_lookup_error_counts_as_a_failed_lookup() {
    let (mut client, _log) = answering(|request| {
        if request["method"] == "textDocument/references" {
            Err(json!({"code": -32603}))
        } else {
            Ok(Value::Null)
        }
    });
    let private = [Pos(0, 16), Pos(0, 27)];
    let sampled = sample(&mut client, URI, TEXT, 1, &private, None, false).unwrap();
    assert_eq!(sampled.failed_lookups, 2);
    assert_eq!(sampled.samples[PRIVATE_REFERENCES].len(), 2);
    assert!(!sampled.errors.contains_key(PRIVATE_REFERENCES));
    assert_eq!(sampled.errors["textDocument/references"], 1);
}

/// A private-references answer is right only as a list of places in the asked
/// document, one of whose half-open ranges holds the asked position.
#[test]
fn a_private_answer_must_hold_the_asked_position() {
    let here = json!({"line": 6, "character": 8});
    let place = |uri: &str, start: (u32, u32), end: (u32, u32)| {
        json!({"uri": uri, "range": {
            "start": {"line": start.0, "character": start.1},
            "end": {"line": end.0, "character": end.1}}})
    };
    let at = |start, end| place(URI, start, end);
    let holds = at((6, 8), (6, 9));
    for (answer, right) in [
        (Ok(json!([holds])), true),
        (Ok(json!([at((2, 0), (2, 1)), holds])), true),
        (Ok(json!([at((5, 9), (7, 0))])), true),
        (Ok(json!([at((6, 7), (6, 8))])), false),
        (Ok(json!([at((6, 9), (6, 12))])), false),
        (Ok(json!([at((7, 0), (7, 9))])), false),
        (Ok(json!([holds, place(SHORT, (6, 8), (6, 9))])), false),
        (Ok(json!([{"uri": URI}])), false),
        (Ok(json!([])), false),
        (Ok(Value::Null), false),
        (Ok(holds), false),
        (Err(json!({"code": -32603})), false),
    ] {
        let mut sampled = Sampled::default();
        let request = (PRIVATE_REFERENCES, Class::PrivateReferences);
        sampled.keep(request, 0.25, &answer, URI, &here);
        assert_eq!(sampled.failed_lookups, usize::from(!right), "{answer:?}");
        assert_eq!(sampled.samples[PRIVATE_REFERENCES], [0.25], "{answer:?}");

        let mut other = Sampled::default();
        let request = ("textDocument/hover", Class::Semantics);
        other.keep(request, 0.5, &answer, URI, &here);
        assert_eq!(other.failed_lookups, 0, "{answer:?}");
        assert_eq!(other.samples["textDocument/hover"], [0.5]);
    }
}

#[test]
fn identifiers_skip_keywords_and_short_names() {
    for (text, count, words) in [
        (
            "class Box { int size; void put(int n) { size = n; } }",
            10,
            &["Box", "size", "put", "size"][..],
        ),
        (
            "if (true) return null; else this.val = new int[0];",
            10,
            &[],
        ),
        (
            "_ab a_1 9abc x9y ab Classes",
            10,
            &["_ab", "a_1", "x9y", "Classes"],
        ),
        ("étage naïve 𝄞clef", 10, &["tage", "clef"]),
        (
            "one two six ten eel",
            5,
            &["one", "two", "six", "ten", "eel"],
        ),
        // Five names spread over two places: the first and the third.
        ("one two six ten eel", 2, &["one", "six"]),
        ("one two six ten eel", 3, &["one", "two", "ten"]),
        ("one two", 0, &[]),
        ("", 4, &[]),
    ] {
        let found: Vec<String> = identifiers(text, count)
            .into_iter()
            .map(|at| word_at(text, at))
            .collect();
        assert_eq!(found, words, "{text:?}, {count}");
    }
}

#[test]
fn a_word_ends_at_the_first_other_character() {
    for (text, offset, word) in [
        ("a.size()", 2, "size"),
        ("_x9 y", 0, "_x9"),
        ("déjà vu", 0, "déjà"),
        ("a + b", 1, ""),
        ("end", 3, ""),
    ] {
        assert_eq!(word_at(text, offset), word, "{text:?} at {offset}");
    }
}

#[test]
fn a_position_counts_lines_and_utf16_units() {
    // Bytes: a, newline, x, é (2), 𝄞 (4), b.
    let text = "a\nxé𝄞b";
    for (text, offset, line, character) in [
        (text, 0, 0, 0),
        (text, 1, 0, 1),
        (text, 2, 1, 0),
        (text, 9, 1, 4),
        // Inside the clef, which the position snaps to the start of.
        (text, 7, 1, 2),
        (text, 99, 1, 5),
        ("a\r\nb", 3, 1, 0),
        ("", 5, 0, 0),
    ] {
        assert_eq!(
            position(text, offset),
            json!({"line": line, "character": character}),
            "{text:?} at {offset}"
        );
    }
}
