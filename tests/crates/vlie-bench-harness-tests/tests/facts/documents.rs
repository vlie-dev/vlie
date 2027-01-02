// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a whole-document or range request expects of a file.

use serde_json::{Value, json};
use vlie_bench_harness::facts::documents::{FileExpectation, Fold, VarHint, simple_type_name};
use vlie_bench_harness::facts::positions::{Expected, Site, Target};
use vlie_bench_harness::facts::schema::{Pos, Span};

use super::support::{decl, facts, file, location, path, source_ref, with};

fn block(name: &str, range: [u32; 4], head: [u32; 2]) -> Value {
    json!({"k": "block", "file": name, "kind": "block", "range": range, "head": head})
}

#[test]
fn a_fold_needs_a_line_between_the_braces() {
    let facts = facts(&[
        block("A.java", [9, 5, 11, 1], [8, 0]),
        block("A.java", [3, 5, 4, 1], [3, 0]),
        block("A.java", [1, 5, 7, 1], [1, 0]),
        block("A.java", [1, 5, 7, 1], [1, 0]),
        block("B.java", [20, 5, 30, 1], [20, 0]),
    ]);
    assert_eq!(
        facts.folds(&path("A.java")),
        [Fold { first: 1, last: 1 }, Fold { first: 8, last: 9 }]
    );
    assert!(facts.folds(&path("C.java")).is_empty());
}

fn comment(name: &str, urls: &[&str]) -> Value {
    json!({"k": "comment", "file": name, "range": [0, 0, 0, 9], "kind": "line", "urls": urls})
}

fn expected<T>(name: &str, expected: T) -> FileExpectation<T> {
    FileExpectation {
        file: path(name),
        expected,
    }
}

#[test]
fn link_files_are_those_with_urls_with_all_of_them_in_order() {
    let facts = facts(&[
        file("A.java", 1, 1),
        comment("C.java", &["http://c"]),
        comment("B.java", &["http://b/1"]),
        comment("A.java", &[]),
        comment("B.java", &["http://b/2", "http://b/1"]),
    ]);
    let urls = |u: &[&str]| u.iter().map(ToString::to_string).collect::<Vec<_>>();
    let b = expected("B.java", urls(&["http://b/1", "http://b/2", "http://b/1"]));
    assert_eq!(
        facts.link_files(5),
        [b.clone(), expected("C.java", urls(&["http://c"]))]
    );
    assert_eq!(facts.link_files(1), [b]);
    assert!(facts.link_files(0).is_empty());
}

#[test]
fn without_a_url_every_file_expects_no_link() {
    let facts = facts(&[
        file("B.java", 1, 1),
        file("A.java", 1, 1),
        comment("A.java", &[]),
    ]);
    assert_eq!(
        facts.link_files(5),
        [
            expected("A.java", Vec::new()),
            expected("B.java", Vec::new())
        ]
    );
}

#[test]
fn a_var_file_lists_its_var_locals_with_a_type() {
    let var = |line, fields: Value| {
        with(
            with(
                decl("local", "v", "v", line),
                json!({"var": true, "type": "a.B<a.C>"}),
            ),
            fields,
        )
    };
    let mut untyped = var(4, json!({}));
    untyped.as_object_mut().unwrap().remove("type");
    let facts = facts(&[
        var(1, json!({})),
        var(2, json!({"var": false})),
        var(3, json!({"kind": "param"})),
        untyped,
        var(5, json!({"type": "int[]"})),
    ]);
    let hint = |line, name: &str| VarHint {
        line,
        type_name: name.into(),
    };
    assert_eq!(
        facts.var_files(3),
        [expected("A.java", vec![hint(1, "B"), hint(5, "int")])]
    );
}

#[test]
fn a_test_file_counts_the_methods_annotated_as_tests() {
    let mut lines = Vec::new();
    for (line, annotation) in [
        "org.junit.Test",
        "org.junit.jupiter.api.Test",
        "org.junit.jupiter.api.RepeatedTest",
        "org.junit.jupiter.params.ParameterizedTest",
        "org.testng.annotations.Test",
        "org.junit.Before",
        "p.Test",
    ]
    .iter()
    .enumerate()
    {
        lines.push(with(
            decl("method", "m", "m", line as u32),
            json!({"annotations": ["java.lang.Deprecated", annotation]}),
        ));
    }
    lines.push(with(
        decl("constructor", "A", "a", 20),
        json!({"annotations": ["org.junit.Test"]}),
    ));
    assert_eq!(facts(&lines).test_files(3), [expected("A.java", 5)]);
}

