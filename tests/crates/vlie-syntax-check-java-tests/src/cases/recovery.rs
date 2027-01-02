// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{FileId, Language, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parser_java::parse_java_raw;
use vlie_syntax::analysis::{ParentMap, run_checks};
use vlie_syntax::parser::{ParseMode, SyntaxNode};
use vlie_syntax_check_java::all_checks;
use vlie_syntax_kind::SyntaxKind;

fn assert_owner(root: &SyntaxNode, owner_name: &str, expected: &[(DiagnosticKind, &str)]) {
    assert_owner_at(root, owner_name, TargetVersions::default(), expected);
}

fn assert_owner_at(
    root: &SyntaxNode,
    owner_name: &str,
    target: TargetVersions,
    expected: &[(DiagnosticKind, &str)],
) {
    let diagnostics = owner_diagnostics(root, owner_name, target);
    let source = root.text().to_string();
    let result: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.kind, &source[diagnostic.range]))
        .collect();
    assert_eq!(result, expected, "{owner_name}: {source}");
}

fn owner_diagnostics(
    root: &SyntaxNode,
    owner_name: &str,
    target: TargetVersions,
) -> Vec<Diagnostic> {
    let owner = all_checks()
        .iter()
        .find(|check| check.name() == owner_name)
        .unwrap();
    run_checks(
        root,
        &ParentMap::build(root),
        FileId::new(0),
        Language::Java,
        std::slice::from_ref(owner),
        target,
    )
}

#[test]
fn malformed_integer_literals_are_left_to_lexical_diagnostics() {
    for (literal, overflows) in [
        ("0b102L", false),
        ("09L", false),
        ("0xL", false),
        ("0bL", false),
        (
            "0b111111111111111111111111111111111111111111111111111111111111111111111112L",
            false,
        ),
        (
            "0b111111111111111111111111111111111111111111111111111111111111111111111112",
            false,
        ),
        ("0xFFFFFFFFFFFFFFFFL", false),
        ("0x10000000000000000L", true),
        ("9223372036854775808L", true),
    ] {
        let source = format!("class A {{ long x = {literal}; }}");
        let diagnostics = super::check(
            &source,
            "IntegerOverflow",
            DiagnosticKind::JIntegerOverflow,
            TargetVersions::default(),
        );
        assert_eq!(
            diagnostics.len(),
            usize::from(overflows),
            "{literal}: {diagnostics:?}"
        );
        if overflows {
            assert_eq!(&source[diagnostics[0].range], literal, "{literal}");
        }
    }
}

#[test]
fn integer_limits_are_based_on_radix_and_token_suffix() {
    for (literal, overflows) in [
        ("2147483647", false),
        ("2147483648", true),
        ("-2147483648", false),
        ("-2147483649", true),
        ("9223372036854775807L", false),
        ("9223372036854775808L", true),
        ("-9223372036854775808L", false),
        ("-9223372036854775809L", true),
        ("0xffffffff", false),
        ("0x100000000", true),
        ("037777777777", false),
        ("040000000000", true),
        ("0b11111111111111111111111111111111", false),
        ("0b100000000000000000000000000000000", true),
        ("0xffff_ffff_ffff_ffffL", false),
        ("0x1_0000_0000_0000_0000L", true),
        ("0L", false),
    ] {
        let source = format!("class A {{ long x = {literal}; }}");
        let diagnostics = super::check(
            &source,
            "IntegerOverflow",
            DiagnosticKind::JIntegerOverflow,
            TargetVersions::default(),
        );
        assert_eq!(
            diagnostics.len(),
            usize::from(overflows),
            "{literal}: {diagnostics:?}"
        );
        if overflows {
            assert_eq!(
                &source[diagnostics[0].range],
                literal.trim_start_matches('-'),
                "{literal}"
            );
        }
    }
}

#[test]
fn literal_checks_ignore_tokens_inside_recovery_children() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for (kind, token, owner, diagnostic) in [
        (
            SyntaxKind::INT_LITERAL,
            "2147483648",
            "IntegerOverflow",
            DiagnosticKind::JIntegerOverflow,
        ),
        (
            SyntaxKind::FLOAT_LITERAL,
            "1e100F",
            "FloatRange",
            DiagnosticKind::JFloatOverflow,
        ),
    ] {
        for nested in [false, true] {
            let mut builder = rowan::GreenNodeBuilder::new();
            builder.start_node(raw(SyntaxKind::LITERAL_EXPR));
            if nested {
                builder.start_node(raw(SyntaxKind::ERROR));
            }
            builder.token(raw(kind), token);
            if nested {
                builder.finish_node();
            }
            builder.finish_node();
            let root = SyntaxNode::new_root(builder.finish());
            let expected = [(diagnostic, token)];
            assert_owner(&root, owner, if nested { &[] } else { &expected });
        }
    }
}

