// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, forced_preview_at, offset_of, preview_at, raw, run_check, run_check_all,
    run_on_root, slice,
};

const FEATURE_GATE: &str = "JFeatureGateCheck";
const UNDERSCORE: &str = "JUnderscoreCheck";

fn arg_strs(diagnostic: &Diagnostic) -> Vec<&str> {
    diagnostic.args.iter().map(AsRef::as_ref).collect()
}

#[test]
fn inner_class_static_members_report_every_member_kind_and_modifier_class() {
    for (member, expected_range) in [
        ("static int field;", "field"),
        ("static void method() {}", "method"),
        ("static {}", "static {}"),
        ("interface Member {}", "interface"),
        ("enum Member {}", "enum"),
        ("@interface Marker {}", "@"),
    ] {
        let source = format!("class A {{ class Inner {{ {member} }} }}");
        let diagnostics = run_check(
            &source,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(15),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(
            slice(&source, diagnostics[0].range).trim(),
            expected_range,
            "{source}"
        );
        assert_eq!(
            arg_strs(&diagnostics[0]),
            ["A static member of an inner class", "16"],
            "{source}"
        );
        assert_eq!(
            diagnostics[0].javac_stage(),
            Some(JavacStage::Attribution),
            "{source}"
        );
        assert!(
            run_check(
                &source,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                at_release(16),
            )
            .is_empty(),
            "{source} @ 16"
        );
    }

    let multiple = "class A { class Inner { static int a; static void b() {} static {} } }";
    assert_eq!(
        run_check(
            multiple,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(15),
        )
        .len(),
        3
    );

    let static_class = "class A { class Inner { static class Member {} } }";
    let diagnostics = run_check(
        static_class,
        FEATURE_GATE,
        DiagnosticKind::JModifierNotAllowed,
        at_release(15),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(static_class, diagnostics[0].range), "static");
    assert_eq!(
        diagnostics[0].reported_at(),
        offset_of(static_class, "class Member")
    );
    assert!(
        run_check(
            static_class,
            FEATURE_GATE,
            DiagnosticKind::JModifierNotAllowed,
            at_release(16),
        )
        .is_empty()
    );
}

#[test]
fn inner_class_containers_include_enum_body_switch_case_record_and_anonymous() {
    for source in [
        "class A { class Inner { static int v; } }",
        "record R() { class Inner { static int v; } }",
        "class A { Object o = new Object() { static int v; }; }",
        "class A { Object o = new Object() { class Inner { static int v; } }; }",
        "enum E { X { static int v; }; }",
        "enum E { X { class Inner { static int v; } }; }",
        "class A { void m() { class Local { static int v; } } }",
        "enum E { X; class Inner { static int v; } }",
        "class A { void m(int x) { switch (x) { case 1: class Local { static int v; } } } }",
    ] {
        let diagnostics = run_check(
            source,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(15),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(source, diagnostics[0].range).trim(), "v", "{source}");
        assert!(
            run_check(
                source,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                at_release(16),
            )
            .is_empty(),
            "{source} @ 16"
        );
    }

    for non_inner in [
        "class A { static class Nested { static int v; } }",
        "enum E { X; static class Nested { static int v; } }",
        "interface I { class Nested { static int v; } }",
        "class A { static int v; }",
    ] {
        assert!(
            run_check(
                non_inner,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                at_release(15),
            )
            .is_empty(),
            "{non_inner}"
        );
    }
}

#[test]
fn inner_class_static_members_preview_and_forced_preview_behavior() {
    let field = "class A { class Inner { static int v; } }";
    let disabled = run_check(
        field,
        FEATURE_GATE,
        DiagnosticKind::JPreviewFeatureDisabled,
        preview_at(15, false),
    );
    assert_eq!(disabled.len(), 1, "{disabled:?}");
    assert_eq!(
        arg_strs(&disabled[0]),
        ["A static member of an inner class"]
    );
    assert_eq!(disabled[0].javac_stage(), Some(JavacStage::Attribution));

    assert!(
        run_check_all(
            field,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            preview_at(15, true),
        )
        .is_empty()
    );

    let forced_field = run_check(
        field,
        FEATURE_GATE,
        DiagnosticKind::PreviewFeatureUse,
        forced_preview_at(16, true),
    );
    assert_eq!(forced_field.len(), 1, "{forced_field:?}");
    assert_eq!(
        arg_strs(&forced_field[0]),
        ["A static member of an inner class"]
    );
    assert_eq!(forced_field[0].javac_stage(), Some(JavacStage::Attribution));

    let static_class = "class A { class Inner { static class Member {} } }";
    assert!(
        run_check_all(
            static_class,
            FEATURE_GATE,
            DiagnosticKind::JModifierNotAllowed,
            preview_at(15, true),
        )
        .is_empty()
    );
    assert_eq!(
        run_check(
            static_class,
            FEATURE_GATE,
            DiagnosticKind::JModifierNotAllowed,
            preview_at(15, false),
        )
        .len(),
        1
    );
    let forced_class = run_check(
        static_class,
        FEATURE_GATE,
        DiagnosticKind::PreviewFeatureUse,
        forced_preview_at(16, true),
    );
    assert_eq!(forced_class.len(), 1, "{forced_class:?}");
    assert_eq!(slice(static_class, forced_class[0].range), "static");
    assert_eq!(
        forced_class[0].reported_at(),
        offset_of(static_class, "class Member")
    );
    assert_eq!(
        arg_strs(&forced_class[0]),
        ["A static member of an inner class"]
    );
}

#[test]
fn declares_constant_recognizes_qualified_annotated_strings_expressions_and_fallbacks() {
    for constant in [
        "static final java.lang.String S = \"hi\";",
        "static final @Ann String S = \"hi\";",
        "static final java.lang.@Ann String S = \"hi\";",
        "static final int X = -1;",
        "static final int X = (1 + 2);",
        "static final int X = true ? 1 : 2;",
        "static final byte X = (byte) 1;",
        "static final int X = Integer.MAX_VALUE;",
        "static final String S = \"a\" + \"b\";",
        "static final int X = OTHER;",
    ] {
        let source = format!("class A {{ class Inner {{ {constant} }} }}");
        assert!(
            run_check(
                &source,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                at_release(15),
            )
            .is_empty(),
            "{source}"
        );
    }

    for non_constant in [
        "static int X = 1;",
        "static final int X;",
        "static final int X = call();",
        "static final Integer X = 1;",
        "static final String<Object> S = \"hi\";",
    ] {
        let source = format!("class A {{ class Inner {{ {non_constant} }} }}");
        assert_eq!(
            run_check(
                &source,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                at_release(15),
            )
            .len(),
            1,
            "{source}"
        );
    }

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::CLASS_DECL));
    builder.start_node(raw(SyntaxKind::CLASS_BODY));
    builder.start_node(raw(SyntaxKind::CLASS_DECL));
    builder.start_node(raw(SyntaxKind::CLASS_BODY));
    builder.start_node(raw(SyntaxKind::FIELD_DECL));
    builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    builder.token(raw(SyntaxKind::STATIC_KW), "static");
    builder.finish_node();
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    builder.token(raw(SyntaxKind::INT_KW), "int");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let text = root.text().to_string();
    let diagnostics = run_on_root(
        &root,
        FEATURE_GATE,
        DiagnosticKind::JFeatureBelowMinVersion,
        at_release(15),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(&text, diagnostics[0].range), "static int");
}

