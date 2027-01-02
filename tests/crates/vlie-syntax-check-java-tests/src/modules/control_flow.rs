// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind::{self, *};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, direct_visit, parse_root, raw, run_check, run_check_all, run_on_root, slice,
};

const CHECK: &str = "ControlFlow";

fn all_flow_diagnostics(source: &str) -> Vec<vlie_diagnostics::Diagnostic> {
    run_check_all(
        source,
        CHECK,
        JBreakOutsideSwitchOrLoop,
        TargetVersions::default(),
    )
}

#[test]
fn return_in_switch_expression_inside_initializer_prefers_outside_method() {
    for source in [
        "class A { { int x = switch (0) { default -> { return; } }; } }",
        "class A { static { int x = switch (0) { default -> { return; } }; } }",
    ] {
        let diags = all_flow_diagnostics(source);
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, JReturnOutsideMethod, "{source}");
        assert_eq!(slice(source, diags[0].range).trim(), "return;", "{source}");
    }
}

#[test]
fn return_respects_constructor_initializer_lambda_and_class_frames() {
    for valid in [
        "class A { A() { return; } }",
        "class A { { Runnable r = () -> { return; }; } }",
        "class A { static { Runnable r = () -> { return; }; } }",
        concat!(
            "class A { int m(int n) { return switch (n) { default -> { ",
            "Runnable r = () -> { return; }; yield 1; } }; } }"
        ),
        concat!(
            "class A { int m(int n) { return switch (n) { default -> { ",
            "class Local { void f() { return; } } yield 1; } }; } }"
        ),
    ] {
        let diags = all_flow_diagnostics(valid);
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }

    for (source, expected_kind, expected_text) in [
        (
            "class A { static { return; } }",
            JReturnOutsideMethod,
            "return;",
        ),
        (
            "class A { void m() { Object o = new Object() { { return; } }; } }",
            JReturnOutsideMethod,
            "return;",
        ),
        (
            "class A { void m() { class Local { { return; } } } }",
            JReturnOutsideMethod,
            "return;",
        ),
        (
            "class A { int m(int n) { return switch (n) { default -> { return 1; } }; } }",
            JReturnOutsideSwitchExpr,
            "return 1;",
        ),
    ] {
        let diags = all_flow_diagnostics(source);
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, expected_kind, "{source}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_text,
            "{source}"
        );
    }
}

#[test]
fn yield_contexts_distinguish_switch_statement_lambda_and_loop() {
    for (source, expected_text) in [
        (
            "class A { void m(int n) { switch (n) { default: yield 1; } } }",
            "yield 1;",
        ),
        (
            concat!(
                "class A { int m(int n) { return switch (n) { default -> { ",
                "Runnable r = () -> { yield 1; }; yield 2; } }; } }"
            ),
            "yield 1;",
        ),
        (
            concat!(
                "class A { int m(int n) { return switch (n) { default -> { ",
                "class Local { void f() { yield 1; } } yield 2; } }; } }"
            ),
            "yield 1;",
        ),
    ] {
        let diags = run_check(
            source,
            CHECK,
            JYieldOutsideSwitchExpr,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_text,
            "{source}"
        );
    }

    let in_loop = concat!(
        "class A { int m(int n) { return switch (n) { default -> { ",
        "while (true) { yield 1; } } }; } }"
    );
    let diags = run_check(
        in_loop,
        CHECK,
        JYieldOutsideSwitchExpr,
        TargetVersions::default(),
    );
    assert!(diags.is_empty(), "{in_loop}: {diags:?}");
}