#[test]
fn detached_functional_expression_has_no_reaching_target_context() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let source = "class A { Object x = y -> y; Object z = A::m; }";
    let parsed = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    for (kind, diagnostic) in [
        (SyntaxKind::LAMBDA_EXPR, DiagnosticKind::UnexpectedLambda),
        (
            SyntaxKind::METHOD_REF_EXPR,
            DiagnosticKind::UnexpectedMethodReference,
        ),
    ] {
        let expr = parsed
            .descendants()
            .find(|node| node.kind() == kind)
            .unwrap();
        let text = expr.text().to_string();
        let detached = SyntaxNode::new_root(expr.green().to_owned());
        assert_owner(&detached, "UnexpectedFunctionalExpression", &[]);
        let operand = SyntaxNode::new_root(rowan::GreenNode::new(
            raw(SyntaxKind::UNARY_EXPR),
            [
                rowan::NodeOrToken::Token(rowan::GreenToken::new(raw(SyntaxKind::MINUS), "-")),
                rowan::NodeOrToken::Node(expr.green().to_owned()),
            ],
        ));
        assert_owner(
            &operand,
            "UnexpectedFunctionalExpression",
            &[(diagnostic, &text)],
        );
    }
}

#[test]
fn recovered_long_token_without_suffix_does_not_get_the_minimum_exception() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for (spelling, overflow) in [
        ("9223372036854775808", true),
        ("9223372036854775808L", false),
    ] {
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::UNARY_EXPR));
        builder.token(raw(SyntaxKind::MINUS), "-");
        builder.start_node(raw(SyntaxKind::LITERAL_EXPR));
        builder.token(raw(SyntaxKind::LONG_LITERAL), spelling);
        builder.finish_node();
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let expected = [(DiagnosticKind::JIntegerOverflow, spelling)];
        assert_owner(
            &root,
            "IntegerOverflow",
            if overflow { &expected } else { &[] },
        );
    }
}

#[test]
fn nameless_recovery_label_and_parameterless_lambda_do_not_invent_errors() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for (kind, token_kind, spelling, owner) in [
        (
            SyntaxKind::LABELED_STMT,
            SyntaxKind::COLON,
            ":",
            "DuplicateLabel",
        ),
        (
            SyntaxKind::LAMBDA_EXPR,
            SyntaxKind::ARROW,
            "->",
            "MixedLambdaParameterTypes",
        ),
    ] {
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(kind));
        builder.token(raw(token_kind), spelling);
        builder.finish_node();
        assert_owner(&SyntaxNode::new_root(builder.finish()), owner, &[]);
    }
    let source = "class A { void m() { a: {a: {}} Object c=(var x, int n)->x; } }";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    let duplicate = super::check(
        source,
        "DuplicateLabel",
        DiagnosticKind::JDuplicateLabel,
        TargetVersions::default(),
    );
    assert_eq!(duplicate.len(), 1, "{source}: {duplicate:?}");
    assert_owner(
        &root,
        "MixedLambdaParameterTypes",
        &[(DiagnosticKind::JMixedLambdaParameterTypes, "(var x, int n)")],
    );
}

#[test]
fn empty_switch_recovery_requires_its_keyword_for_diagnostic_range() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for has_keyword in [false, true] {
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::SWITCH_EXPR));
        if has_keyword {
            builder.token(raw(SyntaxKind::SWITCH_KW), "switch");
        }
        builder.start_node(raw(SyntaxKind::SWITCH_BODY));
        builder.token(raw(SyntaxKind::L_BRACE), "{");
        builder.token(raw(SyntaxKind::R_BRACE), "}");
        builder.finish_node();
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let expected = [(DiagnosticKind::EmptySwitchExpression, "switch")];
        assert_owner(
            &root,
            "SwitchLabelStructure",
            if has_keyword { &expected } else { &[] },
        );
    }
}

#[test]
fn safe_varargs_missing_name_does_not_invent_an_anchor() {
    let source = "class A { @SafeVarargs static void f(int n) {} }";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    let method = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::METHOD_DECL)
        .unwrap();
    let ordinary = SyntaxNode::new_root(method.green().to_owned());
    assert_owner(
        &ordinary,
        "JSafeVarargsOnInvalidMethod",
        &[(DiagnosticKind::SafeVarargsOnNonVarargs, "f")],
    );
    let children: Vec<_> = method
        .children_with_tokens()
        .filter(|e| e.kind() != SyntaxKind::NAME)
        .map(|e| match e {
            rowan::NodeOrToken::Node(node) => rowan::NodeOrToken::Node(node.green().to_owned()),
            rowan::NodeOrToken::Token(token) => rowan::NodeOrToken::Token(token.green().to_owned()),
        })
        .collect();
    let recovered = SyntaxNode::new_root(rowan::GreenNode::new(method.green().kind(), children));
    assert_owner(&recovered, "JSafeVarargsOnInvalidMethod", &[]);
}

