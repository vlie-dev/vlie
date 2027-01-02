// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::{ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use vlie_parser_java::parse_java_raw;

fn count_node_kind(node: &SyntaxNode, kind: SyntaxKind) -> usize {
    node.descendants().filter(|n| n.kind() == kind).count()
}

/// Each error of `source`, with the position javac reports it at.
fn errors_at(source: &str) -> Vec<(DiagnosticKind, usize)> {
    parse_java_raw(source, ParseMode::Full)
        .errors
        .iter()
        .map(|d| (d.kind, usize::from(d.reported_at())))
        .collect()
}

/// javac's parser reports the end of the file after an error of its
/// lexer, and after a token it read as an error itself: just past the
/// token. A body's missing brace is the error at the end of a body.
#[test]
fn the_end_of_the_file_is_reported_after_an_error_before_it() {
    for source in [
        "class A {}\n#",
        "class A { int x = 1 # ",
        "class A { int x = # ",
        "class A { void f() { x = # ",
        "class A {}\n/* open",
        "void main() {}\n/* open",
        "class A { String s = \"open",
        "class A { void f() { x = \"open",
    ] {
        let ends = errors_at(source);
        assert_eq!(ends.len(), 1, "{source:?} {ends:?}");
        assert_eq!(ends[0].1, source.trim_end().len(), "{source:?} {ends:?}");
    }
    let ends = errors_at("class A { int x = )");
    let at: Vec<_> = ends.iter().map(|(_, at)| *at).collect();
    assert_eq!(at, [18, 19], "{ends:?}");
}

/// A comment that closes ends no file early, whatever else is wrong in
/// it.
#[test]
fn an_error_in_a_closed_comment_leaves_the_end_of_the_file_alone() {
    for source in ["class A {}\n/* \\u123 */", "void main() {}\n/* \\u123 */"] {
        assert_eq!(errors_at(source), [], "{source:?}");
    }
}

/// The statements after a header without its `{` are its body, up to the
/// `}` that closes it, in both modes, and the first of them may start
/// with an expression that later tokens wrap. The members after it are
/// still the class's, so the unit is no compact one.
#[test]
fn a_body_without_its_brace_is_read_whole() {
    let source = "class A { void f()\n g().h = 1; } int h; void i(int a)\n this.h = a; } int j; }";
    let full = parse_java_raw(source, ParseMode::Full);
    let diet = parse_java_raw(source, ParseMode::Diet);
    for (parse, body, other) in [
        (&full, SyntaxKind::BLOCK, SyntaxKind::BLOCK_STUB),
        (&diet, SyntaxKind::BLOCK_STUB, SyntaxKind::BLOCK),
    ] {
        let root = parse.cst();
        assert_eq!(root.text().to_string(), source);
        for (kind, count) in [
            (SyntaxKind::CLASS_DECL, 1),
            (SyntaxKind::METHOD_DECL, 2),
            (SyntaxKind::FIELD_DECL, 2),
            (body, 2),
            (other, 0),
        ] {
            assert_eq!(count_node_kind(&root, kind), count, "{kind:?}\n{root:#?}");
        }
    }
    let braces: Vec<_> = errors_at(source);
    assert_eq!(
        braces,
        [
            (
                DiagnosticKind::JUnexpectedInMethodDeclaration,
                source.find("\n g()").unwrap()
            ),
            (
                DiagnosticKind::JUnexpectedInMethodDeclaration,
                source.find("\n this").unwrap()
            ),
        ]
    );
}

/// A comma beside a missing name stands for a variable without one, first
/// or not: no empty node and no error node holds its place.
#[test]
fn a_comma_stands_for_a_variable_without_a_name() {
    for source in [
        "class A { void f() { final var , b = 1; } }",
        "class A { void f() { var a = 1, ; } }",
    ] {
        let parse = parse_java_raw(source, ParseMode::Full);
        let root = parse.cst();
        for (kind, count) in [(SyntaxKind::DECLARATOR, 1), (SyntaxKind::ERROR, 0)] {
            assert_eq!(count_node_kind(&root, kind), count, "{source:?}\n{root:#?}");
        }
    }
}

