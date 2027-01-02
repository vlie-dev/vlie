// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::JavaVersion;
use vlie_diagnostics::DiagnosticKind::*;

use super::{at_release, count_at};
use vlie_syntax_check_java::all_checks;

#[test]
fn registry_exposes_language_scope_and_diagnostic_ownership() {
    use vlie_core::Language;
    let registry = all_checks();
    assert_eq!(registry.len(), 51);
    assert!(std::ptr::eq(registry, all_checks()));
    for check in registry {
        assert_eq!(check.languages(), &[Language::Java]);
        assert!(!check.interested_kinds().is_empty(), "{}", check.name());
        assert!(!check.codes().is_empty(), "{}", check.name());
    }
}

#[test]
fn dedicated_feature_gates_distinguish_last_unsupported_and_first_final_release() {
    for (name, code, release, source) in [
        (
            "JTextBlockCheck",
            JTextBlockBelowMinVersion,
            15,
            "class A { String s = \"\"\"\nx\n\"\"\"; }",
        ),
        (
            "JRecordVersionCheck",
            JRecordBelowMinVersion,
            16,
            "record A(int x) {}",
        ),
        (
            "JSealedClassVersionCheck",
            JSealedClassBelowMinVersion,
            17,
            "sealed class A {}",
        ),
        (
            "JSwitchExpressionVersionCheck",
            JSwitchExpressionBelowMinVersion,
            14,
            "class A { int m(int x) { return switch (x) { default -> 0; }; } }",
        ),
        (
            "JPatternMatchingVersionCheck",
            JPatternMatchingInstanceofBelowMinVersion,
            16,
            "class A { boolean m(Object x) { return x instanceof String s; } }",
        ),
        (
            "JPatternMatchingVersionCheck",
            JPatternMatchingSwitchBelowMinVersion,
            21,
            "class A { int m(Object x) { return switch (x) { case String s -> 1; default -> 0; }; } }",
        ),
        (
            "JPatternMatchingVersionCheck",
            JRecordPatternsBelowMinVersion,
            21,
            "class A { boolean m(Object x) { return x instanceof R(int n); } }",
        ),
        (
            "JModuleImportVersionCheck",
            JModuleImportsBelowMinVersion,
            25,
            "import module java.base; class A {}",
        ),
        (
            "JCompactSourceFileVersionCheck",
            JCompactSourceFileBelowMinVersion,
            25,
            "void main() {}",
        ),
    ] {
        count_at(source, name, code, at_release(release - 1), 1);
        count_at(source, name, code, at_release(release), 0);
    }
}

#[test]
fn preview_requires_its_own_compiler_release_and_enabled_flag() {
    let source = "record A(int n) {}";
    let name = "JRecordVersionCheck";
    let mut target = at_release(15);
    target.java_compiler = JavaVersion(15);
    count_at(source, name, JPreviewFeatureDisabled, target, 1);
    target.java_preview = true;
    count_at(source, name, JPreviewFeatureDisabled, target, 0);
    count_at(source, name, JRecordBelowMinVersion, target, 0);
    target.java_compiler = JavaVersion(16);
    count_at(source, name, JRecordBelowMinVersion, target, 1);
}

#[test]
fn forced_preview_warns_for_each_use_and_disabled_preview_reports_once() {
    let source = "record A(int x) {} record B(int y) {}";
    let name = "JRecordVersionCheck";
    let mut target = at_release(16);
    target.java_force_preview = true;
    count_at(source, name, JPreviewFeatureDisabled, target, 1);
    target.java_preview = true;
    count_at(source, name, PreviewFeatureUse, target, 2);
}

#[test]
fn version_gate_deduplicates_feature_uses_across_one_file() {
    let source = "record A(int n) {} record B(int m) {}";
    count_at(
        source,
        "JRecordVersionCheck",
        JRecordBelowMinVersion,
        at_release(13),
        1,
    );
    count_at(
        "class A {}",
        "JRecordVersionCheck",
        JRecordBelowMinVersion,
        at_release(13),
        0,
    );
}

#[test]
fn plain_instanceof_and_primitive_record_components_are_not_new_primitive_patterns() {
    count_at(
        "class A { boolean m(Object x) { return x instanceof String; } }",
        "JPatternMatchingVersionCheck",
        JPatternMatchingInstanceofBelowMinVersion,
        at_release(8),
        0,
    );
    count_at(
        "class A { boolean m(Object x) { return x instanceof R(int n); } }",
        "JPatternMatchingVersionCheck",
        JPrimitivePatternsUnsupported,
        at_release(21),
        0,
    );
    count_at(
        "class A { boolean m(Object x) { return x instanceof int n; } }",
        "JPatternMatchingVersionCheck",
        JPrimitivePatternsUnsupported,
        at_release(21),
        1,
    );
}