#[test]
fn method_only_modifier_conflicts_report_the_later_token() {
    for (modifiers, later) in [
        ("abstract private", "private"),
        ("private abstract", "abstract"),
        ("native strictfp", "strictfp"),
        ("strictfp native", "native"),
    ] {
        let source = format!("abstract class A {{ {modifiers} void f(); }}");
        let root = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        assert_owner(
            &root,
            "ModifierList",
            &[(DiagnosticKind::JConflictingModifiers, later)],
        );
    }
    let source = "class A { abstract private class B {} }";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    assert_owner(&root, "ModifierList", &[]);
}

#[test]
fn a_static_local_type_starting_a_statement_is_owned_by_the_parser() {
    for (modifiers, expected) in [
        ("static", &[][..]),
        (
            "final static",
            &[(DiagnosticKind::JModifierNotAllowed, "static")][..],
        ),
    ] {
        let source = format!("class A {{ void f() {{ {modifiers} class B {{}} }} }}");
        let root = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        assert_owner(&root, "ModifierList", expected);
    }
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::BLOCK));
    builder.start_node(raw(SyntaxKind::CLASS_DECL));
    builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    builder.token(raw(SyntaxKind::STATIC_KW), "static");
    builder.finish_node();
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.token(raw(SyntaxKind::CLASS_KW), "class");
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    assert_owner(&root, "ModifierList", &[]);
}

#[test]
fn pattern_modifier_errors_keep_the_type_or_unnamed_pattern_offset() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for (kind, anchor) in [
        (SyntaxKind::TYPE_PATTERN, "String"),
        (SyntaxKind::UNNAMED_PATTERN, "_"),
    ] {
        // The parser rejects `public` before constructing a pattern. A repaired
        // CST can have the modifier list directly attached to the pattern.
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(kind));
        builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
        builder.token(raw(SyntaxKind::PUBLIC_KW), "public");
        builder.finish_node();
        builder.token(raw(SyntaxKind::WHITESPACE), " ");
        if kind == SyntaxKind::TYPE_PATTERN {
            builder.start_node(raw(SyntaxKind::CLASS_TYPE));
        }
        builder.token(raw(SyntaxKind::IDENT), anchor);
        if kind == SyntaxKind::TYPE_PATTERN {
            builder.finish_node();
        }
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let source = root.text().to_string();
        let owner = all_checks()
            .iter()
            .find(|check| check.name() == "ModifierList")
            .unwrap();
        let diagnostics = run_checks(
            &root,
            &ParentMap::build(&root),
            FileId::new(0),
            Language::Java,
            std::slice::from_ref(owner),
            TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(
            diagnostics[0].kind,
            DiagnosticKind::JModifierNotAllowed,
            "{source}"
        );
        assert_eq!(&source[diagnostics[0].range], "public", "{source}");
        assert_eq!(
            usize::from(diagnostics[0].reported_at()),
            source.find(anchor).unwrap(),
            "{source}"
        );
    }
    let source = "class A { void m(Object o) { switch(o) { case final String s -> {} } } }";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    assert_owner(&root, "ModifierList", &[]);
}

#[test]
fn recovered_case_without_colon_still_checks_for_guard_bindings() {
    for (guard, binds) in [("o != null", false), ("o instanceof Number n", true)] {
        let source = format!(
            concat!(
                "class A {{ void m(Object o) {{ switch(o) {{ ",
                "case Integer _ when {}: case String _: break; default: break; }} }} }}"
            ),
            guard,
        );
        let root = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let case = root
            .descendants()
            .find(|node| node.kind() == SyntaxKind::SWITCH_CASE)
            .unwrap();
        let children: Vec<_> = case
            .children_with_tokens()
            .filter(|e| e.kind() != SyntaxKind::COLON)
            .map(|e| match e {
                rowan::NodeOrToken::Node(node) => rowan::NodeOrToken::Node(node.green().to_owned()),
                rowan::NodeOrToken::Token(token) => {
                    rowan::NodeOrToken::Token(token.green().to_owned())
                }
            })
            .collect();
        let root = SyntaxNode::new_root(
            case.replace_with(rowan::GreenNode::new(case.green().kind(), children)),
        );
        let expected = [(DiagnosticKind::FallthroughFromPattern, " Integer _")];
        assert_owner(
            &root,
            "SwitchLabelStructure",
            if binds { &expected } else { &[] },
        );
    }
}

