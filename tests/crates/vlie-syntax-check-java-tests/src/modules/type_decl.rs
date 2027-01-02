// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{GreenNodeBuilder, TextSize};
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    direct_visit, end_of, offset_of, parse_root, raw, run_check, run_check_all, run_on_root, slice,
};

const DECL_CHECK: &str = "JavaTypeDeclCheck";
const MEMBER_CHECK: &str = "JavaTypeMemberCheck";

#[test]
fn generic_enum_reports_exact_type_param_list_range_with_and_without_implements() {
    for (source, expected) in [
        ("enum E<T> { A }", "<T>"),
        (
            "enum E<T extends Number, U> implements Runnable { A; public void run() {} }",
            "<T extends Number, U>",
        ),
    ] {
        let root = parse_root(source);
        let type_params = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::TYPE_PARAM_LIST)
            .expect("enum type parameter list");
        let diags = run_on_root(
            &root,
            DECL_CHECK,
            DiagnosticKind::GenericEnum,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::GenericEnum);
        assert_eq!(diags[0].range, type_params.text_range(), "{source}");
        assert_eq!(slice(source, diags[0].range).trim(), expected, "{source}");
    }

    for valid in [
        "enum E implements Runnable { A; public void run() {} }",
        "class C<T> {}",
        "interface I<T> {}",
        "record R<T>(T x) {}",
    ] {
        let diags = run_check(
            valid,
            DECL_CHECK,
            DiagnosticKind::GenericEnum,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn sealed_local_types_in_block_and_switch_case_report_full_modifier_span() {
    for (source, expected) in [
        ("class A { void m() { sealed class B {} } }", "sealed"),
        (
            "class A { void m() { non-sealed class B {} } }",
            "non-sealed",
        ),
        ("class A { void m() { sealed interface I {} } }", "sealed"),
        (
            "class A { void m() { non-sealed interface I {} } }",
            "non-sealed",
        ),
        ("class A { void m() { sealed enum E { X } } }", "sealed"),
        (
            "class A { void m() { non-sealed enum E { X } } }",
            "non-sealed",
        ),
        (
            "class A { void m(int x) { switch (x) { case 1: sealed class B {} } } }",
            "sealed",
        ),
        (
            "class A { void m(int x) { switch (x) { case 1: non-sealed class B {} } } }",
            "non-sealed",
        ),
        (
            "class A { void m(int x) { switch (x) { default: sealed interface I {} } } }",
            "sealed",
        ),
    ] {
        let diags = run_check(
            source,
            DECL_CHECK,
            DiagnosticKind::SealedLocalClass,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(source, diags[0].range), expected, "{source}");
        assert_eq!(diags[0].range.len(), TextSize::of(expected), "{source}");
    }

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::BLOCK));
    builder.start_node(raw(SyntaxKind::CLASS_DECL));
    builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    builder.token(raw(SyntaxKind::IDENT), "non");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let partial_root = SyntaxNode::new_root(builder.finish());
    let text = partial_root.text().to_string();
    let diags = run_on_root(
        &partial_root,
        DECL_CHECK,
        DiagnosticKind::SealedLocalClass,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(&text, diags[0].range), "non");

    for allowed in [
        "sealed class A permits B {} non-sealed class B extends A {}",
        "sealed interface I permits J {} non-sealed interface J extends I {}",
        "class Outer { sealed class Inner {} non-sealed interface Sub {} }",
        "class A { void m() { final class B {} abstract class C {} record R() {} } }",
    ] {
        let diags = run_check(
            allowed,
            DECL_CHECK,
            DiagnosticKind::SealedLocalClass,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{allowed}: {diags:?}");
    }
}

#[test]
fn record_with_extends_clause_reports_clause_range_and_header_end_reported_at() {
    for (source, clause, header_end) in [
        ("record R(int x) extends Base {}", "extends Base", "(int x)"),
        (
            "record R(int x) /* c */ extends Base implements I {}",
            "extends Base",
            "(int x)",
        ),
        ("record R(int x) extends A, B {}", "extends A, B", "(int x)"),
    ] {
        let diags = run_check(
            source,
            DECL_CHECK,
            DiagnosticKind::JRecordWithExtendsClause,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(source, diags[0].range), clause, "{source}");
        assert_eq!(
            diags[0].reported_at(),
            end_of(source, header_end),
            "{source}"
        );
    }

    let valid = "record R(int x) implements A, B {}";
    let diags = run_check(
        valid,
        DECL_CHECK,
        DiagnosticKind::JRecordWithExtendsClause,
        TargetVersions::default(),
    );
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn interface_and_annotation_constructors_and_annotation_method_bodies_report_exact_ranges() {
    for source in ["interface A { A() {} }", "@interface A { A() {} }"] {
        let root = parse_root(source);
        let ctor = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::CONSTRUCTOR_DECL)
            .expect("constructor decl");
        let diags = run_on_root(
            &root,
            MEMBER_CHECK,
            DiagnosticKind::JInterfaceWithConstructor,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::JInterfaceWithConstructor);
        assert_eq!(diags[0].range, ctor.text_range(), "{source}");
        assert_eq!(slice(source, diags[0].range).trim(), "A() {}");
    }

    for source in [
        "@interface A { int n() { return 1; } }",
        "@interface A { default int n() { return 1; } }",
    ] {
        let root = parse_root(source);
        let block = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::BLOCK)
            .expect("method block");
        let diags = run_on_root(
            &root,
            MEMBER_CHECK,
            DiagnosticKind::JAnnotationTypeWithBody,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::JAnnotationTypeWithBody);
        assert_eq!(diags[0].range, block.text_range(), "{source}");
        assert_eq!(slice(source, diags[0].range).trim(), "{ return 1; }");
    }

    for valid in [
        "@interface A { int n() default 1; }",
        "interface A { default int n() { return 1; } }",
        "class A { A() {} }",
    ] {
        let diags = run_check_all(
            valid,
            MEMBER_CHECK,
            DiagnosticKind::JInterfaceWithConstructor,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn record_initializers_fields_anonymous_classes_and_checked_at_behave_accurately() {
    let init_src = "record R(int x) { { int y = 1; } static { int z = 2; } }";
    let root = parse_root(init_src);
    let instance_init = root
        .descendants()
        .find(|n| {
            n.kind() == SyntaxKind::INITIALIZER_BLOCK
                && !n
                    .children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::STATIC_KW)
        })
        .expect("instance initializer");
    let diags = run_on_root(
        &root,
        MEMBER_CHECK,
        DiagnosticKind::JRecordWithInstanceInitializer,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::JRecordWithInstanceInitializer
    );
    assert_eq!(diags[0].range, instance_init.text_range());
    assert_eq!(slice(init_src, diags[0].range).trim(), "{ int y = 1; }");

    let anon_src = "record R(int x) { static Object O = new Object() { int f; { } }; }";
    let diags = run_check_all(
        anon_src,
        MEMBER_CHECK,
        DiagnosticKind::RecordInstanceField,
        TargetVersions::default(),
    );
    assert!(diags.is_empty(), "{anon_src}: {diags:?}");

    let multi_field = "record R(int x) { int first, second; void m() {} }";
    let diags = run_check(
        multi_field,
        MEMBER_CHECK,
        DiagnosticKind::RecordInstanceField,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(multi_field, diags[0].range).trim(), "first");
    assert_eq!(diags[0].checked_at(), Some(offset_of(multi_field, "void")));

    let trailing_field = "record R(int x) { int only; }";
    let diags = run_check(
        trailing_field,
        MEMBER_CHECK,
        DiagnosticKind::RecordInstanceField,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].checked_at(), Some(offset_of(trailing_field, "}")));

    for valid in [
        "record R(int x) { static int a, b; }",
        "record R(int x) { int missingSemi }",
    ] {
        let diags = run_check(
            valid,
            MEMBER_CHECK,
            DiagnosticKind::RecordInstanceField,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn interface_and_annotation_field_missing_initializer_reports_separator_after_trivia() {
    let multi = "interface I { int x = 1, y; }";
    let diags = run_check(
        multi,
        MEMBER_CHECK,
        DiagnosticKind::JExpectedEq,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(multi, diags[0].range), ";");
    assert_eq!(diags[0].range.start(), offset_of(multi, ";"));

    let with_trivia = "interface I { int x /* c1 */ , y = 1, z /* c2 */ ; }";
    let diags = run_check(
        with_trivia,
        MEMBER_CHECK,
        DiagnosticKind::JExpectedEq,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert_eq!(slice(with_trivia, diags[0].range), ",");
    assert_eq!(diags[0].range.start(), offset_of(with_trivia, ", y"));
    assert_eq!(slice(with_trivia, diags[1].range), ";");
    assert_eq!(diags[1].range.start(), offset_of(with_trivia, ";"));

    let ann = "@interface Ann { int a, b = 2, c; }";
    let diags = run_check(
        ann,
        MEMBER_CHECK,
        DiagnosticKind::JExpectedEq,
        TargetVersions::default(),
    );
    let seps: Vec<_> = diags.iter().map(|d| slice(ann, d.range)).collect();
    assert_eq!(seps, [",", ";"], "{diags:?}");

    for allowed in [
        "class C { int x, y; }",
        "enum E { A; int x, y; }",
        "interface I { int x = 1, y = 2; }",
    ] {
        let diags = run_check(
            allowed,
            MEMBER_CHECK,
            DiagnosticKind::JExpectedEq,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{allowed}: {diags:?}");
    }
}

#[test]
fn direct_visit_on_unrelated_kinds_emits_no_type_decl_or_member_diagnostics() {
    let source = "class C { void m() { int x = 1; } }";
    let root = parse_root(source);
    for kind in [
        SyntaxKind::METHOD_DECL,
        SyntaxKind::LOCAL_VAR_DECL,
        SyntaxKind::BLOCK,
    ] {
        let node = root.descendants().find(|n| n.kind() == kind).expect("node");
        assert!(
            direct_visit(&node, &root, DECL_CHECK, DiagnosticKind::GenericEnum).is_empty(),
            "{kind:?}"
        );
    }
    let class_node = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("class decl");
    assert!(
        direct_visit(
            &class_node,
            &root,
            MEMBER_CHECK,
            DiagnosticKind::JExpectedEq,
        )
        .is_empty()
    );
}
