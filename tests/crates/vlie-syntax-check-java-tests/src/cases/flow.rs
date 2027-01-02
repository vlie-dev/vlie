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
            concat!(
                "class A {{ void m(int n) {{ {} int x = switch (n) {{",
                " default -> {{continue outer;}} }}; }} }} }}"
            ),
            statement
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
        assert_eq!(diagnostics[0].kind, expected, "{source}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            "continue outer;",
            "{source}"
        );
    }
}

#[test]
fn guarded_unnamed_patterns_only_bind_variables_declared_by_the_guard() {
    for (guard, expected) in [
        ("o instanceof Number num", 1),
        ("(o instanceof Number num)", 1),
        ("o instanceof Number _", 0),
        ("o != null", 0),
    ] {
        let source = format!(
            concat!(
                "class A {{ void m(Object o) {{ switch(o) {{ ",
                "case Integer _ when {}: case String _: break; default: break; }} }} }}"
            ),
            guard
        );
        let diagnostics = super::check(
            &source,
            "SwitchLabelStructure",
            FallthroughFromPattern,
            vlie_core::TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), expected, "{source}: {diagnostics:?}");
        if expected != 0 {
            let range = diagnostics[0].range;
            assert_eq!(
                source[usize::from(range.start())..usize::from(range.end())].trim(),
                "Integer _",
                "{source}"
            );
        }
    }
}

#[test]
fn undefined_labels_are_not_unlabelled_jumps_and_old_yield_calls_are_not_statements() {
    let source = "class A { void m() { break missing; continue missing; } }";
    for diagnostic in [
        JBreakOutsideSwitchOrLoop,
        JContinueOutsideLoop,
        JNotLoopLabel,
    ] {
        count(source, "ControlFlow", diagnostic, 0);
    }
    count(source, "JUndefinedLabel", JUndefinedLabel, 2);
    for source in [
        "class A { void m() { yield(1); } }",
        "class A { void m() { yield(1, 2); } }",
    ] {
        super::count_at(
            source,
            "ControlFlow",
            JYieldOutsideSwitchExpr,
            super::at_release(13),
            0,
        );
        super::count_at(
            source,
            "JFutureYieldStatement",
            FutureYieldStatement,
            super::at_release(13),
            1,
        );
    }
    super::count_at(
        "class A { void m() { yield(1); } }",
        "ControlFlow",
        JYieldOutsideSwitchExpr,
        super::at_release(14),
        1,
    );
    super::count_at(
        "class A { void m() { yield 1; } }",
        "ControlFlow",
        JYieldOutsideSwitchExpr,
        super::at_release(13),
        1,
    );
    count(
        "class A { void m() { return; } }",
        "ControlFlow",
        JReturnOutsideMethod,
        0,
    );
}

#[test]
fn context_only_check_requires_the_traversal_context() {
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_parser_java::parse_java_raw;
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::{ParseMode, SyntaxNode};
    use vlie_syntax_check_java::all_checks;
    use vlie_syntax_kind::SyntaxKind;

    let source = "class A { void m() { break; } }";
    let parse = parse_java_raw(source, ParseMode::Full);
    let root = SyntaxNode::new_root(parse.green().clone());
    let parents = ParentMap::build(&root);
    let owner = all_checks()
        .iter()
        .find(|check| check.name() == "ControlFlow")
        .unwrap();
    let jump = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::BREAK_STMT)
        .unwrap();
    let mut diagnostics = Vec::new();
    owner.visit(
        &jump,
        &parents,
        FileId::new(0),
        Language::Java,
        &mut diagnostics,
    );
    assert!(diagnostics.is_empty());
    let diagnostics = run_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::Java,
        std::slice::from_ref(owner),
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].kind, JBreakOutsideSwitchOrLoop);
    let range = diagnostics[0].range;
    assert_eq!(
        source[usize::from(range.start())..usize::from(range.end())].trim(),
        "break;"
    );
}

#[test]
fn first_switch_style_disagreement_has_one_diagnostic_even_with_later_disagreements() {
    for bits in 0u8..16 {
        let rules: Vec<_> = (0..4).map(|index| bits & (1 << index) != 0).collect();
        let cases: Vec<_> = rules
            .iter()
            .enumerate()
            .map(|(index, &rule)| {
                if rule {
                    format!("case {index} -> {{}}")
                } else {
                    format!("case {index}: break;")
                }
            })
            .collect();
        let source = format!(
            "class A {{ void m(int n) {{ switch(n) {{ {} }} }} }}",
            cases.join(" ")
        );
        let expected = rules.iter().position(|&rule| rule != rules[0]);
        let diagnostics = super::check(
            &source,
            "MixedSwitchStyles",
            JMixedSwitchStyles,
            vlie_core::TargetVersions::default(),
        );
        assert_eq!(
            diagnostics.len(),
            usize::from(expected.is_some()),
            "{source}"
        );
        if let Some(first) = expected {
            assert_eq!(
                source[diagnostics[0].range].trim(),
                cases[first],
                "{source}"
            );
        }
    }
}

#[test]
fn try_resources_distinguish_qualifiers_from_resource_expressions() {
    for (resource, expected) in [
        ("(a ? b : c).field", false),
        ("new A().field", false),
        ("this.field", false),
        ("A.this.field", false),
        ("a[0].field", false),
        ("(a ? b : c)", true),
        ("new A()", true),
        ("a[0]", true),
        ("a = b", true),
        ("(a)", true),
    ] {
        let source = format!("class A {{ void m() {{ try (r; {resource}; s) {{}} }} }}");
        let diagnostics = super::check(
            &source,
            "InvalidTryResourceExpression",
            InvalidTryResourceExpression,
            vlie_core::TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), usize::from(expected), "{source}");
        if expected {
            assert_eq!(source[diagnostics[0].range].trim(), resource, "{source}");
        }
    }
}

#[test]
fn nested_jump_frames_restore_the_outer_loop_and_method() {
    let source = concat!(
        "class A { void m() { while (true) { ",
        "Runnable r = () -> { break; }; ",
        "class B { { return; } void n() { continue; } } ",
        "continue; } return; } }"
    );
    for (kind, needle) in [
        (JBreakOutsideSwitchOrLoop, " break;"),
        (JContinueOutsideLoop, " continue;"),
        (JReturnOutsideMethod, " return;"),
    ] {
        let diagnostics = super::check(source, "ControlFlow", kind, Default::default());
        let start = source.find(needle).unwrap();
        assert_eq!(diagnostics.len(), 1, "{kind:?}: {diagnostics:?}");
        assert_eq!(usize::from(diagnostics[0].range.start()), start);
        assert_eq!(usize::from(diagnostics[0].range.end()), start + needle.len());
    }
}