#[test]
fn restricted_type_names_warn_only_below_the_restriction() {
    for (name, release, code) in [
        ("var", 10, RestrictedTypeNameBelowRelease),
        ("yield", 14, RestrictedTypeNameBelowRelease),
        ("record", 16, FutureRestrictedTypeName),
        ("sealed", 17, FutureRestrictedTypeName),
        ("permits", 17, FutureRestrictedTypeName),
    ] {
        let source = format!("class {name} {{}}");
        count_at(
            &source,
            "JRestrictedNameBelowRelease",
            code,
            at_release(release - 1),
            1,
        );
        count_at(
            &source,
            "JRestrictedNameBelowRelease",
            code,
            at_release(release),
            0,
        );
    }
    count_at(
        "class A { int var; }",
        "JRestrictedNameBelowRelease",
        RestrictedTypeNameBelowRelease,
        at_release(8),
        0,
    );
    count_at(
        "class A { p.var x; }",
        "JRestrictedNameBelowRelease",
        RestrictedTypeNameBelowRelease,
        at_release(8),
        0,
    );
}

#[test]
fn yield_type_reference_warning_is_distinct_from_declaration() {
    count_at(
        "class A { yield y; }",
        "JYieldTypeReference",
        RestrictedTypeReference,
        at_release(13),
        1,
    );
    count_at(
        "class yield {}",
        "JYieldTypeReference",
        RestrictedTypeReference,
        at_release(13),
        0,
    );
    count_at(
        "class A { yield y; }",
        "JYieldTypeReference",
        RestrictedTypeReference,
        at_release(14),
        0,
    );
}

#[test]
fn future_yield_statement_distinguishes_unqualified_calls() {
    let source = "class A { void m() { yield(1); } }";
    count_at(
        source,
        "JFutureYieldStatement",
        FutureYieldStatement,
        at_release(13),
        1,
    );
    count_at(
        source,
        "JFutureYieldStatement",
        FutureYieldStatement,
        at_release(14),
        0,
    );
    count_at(
        "class A { void m() { this.yield(1); } }",
        "JFutureYieldStatement",
        FutureYieldStatement,
        at_release(13),
        0,
    );
}

#[test]
fn underscore_identifier_warning_and_unnamed_variable_rules_change_by_release() {
    let field = "class A { int _; }";
    count_at(
        field,
        "JUnderscoreIdentifierBelowRelease9",
        UnderscoreIdentifierBelowRelease9,
        at_release(8),
        1,
    );
    count_at(
        field,
        "JUnderscoreIdentifierBelowRelease9",
        UnderscoreIdentifierBelowRelease9,
        at_release(9),
        0,
    );
    count_at(
        field,
        "JUnderscoreCheck",
        JUnderscoreAsIdentifier,
        at_release(8),
        0,
    );
    count_at(
        field,
        "JUnderscoreCheck",
        JUnderscoreAsIdentifier,
        at_release(9),
        1,
    );
    count_at(
        field,
        "JUnderscoreCheck",
        JUnderscoreNotAllowed,
        at_release(22),
        1,
    );
    count_at(
        "class A { void m() { int _ = 1; } }",
        "JUnderscoreCheck",
        JUnderscoreNotAllowed,
        at_release(22),
        0,
    );
    count_at(
        "class A { void m() { int _[] = null; } }",
        "JUnderscoreCheck",
        JUnderscoreWithBrackets,
        at_release(22),
        1,
    );
}

#[test]
fn shared_feature_gates_respect_the_final_release() {
    for (release, source) in [
        (9, "interface A { private void m() {} }"),
        (9, "class A { void m(R r) { try (r) {} } }"),
        (9, "module m {}"),
        (11, "class A { Object f = (var x) -> x; }"),
        (
            14,
            "class A { void m(int n) { switch (n) { case 0, 1: break; } } }",
        ),
        (
            14,
            "class A { void m(int n) { switch (n) { case 0 -> {} } } }",
        ),
        (16, "class A { void m() { enum E { X } } }"),
    ] {
        count_at(
            source,
            "JFeatureGateCheck",
            JFeatureBelowMinVersion,
            at_release(release - 1),
            1,
        );
        count_at(
            source,
            "JFeatureGateCheck",
            JFeatureBelowMinVersion,
            at_release(release),
            0,
        );
    }
}