#[test]
fn constructor_recovery_requires_an_actual_name() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for (has_name, has_token) in [(false, false), (true, false), (true, true)] {
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::CONSTRUCTOR_DECL));
        if has_name {
            builder.start_node(raw(SyntaxKind::NAME));
            if has_token {
                builder.token(raw(SyntaxKind::IDENT), "C");
            }
            builder.finish_node();
        }
        builder.token(raw(SyntaxKind::L_PAREN), "(");
        builder.token(raw(SyntaxKind::R_PAREN), ")");
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let expected = [(DiagnosticKind::JInvalidMethodDeclaration, "C")];
        assert_owner(
            &root,
            "JStructureCheck",
            if has_token { &expected } else { &[] },
        );
    }
    let source = "class C { C() {} }";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    assert_owner(&root, "JStructureCheck", &[]);
}

#[test]
fn recovered_annotation_element_without_value_node_keeps_its_own_range() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::ANNOTATION));
    builder.token(raw(SyntaxKind::AT), "@");
    builder.token(raw(SyntaxKind::IDENT), "A");
    builder.token(raw(SyntaxKind::L_PAREN), "(");
    builder.start_node(raw(SyntaxKind::ANNOTATION_ELEM));
    builder.token(raw(SyntaxKind::INT_LITERAL), "1");
    builder.finish_node();
    builder.token(raw(SyntaxKind::COMMA), ",");
    builder.start_node(raw(SyntaxKind::ANNOTATION_ELEM));
    builder.finish_node();
    builder.token(raw(SyntaxKind::R_PAREN), ")");
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    assert_owner(
        &root,
        "JStructureCheck",
        &[(DiagnosticKind::JAnnotationValueMustBeNameValue, "1")],
    );
    let diagnostics = owner_diagnostics(&root, "JStructureCheck", TargetVersions::default());
    assert_eq!(diagnostics[0].reported_at(), diagnostics[0].range.start());
    let source = "@A(1) class C {}";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    assert_owner(&root, "JStructureCheck", &[]);
}

#[test]
fn recovered_record_extends_without_header_uses_its_clause_range() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::RECORD_DECL));
    builder.start_node(raw(SyntaxKind::EXTENDS_LIST));
    builder.start_node(raw(SyntaxKind::CLASS_TYPE));
    builder.token(raw(SyntaxKind::IDENT), "Base");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    assert_owner(
        &root,
        "JavaTypeDeclCheck",
        &[(DiagnosticKind::JRecordWithExtendsClause, "Base")],
    );
    let diagnostics = owner_diagnostics(&root, "JavaTypeDeclCheck", TargetVersions::default());
    assert_eq!(diagnostics[0].reported_at(), diagnostics[0].range.start());
}

#[test]
fn detached_underscore_does_not_declare_an_unnamed_variable() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "_");
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    assert_owner(
        &root,
        "JUnderscoreCheck",
        &[(DiagnosticKind::JUnderscoreNotAllowed, "_")],
    );
    let source = "class A { void m() { int _=1; } }";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    assert_owner(&root, "JUnderscoreCheck", &[]);
}

#[test]
fn incomplete_switch_rule_uses_the_keyword_or_the_whole_rule_range() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for (has_keyword, expected) in [(true, "case"), (false, "1")] {
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::SWITCH_RULE));
        if has_keyword {
            builder.token(raw(SyntaxKind::CASE_KW), "case");
            builder.token(raw(SyntaxKind::WHITESPACE), " ");
        }
        builder.token(raw(SyntaxKind::INT_LITERAL), "1");
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        assert_owner_at(
            &root,
            "JFeatureGateCheck",
            super::at_release(8),
            &[(DiagnosticKind::JFeatureBelowMinVersion, expected)],
        );
        assert_owner_at(&root, "JFeatureGateCheck", super::at_release(14), &[]);
    }
}

