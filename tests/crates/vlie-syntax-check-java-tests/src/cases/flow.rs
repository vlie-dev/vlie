// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind::*;

use super::{count, pair};

#[test]
fn unlabelled_jumps_require_their_own_target() {
    pair(
        "ControlFlow",
        JBreakOutsideSwitchOrLoop,
        "class A { void m() { break; } }",
        "class A { void m() { while (true) { break; } } }",
    );
    pair(
        "ControlFlow",
        JContinueOutsideLoop,
        "class A { void m() { continue; } }",
        "class A { void m() { while (true) { continue; } } }",
    );
    count(
        "class A { void m(int n) { switch (n) { default: continue; } } }",
        "ControlFlow",
        JContinueOutsideLoop,
        1,
    );
    count(
        "class A { void m(int n) { switch (n) { default: break; } } }",
        "ControlFlow",
        JBreakOutsideSwitchOrLoop,
        0,
    );
}

#[test]
fn switch_expression_is_a_jump_boundary() {
    pair(
        "ControlFlow",
        JBreakOutsideSwitchExpr,
        "class A { void m(int x) { while (true) { int n = switch (x) { default -> { break; } }; } } }",
        "class A { int m(int x) { return switch (x) { default -> { while(true) { break; } yield 1; } }; } }",
    );
    pair(
        "ControlFlow",
        JContinueOutsideSwitchExpr,
        "class A { void m(int x) { while (true) { int n = switch (x) { default -> { continue; } }; } } }",
        "class A { int m(int x) { return switch (x) { default -> { while(true) { continue; } yield 1; } }; } }",
    );
    pair(
        "ControlFlow",
        JReturnOutsideSwitchExpr,
        "class A { int m(int x) { return switch (x) { default -> { return 1; } }; } }",
        "class A { int m(int x) { return switch (x) { default -> { yield 1; } }; } }",
    );
    pair(
        "ControlFlow",
        JYieldOutsideSwitchExpr,
        "class A { int m() { yield 1; } }",
        "class A { int m(int x) { return switch (x) { default -> { yield 1; } }; } }",
    );
}

#[test]
fn nested_method_and_lambda_frames_reset_jump_targets() {
    count(
        "class A { void m() { while (true) { Runnable r = () -> { break; }; } } }",
        "ControlFlow",
        JBreakOutsideSwitchOrLoop,
        1,
    );
    count(
        "class A { void m() { while (true) { class B { void n() { continue; } } } } }",
        "ControlFlow",
        JContinueOutsideLoop,
        1,
    );
    pair(
        "ControlFlow",
        JReturnOutsideMethod,
        "class A { { return; } }",
        "class A { void m() { return; } }",
    );
}

#[test]
fn labelled_jumps_bind_to_the_correct_target() {
    pair(
        "ControlFlow",
        JNotLoopLabel,
        "class A { void m() { outer: { continue outer; } } }",
        "class A { void m() { outer: while (true) { continue outer; } } }",
    );
    count(
        "class A { void m() { outer: { break outer; } } }",
        "ControlFlow",
        JNotLoopLabel,
        0,
    );
    pair(
        "JUndefinedLabel",
        JUndefinedLabel,
        "class A { void m() { break missing; } }",
        "class A { void m() { outer: { break outer; } } }",
    );
    count(
        "class A { void m() { while (true) { break; } } }",
        "JUndefinedLabel",
        JUndefinedLabel,
        0,
    );
    pair(
        "DuplicateLabel",
        JDuplicateLabel,
        "class A { void m() { outer: { outer: {} } } }",
        "class A { void m() { outer: {} outer: {} } }",
    );
}

#[test]
fn empty_if_body_has_no_effect_without_else() {
    pair(
        "JEmptyIfBody",
        EmptyIfBody,
        "class A { void m(boolean a) { if (a); } }",
        "class A { void m(boolean a) { if (a); else {} } }",
    );
    count(
        "class A { void m(boolean a) { if (a) {} } }",
        "JEmptyIfBody",
        EmptyIfBody,
        0,
    );
}

#[test]
fn mixed_switch_label_styles() {
    pair(
        "MixedSwitchStyles",
        JMixedSwitchStyles,
        "class A { void m(int n) { switch (n) { case 0: break; default -> {} } } }",
        "class A { void m(int n) { switch (n) { case 0: break; default: break; } } }",
    );
    count(
        "class A { void m(int n) { switch (n) {} } }",
        "MixedSwitchStyles",
        JMixedSwitchStyles,
        0,
    );
}