#[test]
fn underscore_release_eight_silent_and_nine_through_twenty_one_dedup_rules() {
    let all_sites = "class _ { int _; void _() { int _ = 1; int x = _; } }";
    assert!(
        run_check_all(
            all_sites,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreAsIdentifier,
            at_release(8),
        )
        .is_empty()
    );

    let two_unnamed = "class A { void m() { int _ = 1; int _ = 2; } }";
    for release in [9, 21] {
        let diagnostics = run_check(
            two_unnamed,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreAsIdentifier,
            at_release(release),
        );
        assert_eq!(diagnostics.len(), 1, "@ {release}: {diagnostics:?}");
        assert_eq!(arg_strs(&diagnostics[0]), ["an unnamed variable"]);
    }

    let two_invalid = "class A { int _; void _() {} }";
    for release in [9, 21] {
        let diagnostics = run_check(
            two_invalid,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreAsIdentifier,
            at_release(release),
        );
        assert_eq!(diagnostics.len(), 2, "@ {release}: {diagnostics:?}");
    }

    let local = "class A { void m() { int _ = 1; } }";
    let disabled = run_check(
        local,
        UNDERSCORE,
        DiagnosticKind::JPreviewFeatureDisabled,
        preview_at(21, false),
    );
    assert_eq!(disabled.len(), 1, "{disabled:?}");
    assert_eq!(arg_strs(&disabled[0]), ["an unnamed variable"]);
    assert!(
        run_check_all(
            local,
            UNDERSCORE,
            DiagnosticKind::JPreviewFeatureDisabled,
            preview_at(21, true),
        )
        .is_empty()
    );

    let field = "class A { int _; }";
    assert_eq!(
        run_check(
            field,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreAsIdentifier,
            preview_at(21, true),
        )
        .len(),
        1
    );

    assert_eq!(
        run_check(
            two_unnamed,
            UNDERSCORE,
            DiagnosticKind::PreviewFeatureUse,
            forced_preview_at(22, true),
        )
        .len(),
        2
    );
}