#[test]
fn a_simple_name_drops_qualifiers_arguments_and_annotations() {
    for (printed, simple) in [
        ("int", "int"),
        ("java.lang.String[][]", "String"),
        ("java.util.Map<java.lang.String,a.B>", "Map"),
        ("p.Outer<java.lang.String>.Inner", "Inner"),
        ("p.Outer<a.B<a.C>>.Inner<a.D>[]", "Inner"),
        ("java.lang.@p.T.Nn String", "String"),
        ("java.lang.String @p.T.Nn []", "String"),
        ("java.util.List<java.lang.@p.Nn(\"a(b)\") String>", "List"),
        ("java.lang.Object&java.io.Serializable", "Object"),
        ("java.lang.Class<? extends p.T>", "Class"),
        (
            "<anonymous java.util.Comparator<java.lang.String>>",
            "Comparator",
        ),
        ("Local", "Local"),
        ("", ""),
    ] {
        assert_eq!(simple_type_name(printed), simple, "{printed}");
    }
}

/// A method `m` of lines 1 to 20 with a parameter, a loop whose variable
/// ends with its block, and a catch parameter.
fn scoped(extra: &[Value]) -> Vec<Value> {
    let local = |kind: &str, name: &str, line: u32| {
        with(decl(kind, name, name, line), json!({"owner": "p.A#m()"}))
    };
    let used = |name: &str, line: u32| with(source_ref("local", name, line), json!({"name": name}));
    let mut lines = vec![
        block("A.java", [1, 20, 20, 1], [1, 0]),
        block("A.java", [4, 30, 6, 9], [4, 0]),
        local("param", "arg", 1),
        local("local", "i", 4),
        local("local", "late", 12),
        used("arg", 5),
        used("i", 5),
        used("i", 9),
        used("arg", 9),
        used("late", 10),
    ];
    lines.extend_from_slice(extra);
    lines
}

fn stopped_at(line: u32, local_line: u32) -> Site {
    let declaration = location("A.java", Span(local_line, 4, local_line, 5));
    Site {
        file: path("A.java"),
        position: Pos(line, 8),
        expected: Expected::Target(Target {
            name: "arg".into(),
            location: Some(declaration),
            class_name: None,
            type_text: None,
            occurrences: Vec::new(),
        }),
    }
}

#[test]
fn an_inline_value_name_is_declared_before_the_stop_and_in_scope() {
    let facts = facts(&scoped(&[]));
    for (stop, lines, names) in [
        (5, 0..20, &["arg", "i"][..]),
        (9, 0..20, &["arg"]),
        (9, 6..20, &["arg"]),
        (9, 6..9, &[]),
        (10, 0..20, &["arg"]),
        (1, 0..20, &[]),
    ] {
        let found = facts.inline_value_names(&stopped_at(stop, 1), lines.clone());
        assert_eq!(found, names, "stop {stop}, lines {lines:?}");
    }
}

#[test]
fn an_inline_value_name_belongs_to_the_method_of_the_site() {
    let other = with(decl("local", "x", "x", 2), json!({"owner": "p.A#other()"}));
    let facts = facts(&scoped(&[other, source_ref("local", "x", 5)]));
    assert_eq!(
        facts.inline_value_names(&stopped_at(5, 1), 0..20),
        ["arg", "i"]
    );
}

#[test]
fn a_site_that_names_no_declared_local_expects_no_inline_value() {
    let facts = facts(&scoped(&[]));
    let unlocated = {
        let mut site = stopped_at(5, 1);
        if let Expected::Target(target) = &mut site.expected {
            target.location = None;
        }
        site
    };
    let not_a_target = Site {
        expected: Expected::Empty,
        ..stopped_at(5, 1)
    };
    for site in [unlocated, not_a_target, stopped_at(5, 30)] {
        assert!(
            facts.inline_value_names(&site, 0..20).is_empty(),
            "{site:?}"
        );
    }
}