#[test]
fn yield_without_parenthesized_call_shape_reports_at_releases_13_and_14() {
    for (source, expected_text) in [
        ("class A { void m() { yield; } }", "yield;"),
        ("class A { void m() { yield (1) + 2; } }", "yield (1) + 2;"),
    ] {
        for release in [13, 14] {
            let diags = run_check(source, CHECK, JYieldOutsideSwitchExpr, at_release(release));
            assert_eq!(diags.len(), 1, "{source} at {release}: {diags:?}");
            assert_eq!(
                slice(source, diags[0].range).trim(),
                expected_text,
                "{source}"
            );
        }
    }

    let call_shaped = "class A { void m() { yield (1); } }";
    assert!(
        run_check(call_shaped, CHECK, JYieldOutsideSwitchExpr, at_release(13)).is_empty(),
        "{call_shaped} at 13"
    );
    let at_14 = run_check(call_shaped, CHECK, JYieldOutsideSwitchExpr, at_release(14));
    assert_eq!(at_14.len(), 1, "{at_14:?}");
    assert_eq!(slice(call_shaped, at_14[0].range).trim(), "yield (1);");
}

#[test]
fn stacked_labels_only_mark_direct_loop_label_as_loop() {
    let bad = "class A { void m() { a: b: while (true) { continue a; } } }";
    let diags = all_flow_diagnostics(bad);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, JNotLoopLabel);
    assert_eq!(slice(bad, diags[0].range).trim(), "continue a;");
    assert_eq!(diags[0].args.len(), 1);
    assert_eq!(diags[0].args[0].as_str(), "a");

    for valid in [
        "class A { void m() { a: b: while (true) { continue b; } } }",
        "class A { void m() { a: b: while (true) { break a; } } }",
    ] {
        let diags = all_flow_diagnostics(valid);
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn labeled_jumps_crossing_switch_expression_keep_break_and_continue_rules() {
    let labeled_break = concat!(
        "class A { void m(int n) { outer: { int x = switch (n) { ",
        "default -> { break outer; } }; } } }"
    );
    let diags = all_flow_diagnostics(labeled_break);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, JBreakOutsideSwitchExpr);
    assert_eq!(slice(labeled_break, diags[0].range).trim(), "break outer;");

    let non_loop_continue = concat!(
        "class A { void m(int n) { outer: { int x = switch (n) { ",
        "default -> { continue outer; } }; } } }"
    );
    let diags = all_flow_diagnostics(non_loop_continue);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, JNotLoopLabel);
    assert_eq!(
        slice(non_loop_continue, diags[0].range).trim(),
        "continue outer;"
    );
    assert_eq!(diags[0].args.len(), 1);
    assert_eq!(diags[0].args[0].as_str(), "outer");
}

