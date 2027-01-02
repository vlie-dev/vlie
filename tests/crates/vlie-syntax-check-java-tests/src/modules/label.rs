// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{direct_visit, parse_root, raw, run_check, run_on_root, slice};

const UNDEFINED_CHECK: &str = "JUndefinedLabel";
const DUPLICATE_CHECK: &str = "DuplicateLabel";

#[test]
fn undefined_label_ignores_unlabeled_jumps_and_accepts_valid_targets() {
    for source in [
        "class A { void m() { continue; } }",
        "class A { void m() { while (true) { continue; } } }",
        "class A { void m() { while (true) { break; } } }",
        "class A { void m() { outer: while (true) { continue outer; } } }",
        "class A { void m() { outer: { break outer; } } }",
    ] {
        let diags = run_check(
            source,
            UNDEFINED_CHECK,
            DiagnosticKind::JUndefinedLabel,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn undefined_label_stops_at_lambda_local_class_and_anonymous_class_boundaries() {
    for (source, expected) in [
        (
            concat!(
                "class A { void m() { outer: while (true) { ",
                "Runnable r = () -> { break outer; }; } } }"
            ),
            &["break outer;"][..],
        ),
        (
            concat!(
                "class A { void m() { outer: while (true) { ",
                "Runnable r = () -> { continue outer; }; } } }"
            ),
            &["continue outer;"][..],
        ),
        (
            concat!(
                "class A { void m() { outer: while (true) { ",
                "class Local { void f() { break outer; continue outer; } } } } }"
            ),
            &["break outer;", "continue outer;"][..],
        ),
        (
            concat!(
                "class A { void m() { outer: while (true) { ",
                "Object o = new Object() { void f() { break outer; continue outer; } }; } } }"
            ),
            &["break outer;", "continue outer;"][..],
        ),
    ] {
        let diags = run_check(
            source,
            UNDEFINED_CHECK,
            DiagnosticKind::JUndefinedLabel,
            TargetVersions::default(),
        );
        let spans: Vec<&str> = diags
            .iter()
            .map(|d| slice(source, d.range).trim())
            .collect();
        assert_eq!(spans, expected, "{source}: {diags:?}");
    }
}

#[test]
fn undefined_label_tracks_nested_multi_label_scopes_and_exits() {
    let nested_valid = "class A { void m() { a: b: while (true) { break a; continue b; } } }";
    let diags = run_check(
        nested_valid,
        UNDEFINED_CHECK,
        DiagnosticKind::JUndefinedLabel,
        TargetVersions::default(),
    );
    assert!(diags.is_empty(), "{diags:?}");

    let after_exit = "class A { void m() { a: { b: { break a; break b; } break b; } } }";
    let diags = run_check(
        after_exit,
        UNDEFINED_CHECK,
        DiagnosticKind::JUndefinedLabel,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(after_exit, diags[0].range).trim(), "break b;");
    let second_break = after_exit.rfind("break b;").expect("second break b");
    assert_eq!(
        usize::from(diags[0].range.end()),
        second_break + "break b;".len()
    );
}

#[test]
fn undefined_label_handles_recovered_nameless_and_direct_ident_jumps() {
    for (stmt_kind, kw_kind, kw_text) in [
        (SyntaxKind::BREAK_STMT, SyntaxKind::BREAK_KW, "break"),
        (
            SyntaxKind::CONTINUE_STMT,
            SyntaxKind::CONTINUE_KW,
            "continue",
        ),
    ] {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::SOURCE_FILE));
        builder.start_node(raw(stmt_kind));
        builder.token(raw(kw_kind), kw_text);
        builder.start_node(raw(SyntaxKind::NAME_REF));
        builder.finish_node();
        builder.token(raw(SyntaxKind::SEMICOLON), ";");
        builder.finish_node();
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let diags = run_on_root(
            &root,
            UNDEFINED_CHECK,
            DiagnosticKind::JUndefinedLabel,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{stmt_kind:?}: {diags:?}");
    }

    let mut direct = GreenNodeBuilder::new();
    direct.start_node(raw(SyntaxKind::SOURCE_FILE));
    direct.start_node(raw(SyntaxKind::CONTINUE_STMT));
    direct.token(raw(SyntaxKind::CONTINUE_KW), "continue");
    direct.token(raw(SyntaxKind::WHITESPACE), " ");
    direct.token(raw(SyntaxKind::IDENT), "missing");
    direct.token(raw(SyntaxKind::SEMICOLON), ";");
    direct.finish_node();
    direct.finish_node();
    let root = SyntaxNode::new_root(direct.finish());
    let text = root.text().to_string();
    let diags = run_on_root(
        &root,
        UNDEFINED_CHECK,
        DiagnosticKind::JUndefinedLabel,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(&text, diags[0].range), "continue missing;");
}

#[test]
fn duplicate_label_crosses_lambda_but_resets_at_class_boundaries() {
    let across_lambda = "class A { void m() { outer: { Runnable r = () -> { outer: {} }; } } }";
    let diags = run_check(
        across_lambda,
        DUPLICATE_CHECK,
        DiagnosticKind::JDuplicateLabel,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(across_lambda, diags[0].range).trim(), "outer: {}");
    assert_eq!(diags[0].args.len(), 1);
    assert_eq!(diags[0].args[0].as_str(), "outer");

    for allowed in [
        "class A { void m() { outer: { class Local { void f() { outer: {} } } } } }",
        "class A { void m() { outer: { Object o = new Object() { void f() { outer: {} } }; } } }",
        concat!(
            "class A { void m() { outer: { Runnable r = () -> { ",
            "Object o = new Object() { void f() { outer: {} } }; }; } } }"
        ),
    ] {
        let diags = run_check(
            allowed,
            DUPLICATE_CHECK,
            DiagnosticKind::JDuplicateLabel,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{allowed}: {diags:?}");
    }
}

#[test]
fn duplicate_label_handles_stacked_same_vs_nested_distinct_labels() {
    let stacked = "class A { void m() { outer: outer: {} } }";
    let diags = run_check(
        stacked,
        DUPLICATE_CHECK,
        DiagnosticKind::JDuplicateLabel,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(stacked, diags[0].range).trim(), "outer: {}");
    assert_eq!(diags[0].args.len(), 1);
    assert_eq!(diags[0].args[0].as_str(), "outer");
    assert_eq!(
        usize::from(diags[0].range.end()),
        stacked.rfind("outer: {}").expect("inner outer label") + "outer: {}".len()
    );

    for valid in [
        "class A { void m() { outer: { inner: {} } } }",
        "class A { void m() { outer: {} outer: {} } }",
    ] {
        let diags = run_check(
            valid,
            DUPLICATE_CHECK,
            DiagnosticKind::JDuplicateLabel,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn label_checks_direct_visit_without_context_are_noops() {
    let source = "class A { void m() { outer: { outer: {} break missing; continue missing; } } }";
    let root = parse_root(source);

    let break_node = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::BREAK_STMT)
        .expect("break statement");
    assert!(
        direct_visit(
            &break_node,
            &root,
            UNDEFINED_CHECK,
            DiagnosticKind::JUndefinedLabel,
        )
        .is_empty()
    );

    let cont_node = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CONTINUE_STMT)
        .expect("continue statement");
    assert!(
        direct_visit(
            &cont_node,
            &root,
            UNDEFINED_CHECK,
            DiagnosticKind::JUndefinedLabel,
        )
        .is_empty()
    );

    let inner_label = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::LABELED_STMT)
        .nth(1)
        .expect("inner labeled statement");
    assert!(
        direct_visit(
            &inner_label,
            &root,
            DUPLICATE_CHECK,
            DiagnosticKind::JDuplicateLabel,
        )
        .is_empty()
    );
}
