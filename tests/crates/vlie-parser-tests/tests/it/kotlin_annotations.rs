// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which parentheses after a Kotlin annotation hold its arguments, and what a
//! fault in an annotated type reports (`REQ-8110`, `REQ-8158`).

use vlie_diagnostics::DiagnosticKind;
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode, parse_kotlin};
use vlie_syntax_kind::SyntaxKind;

fn parse(source: &str) -> (SyntaxNode, Vec<DiagnosticKind>) {
    let parse = parse_kotlin(source, ParseMode::Full);
    let root = parse.tree().syntax().clone();
    assert_eq!(root.text().to_string(), source);
    let errors = parse.errors().iter().map(|e| e.kind).collect();
    (root, errors)
}

fn count(root: &SyntaxNode, kind: SyntaxKind) -> usize {
    root.descendants().filter(|n| n.kind() == kind).count()
}

/// A `(` before `val` or `var` opens a destructuring declaration, whatever
/// stands between the annotation and it.
#[test]
fn annotated_full_form_destructuring_is_a_declaration() {
    for (statement, owner) in [
        ("@A (val a, val b) = p", SyntaxKind::KT_PROPERTY_DECL),
        ("@A(val a, var b) = p", SyntaxKind::KT_PROPERTY_DECL),
        ("@A\n(var a, val b) = p", SyntaxKind::KT_PROPERTY_DECL),
        ("@A (1) (val a, val b) = p", SyntaxKind::KT_PROPERTY_DECL),
        ("@[A B] (val a, val b) = p", SyntaxKind::KT_PROPERTY_DECL),
        ("@A [val a, val b] = p", SyntaxKind::KT_PROPERTY_DECL),
        ("private (val a, val b) = p", SyntaxKind::KT_PROPERTY_DECL),
        ("for (@A (val a, val b) in ps) g()", SyntaxKind::KT_PARAM),
    ] {
        let (root, errors) = parse(&format!("fun f() {{\n{statement}\nh()\n}}\n"));
        assert_eq!(errors, [], "`{statement}`");
        let pattern = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::KT_DESTRUCTURING_DECL)
            .unwrap_or_else(|| panic!("`{statement}` has no pattern"));
        let parent = pattern.parent().unwrap();
        assert_eq!(parent.kind(), owner, "`{statement}`");
        assert_eq!(
            parent.first_child().map(|n| n.kind()),
            Some(SyntaxKind::KT_MODIFIER_LIST),
            "`{statement}`"
        );
    }
}

/// Parentheses with no `val` or `var` stay an annotation's arguments.
#[test]
fn annotation_arguments_before_an_expression_stay_arguments() {
    let (root, errors) = parse("fun f() {\n@A (value) (a + b)\n@A(valid) g()\n}\n");
    assert_eq!(errors, []);
    assert_eq!(count(&root, SyntaxKind::KT_DESTRUCTURING_DECL), 0);
    assert_eq!(count(&root, SyntaxKind::KT_ANNOTATED_EXPR), 2);
}

/// Only a type's own annotation can be followed by the type's parentheses. One
/// in brackets takes them as its arguments, so a fault in them stays there.
#[test]
fn bracketed_type_annotation_keeps_faulty_arguments() {
    let (root, errors) = parse("val x: @[T (1 2)] Int = 1\nval y: @[T (1) U] (Int) -> Int = g\n");
    assert_eq!(errors, [DiagnosticKind::KUnexpectedInCallArguments]);
    assert_eq!(count(&root, SyntaxKind::KT_PROPERTY_DECL), 2);
    assert_eq!(count(&root, SyntaxKind::KT_FUNCTION_TYPE), 1);
}

/// A `?` with no type before it takes the markers and the function type after
/// it, as a type does.
#[test]
fn nullable_marker_with_no_type_is_one_fault() {
    for (source, kind) in [
        ("val x: ? = 1\n", DiagnosticKind::KExpectedType),
        ("val x: ?? = 1\n", DiagnosticKind::KExpectedType),
        (
            "val x: List<??> = y\n",
            DiagnosticKind::KUnexpectedInTypeArgumentList,
        ),
    ] {
        let parse = parse_kotlin(source, ParseMode::Full);
        let faults: Vec<_> = parse
            .errors()
            .iter()
            .map(|e| (e.kind, u32::from(e.range.start()) as usize))
            .collect();
        let marker = source.find('?').unwrap();
        assert_eq!(faults, [(kind, marker)], "`{source}`");
        let (root, _) = self::parse(source);
        assert_eq!(count(&root, SyntaxKind::KT_PROPERTY_DECL), 1, "`{source}`");
    }
}