/// An annotation before a value is an error at the annotation, and one
/// before no value is an error at the token found there (JLS 9.7.4).
#[test]
fn an_annotation_before_a_value_is_reported_once() {
    let source = "class A { int a = @B 5; int b = @B ; int c = 1; }";
    assert_eq!(
        errors_at(source),
        [
            (DiagnosticKind::JExpectedExpr, source.find('@').unwrap()),
            (
                DiagnosticKind::JExpectedExpr,
                source.find("; int c").unwrap()
            ),
        ]
    );
}

/// The member after a body an annotated value leaves open is a member of
/// the class, and the `;` missing before it is reported too, because
/// javac moves its error mark back to the annotation.
#[test]
fn an_annotation_before_a_modifier_reports_the_semicolon_too() {
    let source = "class A { void a() { int x =\n@Override\npublic int b() { return 1; } }";
    for mode in [ParseMode::Full, ParseMode::Diet] {
        let parse = parse_java_raw(source, mode);
        let members = count_node_kind(&parse.cst(), SyntaxKind::METHOD_DECL);
        assert_eq!(members, 2, "{mode:?}");
    }
    let mut errors = errors_at(source);
    errors.sort_by_key(|(_, at)| *at);
    assert_eq!(
        errors,
        [
            (
                DiagnosticKind::JExpectedSemicolon,
                source.find("\npublic").unwrap()
            ),
            (
                DiagnosticKind::JExpectedRBrace,
                source.find("public").unwrap()
            ),
        ]
    );
}

/// Recovery keeps the parts a broken declaration has, as javac's tree
/// does, so the checks after the parse still read them: the number of
/// nodes of each kind.
#[test]
fn a_broken_declaration_keeps_the_parts_it_has() {
    use SyntaxKind::{DECLARATOR, ERROR, FIELD_DECL, LOCAL_VAR_DECL, METHOD_DECL, NAME, PARAM};
    for (source, expected) in [
        // The name after a missing `,` ends the parameter list.
        (
            "class A { void f(int a int b) {} }",
            vec![(METHOD_DECL, 1), (PARAM, 1), (FIELD_DECL, 1)],
        ),
        // A missing type leaves the name as the type.
        (
            "class A { void f() { final x = 5; } }",
            vec![(LOCAL_VAR_DECL, 1), (DECLARATOR, 1), (NAME, 2)],
        ),
        // A comma stands for the variable without a name after it.
        (
            "class A { void f() { int a = 1, ; } }",
            vec![(LOCAL_VAR_DECL, 1), (DECLARATOR, 1), (ERROR, 0)],
        ),
        // An annotation where a body starts declares nothing.
        (
            "class A { void f(boolean b) { while (b) @B } }",
            vec![(LOCAL_VAR_DECL, 1), (DECLARATOR, 0), (ERROR, 1)],
        ),
    ] {
        let parse = parse_java_raw(source, ParseMode::Full);
        let root = parse.cst();
        for (kind, count) in expected {
            assert_eq!(
                count_node_kind(&root, kind),
                count,
                "{kind:?} in {source}\n{root:#?}"
            );
        }
        assert_eq!(root.text().to_string(), source);
    }
}

/// Recovery can end a body at another `}` than the one that pairs with its `{`.
/// A stub ends there too, and the next member starts after it.
#[test]
fn a_stub_ends_where_recovery_ends_the_body() {
    for source in [
        "class A { void f() { switch (a) case 1: g(); } } int h; }",
        "class A { void f() { try g(); } } int h; }",
        "class A { void f() { class { } } } int h; }",
        "class A { void f() { g(new int[{]); } int h; }",
        "class A { void f() { class L { A() b } } } int h; }",
    ] {
        let members = |mode| {
            let root = parse_java_raw(source, mode).cst();
            assert_eq!(root.text().to_string(), source);
            let body = root
                .descendants()
                .find(|n| n.kind() == SyntaxKind::CLASS_BODY)
                .expect("a class body");
            body.children()
                .map(|n| (n.kind(), n.text_range()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            members(ParseMode::Diet),
            members(ParseMode::Full),
            "{source}"
        );
    }
}