#[test]
fn underscore_at_twenty_two_distinguishes_valid_unnamed_sites_from_forbidden_ones() {
    for valid in [
        "class A { void m() { int _ = 1; } }",
        "class A { void m() { for (int _ = 0; ; ) {} } }",
        "class A { void m(int[] xs) { for (int _ : xs) {} } }",
        "class A { void m() { try (R _ = open()) {} } }",
        "class A { void m() { try {} catch (Exception _) {} } }",
        "class A { Object f = _ -> 1; }",
        "class A { Object f = (_, y) -> y; }",
        "class A { Object f = (int _) -> 1; }",
        "class A { boolean m(Object o) { return o instanceof String _; } }",
        "class A { boolean m(Object o) { return o instanceof R(_); } }",
        "class A { void m(Object o) { switch (o) { case final _ -> {} } } }",
        "class A { void m(Object o) { switch (o) { case final _: break; } } }",
    ] {
        let found = run_check_all(
            valid,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreNotAllowed,
            at_release(22),
        );
        assert!(found.is_empty(), "{valid}: {found:?}");
    }

    for forbidden in [
        "class A { int _; }",
        "class A { void _() {} }",
        "class A { void m(int _) {} }",
        "class A { A(int _) {} }",
        "record R(int _) {}",
        "class _ {}",
        "class A { void m() { int x = _; } }",
    ] {
        let diagnostics = run_check(
            forbidden,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreNotAllowed,
            at_release(22),
        );
        assert_eq!(diagnostics.len(), 1, "{forbidden}: {diagnostics:?}");
        assert_eq!(
            slice(forbidden, diagnostics[0].range).trim(),
            "_",
            "{forbidden}"
        );
    }
}

#[test]
fn underscore_with_brackets_reported_at_twenty_two_but_not_twenty_one() {
    for source in [
        "class A { void m() { int _[] = null; } }",
        "class A { void m(int[][] xss) { for (int _ @Ann [] : xss) {} } }",
        "class A { void m() { try (R _[] = open()) {} } }",
        "class A { Object f = (int _[]) -> 1; }",
    ] {
        let at_22 = run_check(
            source,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreWithBrackets,
            at_release(22),
        );
        assert_eq!(at_22.len(), 1, "{source} @ 22: {at_22:?}");
        assert_eq!(slice(source, at_22[0].range).trim(), "_", "{source}");

        let at_21_brackets = run_check(
            source,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreWithBrackets,
            at_release(21),
        );
        assert!(
            at_21_brackets.is_empty(),
            "{source} @ 21: {at_21_brackets:?}"
        );
        assert_eq!(
            run_check(
                source,
                UNDERSCORE,
                DiagnosticKind::JUnderscoreAsIdentifier,
                at_release(21),
            )
            .len(),
            1,
            "{source} @ 21 identifier"
        );
    }

    let valid = "class A { void m() { int[] _ = null; } }";
    assert!(
        run_check_all(
            valid,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreWithBrackets,
            at_release(22),
        )
        .is_empty()
    );
}

#[test]
fn unnamed_pattern_switch_case_record_component_range_and_instanceof_rejection() {
    let bare_case = "class A { void m(Object o) { switch (o) { case _: break; } } }";
    let diagnostics = run_check(
        bare_case,
        UNDERSCORE,
        DiagnosticKind::JUnderscoreNotAllowed,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(bare_case, diagnostics[0].range), "_");

    let modified_case = "class A { void m(Object o) { switch (o) { case final _: break; } } }";
    assert!(
        run_check_all(
            modified_case,
            UNDERSCORE,
            DiagnosticKind::JUnderscoreNotAllowed,
            at_release(22),
        )
        .is_empty()
    );
    let at_21 = run_check(
        modified_case,
        UNDERSCORE,
        DiagnosticKind::JUnderscoreAsIdentifier,
        at_release(21),
    );
    assert_eq!(at_21.len(), 1, "{at_21:?}");
    assert_eq!(slice(modified_case, at_21[0].range), "_");

    let modified_record = "class A { boolean m(Object o) { return o instanceof R(final _); } }";
    let at_21_rec = run_check(
        modified_record,
        UNDERSCORE,
        DiagnosticKind::JUnderscoreAsIdentifier,
        at_release(21),
    );
    assert_eq!(at_21_rec.len(), 1, "{at_21_rec:?}");
    assert_eq!(slice(modified_record, at_21_rec[0].range), "_");
    let preview_rec = run_check(
        modified_record,
        UNDERSCORE,
        DiagnosticKind::JPreviewFeatureDisabled,
        preview_at(21, false),
    );
    assert_eq!(preview_rec.len(), 1, "{preview_rec:?}");
    assert_eq!(slice(modified_record, preview_rec[0].range), "_");

    let instanceof_unnamed = "class A { boolean m(Object o) { return o instanceof _; } }";
    let diagnostics = run_check(
        instanceof_unnamed,
        UNDERSCORE,
        DiagnosticKind::JUnderscoreNotAllowed,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(instanceof_unnamed, diagnostics[0].range), "_");
}