#[test]
fn nameless_var_declarators_use_the_following_token_or_their_own_range() {
    use DiagnosticKind::{JVarWithMultipleDeclarators, JVarWithoutInitializer};

    for (source, anchor) in [
        ("class A { void m() { var x = 1, ; } }", ";"),
        ("class A { void m() { var x = 1,", ","),
        ("class A { void m() { var x = 1, y; } }", " y"),
    ] {
        let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
        assert_owner_at(
            &root,
            "Var",
            super::at_release(11),
            &[
                (JVarWithMultipleDeclarators, " var"),
                (JVarWithoutInitializer, anchor),
            ],
        );
        let diagnostics = owner_diagnostics(&root, "Var", super::at_release(11));
        assert_eq!(
            usize::from(diagnostics[1].reported_at()),
            source.rfind(anchor).unwrap(),
            "{source}: {diagnostics:?}"
        );
    }
    let source = "class A { void m() { var = 1; var x = 1; } }";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    assert_owner_at(&root, "Var", super::at_release(11), &[]);

    // A repaired declaration may retain an empty DECLARATOR rather than
    // just the comma preceding it. Its next token is still the anchor.
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for has_semicolon in [false, true] {
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
        builder.start_node(raw(SyntaxKind::VAR_TYPE));
        builder.token(raw(SyntaxKind::IDENT), "var");
        builder.finish_node();
        builder.token(raw(SyntaxKind::WHITESPACE), " ");
        builder.start_node(raw(SyntaxKind::DECLARATOR));
        builder.finish_node();
        if has_semicolon {
            builder.token(raw(SyntaxKind::SEMICOLON), ";");
        }
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let expected = if has_semicolon { ";" } else { "" };
        assert_owner(&root, "Var", &[(JVarWithoutInitializer, expected)]);
        let diagnostics = owner_diagnostics(&root, "Var", TargetVersions::default());
        assert_eq!(
            usize::from(diagnostics[0].reported_at()),
            4,
            "{has_semicolon}"
        );
        assert_eq!(
            usize::from(diagnostics[0].range.end()),
            4 + expected.len(),
            "{has_semicolon}"
        );
    }
}

#[test]
fn recovered_varargs_array_element_preserves_reifiability_fallback() {
    use DiagnosticKind::{PossibleHeapPollutionVarargs, RedundantSafeVarargs};

    for (ty, reifiable) in [("String", true), ("List<String>", false)] {
        let source = format!("class A {{ @SafeVarargs static void f({ty}[]... xs) {{}} }}");
        let root = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let expected = [(RedundantSafeVarargs, "f")];
        assert_owner(
            &root,
            "JRedundantSafeVarargs",
            if reifiable { &expected } else { &[] },
        );
        let source = format!("class A {{ static void f({ty}[]... xs) {{}} }}");
        let root = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let expected = [(PossibleHeapPollutionVarargs, "xs")];
        assert_owner(
            &root,
            "JPossibleHeapPollutionVarargs",
            if reifiable { &[] } else { &expected },
        );
    }
    // Replace the real array element with an ERROR wrapper. The array
    // remains a recognized parameter type, but its element is recovered.
    for annotation in ["", "@SafeVarargs "] {
        let source = format!("class A {{ {annotation}static void f(List<String>[]... xs) {{}} }}");
        let root = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let element = root
            .descendants()
            .find(|node| {
                node.kind() == SyntaxKind::CLASS_TYPE
                    && node
                        .parent()
                        .is_some_and(|parent| parent.kind() == SyntaxKind::ARRAY_TYPE)
            })
            .unwrap();
        let error = rowan::GreenNode::new(
            rowan::SyntaxKind(SyntaxKind::ERROR as u16),
            [rowan::NodeOrToken::Node(element.green().to_owned())],
        );
        let array = element.parent().unwrap();
        let children: Vec<_> = array
            .children_with_tokens()
            .map(|child| match child {
                rowan::NodeOrToken::Node(node) if node == element => {
                    rowan::NodeOrToken::Node(error.clone())
                }
                rowan::NodeOrToken::Node(node) => rowan::NodeOrToken::Node(node.green().to_owned()),
                rowan::NodeOrToken::Token(token) => {
                    rowan::NodeOrToken::Token(token.green().to_owned())
                }
            })
            .collect();
        let replacement = rowan::GreenNode::new(array.green().kind(), children);
        let repaired = SyntaxNode::new_root(array.replace_with(replacement));
        assert_owner(&repaired, "JPossibleHeapPollutionVarargs", &[]);
        let expected = [(RedundantSafeVarargs, "f")];
        assert_owner(
            &repaired,
            "JRedundantSafeVarargs",
            if annotation.is_empty() {
                &[]
            } else {
                &expected
            },
        );
    }
}

