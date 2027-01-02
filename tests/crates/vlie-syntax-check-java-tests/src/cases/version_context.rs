// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::JavaVersion;
use vlie_diagnostics::DiagnosticKind::*;
use vlie_syntax_check_java::all_checks;

use super::{at_release, count_at};

#[test]
fn unnamed_names_and_patterns_obey_declaration_context() {
    let checker = "JUnderscoreCheck";
    for source in [
        "class A { void m() { int _ = 1; } }",
        "class A { void m() { for (int _ : values) {} } }",
        "class A { void m() { try {} catch (Exception _) {} } }",
        "class A { void m() { try (R _ = open()) {} } }",
        "class A { Object x = _ -> 1; }",
        "class A { Object x = (_, value) -> value; }",
        "class A { Object x = (int _) -> 1; }",
        "class A { boolean m(Object o) { return o instanceof R(_); } }",
        "class A { void m(Object o) { switch(o) { case final _ -> {} } } }",
        "class A { boolean m(Object o) { return o instanceof String _; } }",
    ] {
        count_at(source, checker, JUnderscoreNotAllowed, at_release(22), 0);
        count_at(source, checker, JUnderscoreAsIdentifier, at_release(21), 1);
    }
    let pattern = "class A { void m(Object o) { switch(o) { case final _ -> {} } } }";
    let mut preview = at_release(21);
    preview.java_compiler = JavaVersion(21);
    let diagnostics = super::check(pattern, checker, JPreviewFeatureDisabled, preview);
    assert_eq!(diagnostics.len(), 1, "{pattern}: {diagnostics:?}");
    let range = diagnostics[0].range;
    assert_eq!(
        &pattern[usize::from(range.start())..usize::from(range.end())],
        "_"
    );
    preview.java_preview = true;
    count_at(pattern, checker, JPreviewFeatureDisabled, preview, 0);
    for source in [
        "class A { int _; }",
        "class A { void m(int _) {} }",
        "record A(int _) {}",
        "class A { void m() { int x = _; } }",
        "class A { boolean m(Object o) { return o instanceof _; } }",
        "class A { void m(Object o) { switch(o) { case _ -> {} } } }",
    ] {
        count_at(source, checker, JUnderscoreNotAllowed, at_release(22), 1);
        count_at(source, checker, JUnderscoreAsIdentifier, at_release(21), 1);
    }
}

#[test]
fn restricted_type_warnings_skip_unchecked_positions_and_anchor_variable_names() {
    let checker = "JRestrictedNameBelowRelease";
    for (source, name) in [
        ("class A { void m() { record value; } }", "value"),
        ("class A { void m() { record[] values; } }", "values"),
        (
            "class A { void m() { for (record item : values) {} } }",
            "item",
        ),
        ("class A { record value; }", "record"),
        ("class A { void m(record value) {} }", "record"),
    ] {
        let diagnostics = super::check(source, checker, FutureRestrictedTypeName, at_release(13));
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(
            usize::from(diagnostics[0].reported_at()),
            source.find(name).unwrap(),
            "{source}"
        );
    }
    for source in [
        "class A { Object x = new record(); }",
        "class A { Object x = new record[1]; }",
        "class A { Object x = record.class; }",
        "class A { Object x = record::new; }",
        "class A { void m() throws record {} }",
        "class A { pkg.record value; }",
    ] {
        count_at(source, checker, FutureRestrictedTypeName, at_release(13), 0);
    }
    count_at(
        "class A { Object x = new Box<record>(); }",
        checker,
        FutureRestrictedTypeName,
        at_release(13),
        1,
    );
}

#[test]
fn direct_context_adapter_applies_the_default_target_to_registered_nodes() {
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_parser_java::parse_java_raw;
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::{ParseMode, SyntaxNode};
    use vlie_syntax_kind::SyntaxKind;

    for (name, kind, source, expected) in [
        (
            "JStructureCheck",
            SyntaxKind::CLASS_TYPE,
            "class A { record value; }",
            Some(JRestrictedTypeNotAllowed),
        ),
        (
            "Var",
            SyntaxKind::LOCAL_VAR_DECL,
            "class A { void m() { var a; } }",
            Some(JVarWithoutInitializer),
        ),
        (
            "MixedLambdaParameterTypes",
            SyntaxKind::LAMBDA_EXPR,
            "class A { Object f = (var a, String b) -> a; }",
            Some(JMixedLambdaParameterTypes),
        ),
        (
            "JRecordVersionCheck",
            SyntaxKind::RECORD_DECL,
            "record A(int v) {}",
            None,
        ),
    ] {
        let owner = all_checks()
            .iter()
            .find(|candidate| candidate.name() == name)
            .unwrap();
        let parse = parse_java_raw(source, ParseMode::Full);
        let root = SyntaxNode::new_root(parse.green().clone());
        let parents = ParentMap::build(&root);
        let node = root.descendants().find(|node| node.kind() == kind).unwrap();
        let mut direct = Vec::new();
        owner.visit(&node, &parents, FileId::new(0), Language::Java, &mut direct);
        let contextual = run_checks(
            &root,
            &parents,
            FileId::new(0),
            Language::Java,
            std::slice::from_ref(owner),
            TargetVersions::default(),
        );
        assert_eq!(
            direct.len(),
            usize::from(expected.is_some()),
            "{source}: {direct:?}"
        );
        if let Some(expected) = expected {
            assert_eq!(direct[0].kind, expected, "{source}");
        }
        assert_eq!(direct.len(), contextual.len(), "{source}");
        for (one, other) in direct.iter().zip(contextual) {
            assert_eq!(one.kind, other.kind, "{source}");
            assert_eq!(one.range, other.range, "{source}");
            assert_eq!(one.reported_at(), other.reported_at(), "{source}");
        }
    }
}

