// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an edit leaves in error, and what a rename changes.

use serde_json::{Value, json};
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::facts::schema::{Pos, Span};

use super::support::{call, decl, facts, location, path, positions, source_ref, target, with};

fn site(line: u32, column: u32) -> Site {
    Site {
        file: path("A.java"),
        position: Pos(line, column),
        expected: Expected::Empty,
    }
}

#[test]
fn a_signature_edit_breaks_each_calling_file_once() {
    let from = |name: &str, line| with(call("p.A#run()", line), json!({"file": name}));
    let facts = facts(&[
        decl("method", "run", "p.A#run()", 1),
        decl("field", "f", "p.A#f", 2),
        decl("method", "unused", "p.A#unused()", 3),
        from("C.java", 1),
        from("B.java", 2),
        from("C.java", 3),
        // The same symbol of another file is another method.
        with(from("D.java", 4), json!({"callee_file": "E.java"})),
    ]);
    assert_eq!(
        facts.signature_edit_dependents(&site(1, 4)),
        [path("B.java"), path("C.java")]
    );
    for (line, column) in [(1, 5), (2, 4), (3, 4), (9, 4)] {
        let dependents = facts.signature_edit_dependents(&site(line, column));
        assert!(dependents.is_empty(), "{line}:{column} {dependents:?}");
    }
}

#[test]
fn a_removed_import_breaks_each_simple_use_of_its_type() {
    let import = |line: u32, is_static: bool, sym: Option<&str>| {
        let mut import = json!({"k": "import", "file": "A.java", "name": "a.T",
            "static": is_static, "range": [line, 7, line, 10]});
        if let Some(sym) = sym {
            import["sym"] = json!(sym);
        }
        import
    };
    let facts = facts(&[
        import(0, false, Some("a.T")),
        import(1, true, Some("a.T")),
        import(2, false, None),
        source_ref("class", "a.T", 5),
        with(source_ref("class", "a.T", 6), json!({"qualified": true})),
        with(source_ref("class", "a.T", 7), json!({"file": "B.java"})),
        source_ref("class", "a.U", 8),
        source_ref("class", "a.T", 9),
    ]);
    assert_eq!(
        facts.removed_import_errors(&site(0, 7)),
        [
            location("A.java", Span(5, 8, 5, 9)),
            location("A.java", Span(9, 8, 9, 9)),
        ]
    );
    for (line, column) in [(0, 8), (1, 7), (2, 7), (3, 7)] {
        let errors = facts.removed_import_errors(&site(line, column));
        assert!(errors.is_empty(), "{line}:{column} {errors:?}");
    }
}

#[test]
fn error_lines_are_the_files_error_lines_once_each_in_order() {
    let diag = |name: &str, line: u32, kind: &str| json!({"k": "diag", "file": name, "line": line, "col": 0, "kind": kind, "key": "x"});
    let facts = facts(&[
        diag("A.java", 9, "error"),
        diag("A.java", 2, "error"),
        diag("A.java", 9, "error"),
        diag("A.java", 4, "warning"),
        diag("B.java", 5, "error"),
    ]);
    assert_eq!(facts.error_lines(&path("A.java")), [2, 9]);
    assert!(facts.error_lines(&path("C.java")).is_empty());
}

fn overrides(line: u32, sym: &str, of: &[(&str, &str)]) -> Value {
    let overridden: Vec<Value> = of
        .iter()
        .map(|(sym, origin)| json!({"sym": sym, "origin": origin}))
        .collect();
    with(
        decl("method", "run", sym, line),
        json!({"overrides": true, "overridden": overridden}),
    )
}

/// A library method anywhere in a family keeps the whole family's name, and
/// a family found through a shared method is one family.
#[test]
fn a_family_is_refused_or_renamed_as_one() {
    let facts = facts(&[
        decl("method", "run", "I#run()", 1),
        overrides(2, "A#run()", &[("I#run()", "source")]),
        overrides(3, "B#run()", &[("I#run()", "source")]),
        overrides(4, "C#run()", &[("J#run()", "source")]),
        overrides(
            5,
            "D#run()",
            &[("C#run()", "source"), ("lib.L#run()", "classpath")],
        ),
        decl("method", "run", "J#run()", 6),
        source_ref("method", "A#run()", 7),
        source_ref("method", "C#run()", 8),
    ]);
    let sites = facts.rename_positions(Category::DeclarationName, 10);
    assert_eq!(
        positions(&sites),
        [Pos(1, 4), Pos(2, 4), Pos(3, 4)],
        "J, C and D keep the library's name"
    );
    let family: Vec<Span> = target(&sites[2])
        .occurrences
        .iter()
        .map(|o| o.range)
        .collect();
    assert_eq!(
        family,
        [
            Span(1, 4, 1, 5),
            Span(2, 4, 2, 5),
            Span(3, 4, 3, 5),
            Span(7, 8, 7, 9),
        ]
    );
}

/// A rename picks its sites after the refused ones are gone, so the count is
/// still filled.
#[test]
fn a_renames_count_is_taken_from_the_sites_it_can_rename() {
    let facts = facts(&[
        overrides(1, "A#toString()", &[("java.lang.Object#toString()", "jdk")]),
        decl("method", "run", "A#run()", 2),
        decl("field", "f", "A#f", 3),
    ]);
    let sites = facts.rename_positions(Category::DeclarationName, 2);
    assert_eq!(positions(&sites), [Pos(2, 4), Pos(3, 4)]);
}

#[test]
fn only_a_types_rename_takes_its_constructors() {
    let constructor = |line, sym: &str| decl("constructor", "T", sym, line);
    let facts = facts(&[
        with(decl("record", "T", "p.T", 1), json!({"top": true})),
        constructor(2, "p.T#<init>(int)"),
        constructor(3, "p.TT#<init>()"),
        constructor(4, "p.T$U#<init>()"),
        decl("field", "f", "p.T#f", 5),
    ]);
    let sites = facts.rename_positions(Category::DeclarationName, 10);
    let lines =
        |site: &Site| -> Vec<u32> { target(site).occurrences.iter().map(|o| o.range.0).collect() };
    assert_eq!(lines(&sites[0]), [1, 2]);
    assert_eq!(lines(&sites[1]), [5]);
}