#[test]
fn additional_shared_feature_gates_distinguish_sibling_shapes() {
    for (release, source) in [
        (9, "class A { @SafeVarargs private void m(String... s) {} }"),
        (9, "class A { Object x = new A<>() {}; }"),
        (
            21,
            "class A { void m(Object n) { switch (n) { case null -> {} } } }",
        ),
        (25, "class A extends B { A() { int x = 1; super(x); } }"),
        (25, "module m { requires transitive java.base; }"),
    ] {
        count_at(
            source,
            "JFeatureGateCheck",
            JFeatureBelowMinVersion,
            at_release(release - 1),
            1,
        );
        count_at(
            source,
            "JFeatureGateCheck",
            JFeatureBelowMinVersion,
            at_release(release),
            0,
        );
    }
}

#[test]
fn static_nonconstant_inner_class_members_have_an_old_release_restriction() {
    let source = "class A { class B { static int x; static void m() {} } }";
    count_at(
        source,
        "JFeatureGateCheck",
        JFeatureBelowMinVersion,
        at_release(15),
        2,
    );
    count_at(
        source,
        "JFeatureGateCheck",
        JFeatureBelowMinVersion,
        at_release(16),
        0,
    );
    count_at(
        "class A { class B { static final int x = 1; } }",
        "JFeatureGateCheck",
        JFeatureBelowMinVersion,
        at_release(15),
        0,
    );
    count_at(
        "class A { static class B { static int x; } }",
        "JFeatureGateCheck",
        JFeatureBelowMinVersion,
        at_release(15),
        0,
    );
}

#[test]
fn permits_clause_does_not_parse_at_an_old_release() {
    let source = "sealed class A permits B {}";
    count_at(
        source,
        "JSealedClassVersionCheck",
        JExpectedLBrace,
        at_release(14),
        1,
    );
    count_at(
        source,
        "JSealedClassVersionCheck",
        JExpectedLBrace,
        at_release(17),
        0,
    );
    count_at(
        "non-sealed class A {}",
        "JSealedClassVersionCheck",
        JSealedClassBelowMinVersion,
        at_release(14),
        1,
    );
}

#[test]
fn nested_record_patterns_report_the_gate_once() {
    let source = "class A { boolean m(Object x) { return x instanceof R(S(int n)); } }";
    count_at(
        source,
        "JPatternMatchingVersionCheck",
        JRecordPatternsBelowMinVersion,
        at_release(18),
        1,
    );
    count_at(
        source,
        "JPatternMatchingVersionCheck",
        JRecordPatternsBelowMinVersion,
        at_release(21),
        0,
    );
}

#[test]
fn escaped_space_and_text_block_share_the_release_gate() {
    let source = "class A { String s = \"x\\s\"; char c = '\\s'; }";
    count_at(
        source,
        "JTextBlockCheck",
        JTextBlockBelowMinVersion,
        at_release(12),
        1,
    );
    count_at(
        source,
        "JTextBlockCheck",
        JTextBlockBelowMinVersion,
        at_release(15),
        0,
    );
    count_at(
        "class A { String s = \"x\\\\s\"; }",
        "JTextBlockCheck",
        JTextBlockBelowMinVersion,
        at_release(12),
        0,
    );
}

#[test]
fn forced_preview_keeps_the_reported_offset_for_every_use() {
    let source = "interface A { private void first() {} private void second() {} }";
    let mut target = at_release(17);
    target.java_force_preview = true;
    let rejected = super::check(source, "JFeatureGateCheck", JPreviewFeatureDisabled, target);
    assert_eq!(rejected.len(), 1);
    assert_eq!(
        usize::from(rejected[0].reported_at()),
        source.find('(').unwrap()
    );
    let range = rejected[0].range;
    assert_eq!(
        &source[usize::from(range.start())..usize::from(range.end())],
        "private void first"
    );
    assert!(super::check(source, "JFeatureGateCheck", PreviewFeatureUse, target).is_empty());

    target.java_preview = true;
    let warnings = super::check(source, "JFeatureGateCheck", PreviewFeatureUse, target);
    assert_eq!(warnings.len(), 2);
    for (warning, header) in warnings
        .iter()
        .zip(["private void first", "private void second"])
    {
        let start = source.find(header).unwrap();
        assert_eq!(usize::from(warning.range.start()), start, "{header}");
        assert_eq!(
            usize::from(warning.range.end()),
            start + header.len(),
            "{header}"
        );
        assert_eq!(
            usize::from(warning.reported_at()),
            start + header.len(),
            "{header}"
        );
    }
    assert!(super::check(source, "JFeatureGateCheck", JPreviewFeatureDisabled, target).is_empty());

    target.java_force_preview = false;
    assert!(super::check(source, "JFeatureGateCheck", PreviewFeatureUse, target).is_empty());
}

