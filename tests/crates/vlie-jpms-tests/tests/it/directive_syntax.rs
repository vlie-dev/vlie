// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the syntax of a module directive and of a package declaration
//! names, also where a name is missing.

use vlie_jpms::{directive_operand_segments, file_package};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::project::Project;

fn root(text: &str) -> SyntaxNode {
    let project = Project::new(&[("module-info.java", text)]);
    let file = project.file("module-info.java");
    vlie_parse_queries::queries::full_cst(project.db.db(), file).cst()
}

/// The keyword and operands of the one directive `directive`, with each
/// segment checked to cover its own text.
#[track_caller]
fn operands(directive: &str) -> (Option<String>, Vec<Vec<String>>) {
    let text = format!("module m {{ {directive} }}");
    let node = root(&text)
        .descendants()
        .find(|n| n.kind() == SyntaxKind::MODULE_DIRECTIVE)
        .unwrap_or_else(|| panic!("no directive in {text}"));
    let (keyword, operands) = directive_operand_segments(&node);
    let operands = operands
        .into_iter()
        .map(|segments| {
            segments
                .into_iter()
                .map(|(name, range)| {
                    assert_eq!(text[range].trim(), name, "{text}");
                    name.to_string()
                })
                .collect()
        })
        .collect();
    (keyword.map(|k| k.to_string()), operands)
}

#[test]
fn a_directive_splits_into_its_keyword_and_dotted_operands() {
    let cases: &[(&str, &str, &[&[&str]])] = &[
        ("requires a;", "requires", &[&["a"]]),
        (
            "requires static transitive a.b;",
            "requires",
            &[&["a", "b"]],
        ),
        // A module may be named as the modifier is.
        ("requires transitive;", "requires", &[&["transitive"]]),
        (
            "requires transitive transitive;",
            "requires",
            &[&["transitive"]],
        ),
        ("exports p.q;", "exports", &[&["p", "q"]]),
        (
            "opens p.q to a, b.c, d;",
            "opens",
            &[&["p", "q"], &["a"], &["b", "c"], &["d"]],
        ),
        ("uses p.S.T;", "uses", &[&["p", "S", "T"]]),
        (
            "provides p.S with q.A, B;",
            "provides",
            &[&["p", "S"], &["q", "A"], &["B"]],
        ),
    ];
    for (directive, keyword, expected) in cases {
        let (found, names) = operands(directive);
        assert_eq!(found.as_deref(), Some(*keyword), "{directive}");
        assert_eq!(names, *expected, "{directive}");
    }
}

#[test]
fn a_missing_name_is_no_operand() {
    let cases: &[(&str, &[&[&str]])] = &[
        ("requires ;", &[]),
        ("exports p to ;", &[&["p"]]),
        ("exports p to a, ;", &[&["p"], &["a"]]),
        ("provides p.S ;", &[&["p", "S"]]),
        ("uses p.;", &[&["p"]]),
    ];
    for (directive, expected) in cases {
        assert_eq!(operands(directive).1, *expected, "{directive}");
    }
}

#[test]
fn the_package_of_a_file_is_the_dotted_name_it_declares() {
    for (text, expected) in [
        ("package a.b.c; class C { }", Some("a.b.c")),
        ("@Deprecated package p;", Some("p")),
        ("package a . /* in */ b;", Some("a.b")),
        ("package ; class C { }", None),
        ("class C { }", None),
        ("module m { }", None),
    ] {
        assert_eq!(file_package(&root(text)).as_deref(), expected, "{text}");
    }
}