#[test]
fn direct_checks_do_not_report_diagnostics_on_unrelated_kinds() {
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_parser_java::parse_java_raw;
    use vlie_syntax::analysis::{ParentMap, SyntaxContext};
    use vlie_syntax::parser::{ParseMode, SyntaxNode};
    use vlie_syntax_kind::SyntaxKind;

    let source = "abstract class A extends B { abstract void method(); }";
    let parse = parse_java_raw(source, ParseMode::Full);
    let root = SyntaxNode::new_root(parse.green().clone());
    let parents = ParentMap::build(&root);
    let node = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::CLASS_DECL)
        .unwrap();
    for name in [
        "JAnnotationInterfaceExtends",
        "JAnnotatedRecordPattern",
        "JavaMethodDeclCheck",
        "IntegerOverflow",
        "FloatRange",
        "UnexpectedFunctionalExpression",
        "MixedSwitchStyles",
        "SwitchLabelStructure",
        "ModifierList",
        "JRecordVersionCheck",
        "JTextBlockCheck",
        "JPatternMatchingVersionCheck",
        "JSwitchExpressionVersionCheck",
        "MixedLambdaParameterTypes",
        "TypeDeclInStatementPosition",
        "JModuleImportVersionCheck",
        "JPossibleHeapPollutionVarargs",
        "JRedundantSafeVarargs",
        "VarargNotLastParameter",
        "MultipleVarargParameters",
        "Var",
        "JUnderscoreCheck",
        "JEmptyIfBody",
        "JTrailingWhitespaceInTextBlock",
        "JInconsistentTextBlockIndentation",
        "TryWithoutCatchFinally",
        "InvalidTryResourceExpression",
        "RedundantStrictfp",
        "ModifierOnLocalVariable",
        "CatchParameterWithIllegalModifier",
        "JYieldTypeReference",
        "VoidNotAllowedHere",
        "JSafeVarargsOnInvalidMethod",
        "ControlFlow",
        "JUndefinedLabel",
        "DuplicateLabel",
        "JavaTypeMemberCheck",
    ] {
        let owner = all_checks()
            .iter()
            .find(|owner| owner.name() == name)
            .unwrap();
        let unrelated = if name == "TypeDeclInStatementPosition" {
            root.descendants()
                .find(|node| node.kind() == SyntaxKind::METHOD_DECL)
                .unwrap()
        } else {
            node.clone()
        };
        assert!(
            !owner.interested_kinds().contains(&unrelated.kind()),
            "{name}"
        );
        let mut diagnostics = Vec::new();
        owner.visit(
            &unrelated,
            &parents,
            FileId::new(0),
            Language::Java,
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty(), "{name}: {diagnostics:?}");
        owner.visit_with_context(
            &unrelated,
            &parents,
            &SyntaxContext::new(TargetVersions::default()),
            FileId::new(0),
            Language::Java,
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty(), "{name}: {diagnostics:?}");
    }
    let source = "interface A extends B {}";
    let parse = parse_java_raw(source, ParseMode::Full);
    let root = SyntaxNode::new_root(parse.green().clone());
    let node = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::INTERFACE_DECL)
        .unwrap();
    let owner = all_checks()
        .iter()
        .find(|owner| owner.name() == "JAnnotationInterfaceExtends")
        .unwrap();
    assert!(
        node.children()
            .any(|child| child.kind() == SyntaxKind::EXTENDS_LIST)
    );
    let mut diagnostics = Vec::new();
    owner.visit(
        &node,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Java,
        &mut diagnostics,
    );
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
}

#[test]
fn parenthesized_yield_statement_is_a_future_call_only_before_java_14() {
    for (value, release, expected) in [
        ("(1)", 13, &["yield"][..]),
        ("(1)", 14, &[][..]),
        ("1", 13, &[][..]),
    ] {
        let source = format!(
            concat!(
                "class A {{ int m(int x) {{ return switch(x) {{ ",
                "default: yield {}; }}; }} }}"
            ),
            value
        );
        let root = vlie_parser_java::parse_java_raw(&source, vlie_syntax::ParseMode::Full).cst();
        assert!(
            root.descendants()
                .any(|node| node.kind() == vlie_syntax_kind::SyntaxKind::YIELD_STMT),
            "{source}"
        );
        let diagnostics = super::check(
            &source,
            "JFutureYieldStatement",
            FutureYieldStatement,
            at_release(release),
        );
        let actual: Vec<_> = diagnostics.iter().map(|d| &source[d.range]).collect();
        assert_eq!(actual, expected, "{source}, release {release}");
    }
}