#[test]
fn restricted_names_require_exactly_one_identifier_in_recovery_nodes() {
    use DiagnosticKind::{JRestrictedTypeNotAllowed, RestrictedTypeNameBelowRelease};

    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for (source, kind) in [
        ("class yield {}", SyntaxKind::NAME),
        ("class A { yield f; }", SyntaxKind::NAME_REF),
    ] {
        let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
        let name = root
            .descendants()
            .find(|node| node.kind() == kind && node.text().to_string().trim() == "yield")
            .unwrap();
        for identifiers in [0, 1, 2] {
            let mut builder = rowan::GreenNodeBuilder::new();
            builder.start_node(raw(kind));
            for index in 0..identifiers {
                if index > 0 {
                    builder.token(raw(SyntaxKind::WHITESPACE), " ");
                }
                builder.token(raw(SyntaxKind::IDENT), "yield");
            }
            builder.finish_node();
            let root = SyntaxNode::new_root(name.replace_with(builder.finish()));
            let expected = [(RestrictedTypeNameBelowRelease, "yield")];
            assert_owner_at(
                &root,
                "JRestrictedNameBelowRelease",
                super::at_release(13),
                if identifiers == 1 { &expected } else { &[] },
            );
            let expected = [(JRestrictedTypeNotAllowed, "yield")];
            assert_owner_at(
                &root,
                "JStructureCheck",
                super::at_release(14),
                if identifiers == 1 { &expected } else { &[] },
            );
            if kind == SyntaxKind::NAME_REF {
                let expected = [(DiagnosticKind::RestrictedTypeReference, "yield")];
                assert_owner_at(
                    &root,
                    "JYieldTypeReference",
                    super::at_release(13),
                    if identifiers == 1 { &expected } else { &[] },
                );
            }
        }
    }
}

fn assert_single_recovery_diagnostic(
    root: &SyntaxNode,
    owner: &str,
    kind: DiagnosticKind,
    range: rowan::TextRange,
    reported_at: rowan::TextSize,
) {
    let diagnostics = owner_diagnostics(root, owner, TargetVersions::default());
    let source = root.text().to_string();
    assert_eq!(diagnostics.len(), 1, "{owner}: {source:?}: {diagnostics:?}");
    assert_eq!(diagnostics[0].kind, kind, "{owner}: {source:?}");
    assert_eq!(diagnostics[0].range, range, "{owner}: {source:?}");
    assert_eq!(
        diagnostics[0].reported_at(),
        reported_at,
        "{owner}: {source:?}"
    );
}

fn recovery_range(source: &str, spelling: &str) -> rowan::TextRange {
    let start = rowan::TextSize::try_from(source.find(spelling).unwrap()).unwrap();
    rowan::TextRange::at(start, rowan::TextSize::of(spelling))
}

#[test]
fn a_detached_class_uses_top_level_modifier_permissions() {
    for (modifier, forbidden) in [
        ("private", true),
        ("protected", true),
        ("static", true),
        ("public", false),
        ("final", false),
    ] {
        let source = format!("class Outer {{ {modifier} class Inner {{}} }}");
        let parsed = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        assert_owner(&parsed, "ModifierList", &[]);

        let member = parsed
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::CLASS_DECL)
            .find(|node| {
                node.parent()
                    .is_some_and(|parent| parent.kind() == SyntaxKind::CLASS_BODY)
            })
            .unwrap();
        let detached = SyntaxNode::new_root(member.green().to_owned());
        let text = detached.text().to_string();
        if forbidden {
            assert_single_recovery_diagnostic(
                &detached,
                "ModifierList",
                DiagnosticKind::JModifierNotAllowed,
                recovery_range(&text, modifier),
                recovery_range(&text, "class").start(),
            );
        } else {
            assert_owner(&detached, "ModifierList", &[]);
        }
    }
}

#[test]
fn a_recovered_class_body_inherits_enum_constructor_permissions() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for modifier in ["public", "protected", "private"] {
        let source = format!("class C {{ {modifier} C() {{}} }}");
        let parsed = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let class_body = parsed
            .descendants()
            .find(|node| node.kind() == SyntaxKind::CLASS_BODY)
            .unwrap();
        for owner in [
            SyntaxKind::ENUM_DECL,
            SyntaxKind::ENUM_BODY,
            SyntaxKind::CLASS_DECL,
        ] {
            let root = SyntaxNode::new_root(rowan::GreenNode::new(
                raw(owner),
                [rowan::NodeOrToken::Node(class_body.green().to_owned())],
            ));
            if owner != SyntaxKind::CLASS_DECL && modifier != "private" {
                let text = root.text().to_string();
                assert_single_recovery_diagnostic(
                    &root,
                    "ModifierList",
                    DiagnosticKind::JModifierNotAllowed,
                    recovery_range(&text, modifier),
                    recovery_range(&text, "C").start(),
                );
            } else {
                assert_owner(&root, "ModifierList", &[]);
            }
        }
    }
}

fn without_direct_name(node: &SyntaxNode) -> rowan::GreenNode {
    let children: Vec<_> = node
        .children_with_tokens()
        .filter(|element| element.kind() != SyntaxKind::NAME)
        .map(|element| match element {
            rowan::NodeOrToken::Node(node) => rowan::NodeOrToken::Node(node.green().to_owned()),
            rowan::NodeOrToken::Token(token) => rowan::NodeOrToken::Token(token.green().to_owned()),
        })
        .collect();
    rowan::GreenNode::new(node.green().kind(), children)
}