#[test]
fn switch_label_structure_requires_a_nonempty_expression_and_unique_default() {
    pair(
        "SwitchLabelStructure",
        EmptySwitchExpression,
        "class A { int m(int n) { return switch (n) {}; } }",
        "class A { int m(int n) { return switch (n) { default -> 0; }; } }",
    );
    pair(
        "SwitchLabelStructure",
        DuplicateDefaultLabel,
        "class A { void m(int n) { switch (n) { default -> {} default -> {} } } }",
        "class A { void m(int n) { switch (n) { case 0 -> {} default -> {} } } }",
    );
}

#[test]
fn try_without_resources_requires_catch_or_finally() {
    for valid in [
        "class A { void m() { try {} catch (Exception e) {} } }",
        "class A { void m() { try {} finally {} } }",
        "class A { void m() { try (R r = new R()) {} } }",
    ] {
        pair(
            "TryWithoutCatchFinally",
            JTryWithoutCatchFinally,
            "class A { void m() { try {} } }",
            valid,
        );
    }
}

#[test]
fn try_resources_are_declarations_or_variable_accesses() {
    for invalid in ["new R()", "open()", "r + s"] {
        let source = format!("class A {{ void m() {{ try ({invalid}) {{}} }} }}");
        count(
            &source,
            "InvalidTryResourceExpression",
            InvalidTryResourceExpression,
            1,
        );
    }
    for valid in ["r", "this.r", "R r = new R()", "open().field"] {
        let source = format!("class A {{ void m() {{ try ({valid}) {{}} }} }}");
        count(
            &source,
            "InvalidTryResourceExpression",
            InvalidTryResourceExpression,
            0,
        );
    }
}

#[test]
fn switch_label_combinations_accept_only_compatible_label_lists() {
    for rejected in ["case null, 1", "case 1, null", "case null, default, 1"] {
        let source =
            format!("class A {{ void m(Object n) {{ switch (n) {{ {rejected} -> {{}} }} }} }}");
        count(
            &source,
            "SwitchLabelStructure",
            InvalidCaseLabelCombination,
            1,
        );
    }
    for accepted in ["case null, default", "case 1, 2", "case null", "default"] {
        let source =
            format!("class A {{ void m(Object n) {{ switch (n) {{ {accepted} -> {{}} }} }} }}");
        count(
            &source,
            "SwitchLabelStructure",
            InvalidCaseLabelCombination,
            0,
        );
    }
}

#[test]
fn switch_pattern_bindings_cannot_fall_into_other_labels() {
    pair(
        "SwitchLabelStructure",
        FallthroughFromPattern,
        "class A { void m(Object n) { switch (n) { case String s, Integer i -> {} } } }",
        "class A { void m(Object n) { switch (n) { case String s -> {} case Integer i -> {} } } }",
    );
    pair(
        "SwitchLabelStructure",
        FallthroughFromPattern,
        "class A { void m(Object n) { switch (n) { case String s: case Integer i: break; } } }",
        "class A { void m(Object n) { switch (n) { case String s: break; case Integer i: break; } } }",
    );
}

#[test]
fn labeled_breaks_and_continues_cannot_escape_a_switch_expression() {
    pair(
        "ControlFlow",
        JBreakOutsideSwitchExpr,
        "class A { void m(int n) { outer: while(true) { int x = switch(n) { default -> { break outer; } }; } } }",
        "class A { void m(int n) { int x = switch(n) { default -> { outer: while(true) { break outer; } yield 1; } }; } }",
    );
    pair(
        "ControlFlow",
        JContinueOutsideSwitchExpr,
        "class A { void m(int n) { outer: while(true) { int x = switch(n) { default -> { continue outer; } }; } } }",
        "class A { void m(int n) { int x = switch(n) { default -> { outer: while(true) { continue outer; } yield 1; } }; } }",
    );
}

#[test]
fn continue_checks_label_kind_before_crossing_switch_expression() {
    for (statement, expected) in [
        ("outer: {", JNotLoopLabel),
        ("outer: while (true) {", JContinueOutsideSwitchExpr),
    ] {
        let source = format!(
            "class A {{ void m(int n) {{ {statement} int x = switch (n) {{ default -> {{continue outer;}} }}; }} }} }}"
        );
        let owner = vlie_syntax_check_java::all_checks()
            .iter()
            .find(|check| check.name() == "ControlFlow")
            .expect("registered control-flow check");
        let tree = vlie_parser_java::parse_java_raw(&source, vlie_syntax::parser::ParseMode::Full);
        let root = vlie_syntax::parser::SyntaxNode::new_root(tree.green().clone());
        let diagnostics = vlie_syntax::analysis::run_checks(
            &root,
            &vlie_syntax::analysis::ParentMap::build(&root),
            vlie_core::FileId::new(0),
            vlie_core::Language::Java,
            std::slice::from_ref(owner),
            vlie_core::TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(diagnostics[0].kind, expected);
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            "continue outer;"
        );
    }
}