#[test]
fn static_members_of_inner_classes_depend_on_member_and_release() {
    let owner = "JFeatureGateCheck";
    for (member, expected) in [
        ("static int value = 1;", Some("value")),
        ("static void method() {}", Some("method")),
        ("static {}", Some("static {}")),
        ("interface Member {}", Some("interface")),
        ("enum Member {}", Some("enum")),
        ("@interface Marker {}", Some("@")),
        ("static final int VALUE = 1 + 2;", None),
        ("static final String VALUE = \"s\";", None),
        ("static final int VALUE;", Some("VALUE")),
        ("static final Object VALUE = null;", Some("VALUE")),
        ("static final int VALUE = call();", Some("VALUE")),
        ("static final int[] VALUE = {1};", Some("VALUE")),
        ("static final int A = 1, B = call();", Some("A")),
        ("int value;", None),
        ("class Member {}", None),
    ] {
        let source = format!("class A {{ class Inner {{ {member} }} }}");
        let diagnostics = super::check(&source, owner, JFeatureBelowMinVersion, at_release(15));
        assert_eq!(
            diagnostics.len(),
            usize::from(expected.is_some()),
            "{source}: {diagnostics:?}"
        );
        if let Some(expected) = expected {
            let range = diagnostics[0].range;
            assert_eq!(
                source[usize::from(range.start())..usize::from(range.end())].trim(),
                expected,
                "{source}"
            );
        }
        count_at(&source, owner, JFeatureBelowMinVersion, at_release(16), 0);
    }
    // A record has its own version code, never the local-type shared gate.
    count_at(
        "class A { void m() { record R() {} } }",
        owner,
        JFeatureBelowMinVersion,
        at_release(15),
        0,
    );
    let source = "class A { class Inner { static class Member {} } }";
    let diagnostic = super::check(source, owner, JModifierNotAllowed, at_release(15));
    assert_eq!(diagnostic.len(), 1, "{source}: {diagnostic:?}");
    let range = diagnostic[0].range;
    assert_eq!(
        &source[usize::from(range.start())..usize::from(range.end())],
        "static"
    );
    assert_eq!(
        usize::from(diagnostic[0].reported_at()),
        source.find("class Member").unwrap()
    );
    count_at(source, owner, JModifierNotAllowed, at_release(16), 0);
    for source in [
        "class A { static class Nested { static int value; } }",
        "interface A { class Nested { static int value; } }",
        "class A { static int value; }",
    ] {
        count_at(source, owner, JFeatureBelowMinVersion, at_release(15), 0);
    }
    for source in [
        "interface A { Object o = new Object() { private void method() {} }; }",
        "interface A { class Nested { private void method() {} } }",
    ] {
        count_at(source, owner, JFeatureBelowMinVersion, at_release(8), 0);
    }
    for source in [
        "class A { Object o = new Object() { static int value; }; }",
        "class A { void m() { class Local { static int value; } } }",
        "enum A { X { static int value; }; }",
    ] {
        count_at(source, owner, JFeatureBelowMinVersion, at_release(15), 1);
    }
}

#[test]
fn case_default_requires_pattern_switch_and_preserves_feature_precedence() {
    let source = concat!(
        "class A { void m(Object o) { switch (o) {",
        " case null, default -> {} default -> {} } } }"
    );
    for release in [17, 20, 21] {
        count_at(
            source,
            "JPatternMatchingVersionCheck",
            JPatternMatchingSwitchBelowMinVersion,
            at_release(release),
            usize::from(release < 21),
        );
        count_at(
            source,
            "SwitchLabelStructure",
            DuplicateDefaultLabel,
            at_release(release),
            usize::from(release >= 21),
        );
    }
    let mut preview = at_release(20);
    preview.java_compiler = JavaVersion(20);
    count_at(
        source,
        "SwitchLabelStructure",
        DuplicateDefaultLabel,
        preview,
        0,
    );
    preview.java_preview = true;
    count_at(
        source,
        "SwitchLabelStructure",
        DuplicateDefaultLabel,
        preview,
        1,
    );
    count_at(
        "class A { void m(int n) { switch(n) { default -> {} } } }",
        "JPatternMatchingVersionCheck",
        JPatternMatchingSwitchBelowMinVersion,
        at_release(17),
        0,
    );
}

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
        assert!(!owner.interested_kinds().contains(&node.kind()), "{name}");
        let mut diagnostics = Vec::new();
        owner.visit(
            &node,
            &parents,
            FileId::new(0),
            Language::Java,
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty(), "{name}: {diagnostics:?}");
        owner.visit_with_context(
            &node,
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