#[test]
fn an_illegal_catch_modifier_without_a_parameter_name_reports_at_the_modifier() {
    for modifier in ["public", "static", "final"] {
        let source =
            format!("class C {{ void m() {{ try {{}} catch ({modifier} Exception e) {{}} }} }}");
        let parsed = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let catch = parsed
            .descendants()
            .find(|node| node.kind() == SyntaxKind::CATCH_CLAUSE)
            .unwrap();
        let complete = SyntaxNode::new_root(catch.green().to_owned());
        let recovered = SyntaxNode::new_root(without_direct_name(&catch));
        for (root, named) in [(&complete, true), (&recovered, false)] {
            let text = root.text().to_string();
            if modifier == "final" {
                assert_owner(root, "CatchParameterWithIllegalModifier", &[]);
            } else {
                let range = recovery_range(&text, modifier);
                let reported_at = if named {
                    recovery_range(&text, "e)").start()
                } else {
                    range.start()
                };
                assert_single_recovery_diagnostic(
                    root,
                    "CatchParameterWithIllegalModifier",
                    DiagnosticKind::JCatchParameterWithIllegalModifier,
                    range,
                    reported_at,
                );
            }
        }
    }
}

#[test]
fn interface_field_without_its_separator_does_not_invent_an_equals_error() {
    for declaration in ["interface", "@interface"] {
        for (field, delimiter) in [
            ("int x }", None),
            ("int x", None),
            ("int x; }", Some(";")),
            ("int x, y = 1; }", Some(",")),
            ("int x = 1; }", None),
        ] {
            let source = format!("{declaration} A {{ {field}");
            let root =
                SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
            assert!(
                root.descendants()
                    .any(|node| node.kind() == SyntaxKind::DECLARATOR),
                "{source}"
            );
            match delimiter {
                Some(delimiter) => {
                    let range = recovery_range(&source, delimiter);
                    assert_single_recovery_diagnostic(
                        &root,
                        "JavaTypeMemberCheck",
                        DiagnosticKind::JExpectedEq,
                        range,
                        range.start(),
                    );
                }
                None => assert_owner(&root, "JavaTypeMemberCheck", &[]),
            }
        }
    }
}

#[test]
fn a_record_field_without_a_name_reports_its_declaration_range() {
    for (modifier, semicolon, forbidden) in
        [("", ";", true), ("static ", ";", false), ("", "", false)]
    {
        let source = format!("record R(int x) {{ {modifier}int n{semicolon} }}");
        let root = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let field = root
            .descendants()
            .find(|node| node.kind() == SyntaxKind::FIELD_DECL)
            .unwrap();
        let variable = field
            .children()
            .find(|node| node.kind() == SyntaxKind::DECLARATOR)
            .unwrap();
        let name = variable
            .children()
            .find(|node| node.kind() == SyntaxKind::NAME)
            .unwrap();
        if forbidden {
            assert_single_recovery_diagnostic(
                &root,
                "JavaTypeMemberCheck",
                DiagnosticKind::RecordInstanceField,
                name.text_range(),
                name.text_range().start(),
            );
        } else {
            assert_owner(&root, "JavaTypeMemberCheck", &[]);
        }
        let recovered = SyntaxNode::new_root(variable.replace_with(without_direct_name(&variable)));
        let field = recovered
            .descendants()
            .find(|node| node.kind() == SyntaxKind::FIELD_DECL)
            .unwrap();
        assert!(
            !field
                .descendants()
                .any(|node| node.kind() == SyntaxKind::NAME),
            "{source}"
        );
        if forbidden {
            assert_single_recovery_diagnostic(
                &recovered,
                "JavaTypeMemberCheck",
                DiagnosticKind::RecordInstanceField,
                field.text_range(),
                field.text_range().start(),
            );
        } else {
            assert_owner(&recovered, "JavaTypeMemberCheck", &[]);
        }
    }
}