#[test]
fn unlabeled_jumps_in_switch_expression_and_nested_switch_statement() {
    for (source, expected_kind, expected_text) in [
        (
            "class A { int m(int n) { return switch (n) { default -> { break; } }; } }",
            JBreakOutsideSwitchExpr,
            "break;",
        ),
        (
            "class A { int m(int n) { return switch (n) { default -> { continue; } }; } }",
            JContinueOutsideSwitchExpr,
            "continue;",
        ),
        (
            concat!(
                "class A { int m(int n, int k) { return switch (n) { default -> { ",
                "switch (k) { default: continue; } yield 1; } }; } }"
            ),
            JContinueOutsideSwitchExpr,
            "continue;",
        ),
    ] {
        let diags = all_flow_diagnostics(source);
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, expected_kind, "{source}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_text,
            "{source}"
        );
    }

    for valid in [
        concat!(
            "class A { int m(int n, int k) { return switch (n) { default -> { ",
            "switch (k) { default: break; } yield 1; } }; } }"
        ),
        concat!(
            "class A { int m(int n, int k) { return switch (n) { default -> { ",
            "while (true) { switch (k) { default: continue; } } } }; } }"
        ),
    ] {
        let diags = all_flow_diagnostics(valid);
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn all_loop_kinds_accept_unlabeled_and_labeled_breaks_and_continues() {
    for source in [
        "class A { void m() { for (int i = 0; i < 1; i++) { break; continue; } } }",
        "class A { void m(int[] xs) { for (int x : xs) { break; continue; } } }",
        "class A { void m() { do { break; continue; } while (true); } }",
        concat!(
            "class A { void m() { loop: for (int i = 0; i < 1; i++) { ",
            "continue loop; break loop; } } }"
        ),
        "class A { void m(int[] xs) { loop: for (int x : xs) { continue loop; break loop; } } }",
        "class A { void m() { loop: do { continue loop; break loop; } while (true); } }",
    ] {
        let diags = all_flow_diagnostics(source);
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn recovered_jumps_with_empty_name_ref_do_not_report_unlabeled_errors() {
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
            CHECK,
            JBreakOutsideSwitchOrLoop,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{stmt_kind:?}: {diags:?}");
    }
}

#[test]
fn recovered_jumps_with_direct_ident_token_resolve_label_targets() {
    let mut cont_builder = GreenNodeBuilder::new();
    cont_builder.start_node(raw(SyntaxKind::LABELED_STMT));
    cont_builder.start_node(raw(SyntaxKind::NAME));
    cont_builder.token(raw(SyntaxKind::IDENT), "outer");
    cont_builder.finish_node();
    cont_builder.token(raw(SyntaxKind::COLON), ":");
    cont_builder.start_node(raw(SyntaxKind::BLOCK));
    cont_builder.start_node(raw(SyntaxKind::CONTINUE_STMT));
    cont_builder.token(raw(SyntaxKind::CONTINUE_KW), "continue");
    cont_builder.token(raw(SyntaxKind::WHITESPACE), " ");
    cont_builder.token(raw(SyntaxKind::IDENT), "outer");
    cont_builder.token(raw(SyntaxKind::SEMICOLON), ";");
    cont_builder.finish_node();
    cont_builder.finish_node();
    cont_builder.finish_node();
    let cont_root = SyntaxNode::new_root(cont_builder.finish());
    let cont_text = cont_root.text().to_string();
    let diags = run_on_root(&cont_root, CHECK, JNotLoopLabel, TargetVersions::default());
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, JNotLoopLabel);
    assert_eq!(slice(&cont_text, diags[0].range), "continue outer;");
    assert_eq!(diags[0].args.len(), 1);
    assert_eq!(diags[0].args[0].as_str(), "outer");

    let mut break_builder = GreenNodeBuilder::new();
    break_builder.start_node(raw(SyntaxKind::LABELED_STMT));
    break_builder.start_node(raw(SyntaxKind::NAME));
    break_builder.token(raw(SyntaxKind::IDENT), "outer");
    break_builder.finish_node();
    break_builder.token(raw(SyntaxKind::COLON), ":");
    break_builder.start_node(raw(SyntaxKind::SWITCH_EXPR));
    break_builder.start_node(raw(SyntaxKind::BREAK_STMT));
    break_builder.token(raw(SyntaxKind::BREAK_KW), "break");
    break_builder.token(raw(SyntaxKind::WHITESPACE), " ");
    break_builder.token(raw(SyntaxKind::IDENT), "outer");
    break_builder.token(raw(SyntaxKind::SEMICOLON), ";");
    break_builder.finish_node();
    break_builder.finish_node();
    break_builder.finish_node();
    let break_root = SyntaxNode::new_root(break_builder.finish());
    let break_text = break_root.text().to_string();
    let diags = run_on_root(
        &break_root,
        CHECK,
        JBreakOutsideSwitchExpr,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, JBreakOutsideSwitchExpr);
    assert_eq!(slice(&break_text, diags[0].range), "break outer;");
}

#[test]
fn direct_visit_without_context_and_unrelated_kinds_are_noops() {
    let source = "class A { void m() { break; continue; return; } }";
    let root = parse_root(source);
    for kind in [
        SyntaxKind::BREAK_STMT,
        SyntaxKind::CONTINUE_STMT,
        SyntaxKind::RETURN_STMT,
        SyntaxKind::BLOCK,
    ] {
        let node = root
            .descendants()
            .find(|n| n.kind() == kind)
            .expect("node kind present");
        let diags = direct_visit(
            &node,
            &root,
            CHECK,
            DiagnosticKind::JBreakOutsideSwitchOrLoop,
        );
        assert!(diags.is_empty(), "{kind:?}: {diags:?}");
    }
}