#[test]
fn static_member_class_without_keyword_reports_modifier_at_its_own_start() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for has_keyword in [false, true] {
        // A missing class keyword cannot occur in a normal parsed class.
        // The public CST should still retain the static modifier diagnostic.
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::CLASS_DECL));
        builder.start_node(raw(SyntaxKind::CLASS_BODY));
        builder.start_node(raw(SyntaxKind::CLASS_DECL));
        builder.start_node(raw(SyntaxKind::CLASS_BODY));
        builder.start_node(raw(SyntaxKind::CLASS_DECL));
        builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
        builder.token(raw(SyntaxKind::STATIC_KW), "static");
        builder.finish_node();
        builder.token(raw(SyntaxKind::WHITESPACE), " ");
        if has_keyword {
            builder.token(raw(SyntaxKind::CLASS_KW), "class");
            builder.token(raw(SyntaxKind::WHITESPACE), " ");
        }
        builder.start_node(raw(SyntaxKind::NAME));
        builder.token(raw(SyntaxKind::IDENT), "Member");
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let source = root.text().to_string();
        let target = TargetVersions {
            java: vlie_core::JavaVersion(15),
            ..Default::default()
        };
        let diagnostics = owner_diagnostics(&root, "JFeatureGateCheck", target);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let diagnostic = &diagnostics[0];
        assert_eq!(
            diagnostic.kind,
            DiagnosticKind::JModifierNotAllowed,
            "{source}"
        );
        assert_eq!(&source[diagnostic.range], "static", "{source}");
        let expected = if has_keyword {
            source.find("class").unwrap()
        } else {
            source.find("static").unwrap()
        };
        assert_eq!(usize::from(diagnostic.reported_at()), expected, "{source}");
        assert_owner_at(
            &root,
            "JFeatureGateCheck",
            TargetVersions {
                java: vlie_core::JavaVersion(16),
                ..target
            },
            &[],
        );
    }
}

#[test]
fn detached_class_body_has_no_inner_class_or_interface_owner() {
    for (source, fragment, release, kind, expected) in [
        (
            "class A { class Inner { static int value; } }",
            "{ static int value; }",
            15,
            DiagnosticKind::JFeatureBelowMinVersion,
            " value",
        ),
        (
            "interface A { private void method() {} }",
            "{ private void method() {} }",
            8,
            DiagnosticKind::JFeatureBelowMinVersion,
            "private void method",
        ),
    ] {
        let target = TargetVersions {
            java: vlie_core::JavaVersion(release),
            ..Default::default()
        };
        let parsed = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
        assert_owner_at(&parsed, "JFeatureGateCheck", target, &[(kind, expected)]);
        let body = parsed
            .descendants()
            .find(|node| {
                node.kind() == SyntaxKind::CLASS_BODY && node.text().to_string().trim() == fragment
            })
            .expect("a parsed class body");
        let detached = SyntaxNode::new_root(body.green().to_owned());
        assert_owner_at(&detached, "JFeatureGateCheck", target, &[]);
    }
}

#[test]
fn sealing_version_gate_requires_a_class_or_interface_and_complete_modifier() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let sealed: &[(SyntaxKind, &str)] = &[(SyntaxKind::IDENT, "sealed")];
    let non_sealed: &[(SyntaxKind, &str)] = &[
        (SyntaxKind::IDENT, "non"),
        (SyntaxKind::MINUS, "-"),
        (SyntaxKind::IDENT, "sealed"),
    ];
    let non_dash: &[(SyntaxKind, &str)] = &[(SyntaxKind::IDENT, "non"), (SyntaxKind::MINUS, "-")];
    let non_other: &[(SyntaxKind, &str)] = &[
        (SyntaxKind::IDENT, "non"),
        (SyntaxKind::MINUS, "-"),
        (SyntaxKind::IDENT, "other"),
    ];
    let target = TargetVersions {
        java: vlie_core::JavaVersion(16),
        ..Default::default()
    };
    for (owner, tokens, expected) in [
        (Some(SyntaxKind::CLASS_DECL), sealed, Some("sealed")),
        (
            Some(SyntaxKind::INTERFACE_DECL),
            non_sealed,
            Some("non-sealed"),
        ),
        (Some(SyntaxKind::FIELD_DECL), sealed, None),
        (Some(SyntaxKind::METHOD_DECL), non_sealed, None),
        (None, sealed, None),
        (Some(SyntaxKind::CLASS_DECL), non_dash, None),
        (Some(SyntaxKind::CLASS_DECL), non_other, None),
    ] {
        let mut builder = rowan::GreenNodeBuilder::new();
        if let Some(owner) = owner {
            builder.start_node(raw(owner));
        }
        builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
        for &(kind, spelling) in tokens {
            builder.token(raw(kind), spelling);
        }
        builder.finish_node();
        if owner.is_some() {
            builder.finish_node();
        }
        let root = SyntaxNode::new_root(builder.finish());
        let expected = expected.map(|text| (DiagnosticKind::JSealedClassBelowMinVersion, text));
        assert_owner_at(
            &root,
            "JSealedClassVersionCheck",
            target,
            expected.as_slice(),
        );
        assert_owner_at(
            &root,
            "JSealedClassVersionCheck",
            TargetVersions {
                java: vlie_core::JavaVersion(17),
                ..target
            },
            &[],
        );
    }
}
