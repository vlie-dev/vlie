// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{direct_visit, parse_root, raw, run_check, run_on_root, slice};

const EXTENDS_CHECK: &str = "JAnnotationInterfaceExtends";
const DEFAULT_CHECK: &str = "JDefaultValueOutsideAnnotationInterface";
const RECORD_PATTERN_CHECK: &str = "JAnnotatedRecordPattern";

#[test]
fn annotation_interface_without_extends_and_ordinary_interface_are_accepted() {
    for source in [
        "@interface Plain {}",
        "public @interface Marker { int value() default 0; }",
        "interface Ordinary extends Base, Other {}",
    ] {
        let diags = run_check(
            source,
            EXTENDS_CHECK,
            DiagnosticKind::AnnotationInterfaceExtends,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn annotation_interface_extends_reports_only_first_supertype_with_exact_range() {
    for (source, expected) in [
        ("@interface A extends Base {}", "Base"),
        ("@interface A extends First, Second, Third {}", "First"),
        (
            "@interface A extends pkg.Base<String>, Other {}",
            "pkg.Base<String>",
        ),
    ] {
        let root = parse_root(source);
        let first_type = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::EXTENDS_LIST)
            .and_then(|list| list.children().next())
            .expect("first supertype child");
        let diags = run_on_root(
            &root,
            EXTENDS_CHECK,
            DiagnosticKind::AnnotationInterfaceExtends,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::AnnotationInterfaceExtends);
        assert_eq!(diags[0].range, first_type.text_range(), "{source}");
        assert_eq!(slice(source, diags[0].range).trim(), expected, "{source}");
    }
}

#[test]
fn annotation_interface_extends_falls_back_to_list_range_when_no_type_child_exists() {
    let source = "@interface A extends , {}";
    let root = parse_root(source);
    let extends_list = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::EXTENDS_LIST)
        .expect("recovered extends list");
    assert!(extends_list.children().next().is_none(), "{source}");
    let diags = run_on_root(
        &root,
        EXTENDS_CHECK,
        DiagnosticKind::AnnotationInterfaceExtends,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{source}: {diags:?}");
    assert_eq!(diags[0].range, extends_list.text_range());
    assert_eq!(slice(source, diags[0].range).trim(), ",");

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::ANNOTATION_DECL));
    builder.start_node(raw(SyntaxKind::EXTENDS_LIST));
    builder.token(raw(SyntaxKind::COMMA), ",");
    builder.finish_node();
    builder.finish_node();
    let synthetic = SyntaxNode::new_root(builder.finish());
    let list = synthetic
        .descendants()
        .find(|n| n.kind() == SyntaxKind::EXTENDS_LIST)
        .expect("synthetic extends list");
    let diags = run_on_root(
        &synthetic,
        EXTENDS_CHECK,
        DiagnosticKind::AnnotationInterfaceExtends,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].range, list.text_range());

    let empty_extends = "@interface A extends {}";
    let empty_diags = run_check(
        empty_extends,
        EXTENDS_CHECK,
        DiagnosticKind::AnnotationInterfaceExtends,
        TargetVersions::default(),
    );
    assert_eq!(empty_diags.len(), 1, "{empty_extends}: {empty_diags:?}");
    assert!(empty_diags[0].range.is_empty(), "{empty_diags:?}");
}

#[test]
fn default_value_rejected_across_all_non_annotation_owners() {
    for source in [
        "class C { int val() default 1; }",
        "interface I { int val() default 1; }",
        "enum E { A; int val() default 1; }",
        "enum E { A { int val() default 1; }; }",
        "record R(int x) { int val() default 1; }",
        "class C { Object o = new Object() { int val() default 1; }; }",
        "@interface Outer { class Inner { int val() default 1; } }",
        "@interface Outer { interface Inner { int val() default 1; } }",
    ] {
        let root = parse_root(source);
        let method_name = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::METHOD_DECL)
            .and_then(|m| m.children().find(|c| c.kind() == SyntaxKind::NAME))
            .expect("method name");
        let diags = run_on_root(
            &root,
            DEFAULT_CHECK,
            DiagnosticKind::DefaultValueOutsideAnnotationInterface,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::DefaultValueOutsideAnnotationInterface
        );
        assert_eq!(diags[0].range, method_name.text_range(), "{source}");
        assert_eq!(slice(source, diags[0].range).trim(), "val", "{source}");
    }
}

#[test]
fn default_value_allowed_in_annotation_interface_and_ignored_without_default_keyword() {
    for source in [
        "@interface Ann { int val() default 1; }",
        "class Outer { @interface Ann { String val() default \"\"; } }",
        "interface I { default int val() { return 1; } }",
        "class C { int val() { return 1; } }",
    ] {
        let diags = run_check(
            source,
            DEFAULT_CHECK,
            DiagnosticKind::DefaultValueOutsideAnnotationInterface,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn detached_method_with_default_value_emits_nothing_and_nameless_falls_back_to_method_range() {
    let source = "class C { int val() default 1; }";
    let parsed = parse_root(source);
    let method = parsed
        .descendants()
        .find(|n| n.kind() == SyntaxKind::METHOD_DECL)
        .expect("method decl");
    let detached = SyntaxNode::new_root(method.green().to_owned());
    let detached_diags = run_on_root(
        &detached,
        DEFAULT_CHECK,
        DiagnosticKind::DefaultValueOutsideAnnotationInterface,
        TargetVersions::default(),
    );
    assert!(detached_diags.is_empty(), "{detached_diags:?}");

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::CLASS_DECL));
    builder.start_node(raw(SyntaxKind::CLASS_BODY));
    builder.start_node(raw(SyntaxKind::METHOD_DECL));
    builder.token(raw(SyntaxKind::DEFAULT_KW), "default");
    builder.token(raw(SyntaxKind::INT_LITERAL), "1");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let nameless = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::METHOD_DECL)
        .expect("nameless method");
    let diags = run_on_root(
        &root,
        DEFAULT_CHECK,
        DiagnosticKind::DefaultValueOutsideAnnotationInterface,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].range, nameless.text_range());
}

#[test]
fn annotated_record_pattern_reports_exact_annotation_ranges_including_nested_and_switch() {
    let source = concat!(
        "class C { void m(Object o) { ",
        "boolean a = o instanceof @A @B(1) Outer(@InnerAnn Inner(int x), int y); ",
        "switch (o) { case @Sw Outer(int z) -> {} case Outer(int w) -> {} default -> {} } ",
        "} }"
    );
    let root = parse_root(source);
    let diags = run_on_root(
        &root,
        RECORD_PATTERN_CHECK,
        DiagnosticKind::AnnotatedRecordPattern,
        TargetVersions::default(),
    );
    let texts: Vec<_> = diags
        .iter()
        .map(|d| slice(source, d.range).trim())
        .collect();
    assert_eq!(texts, ["@A", "@B(1)", "@InnerAnn", "@Sw"], "{diags:?}");

    let expected_ranges: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::RECORD_PATTERN)
        .flat_map(|rp| {
            rp.children()
                .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                .flat_map(|ml| ml.children())
                .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
                .map(|a| a.text_range())
        })
        .collect();
    let actual_ranges: Vec<_> = diags.iter().map(|d| d.range).collect();
    assert_eq!(actual_ranges, expected_ranges);
}

#[test]
fn record_pattern_with_final_only_or_component_annotations_emits_nothing() {
    for source in [
        "class C { boolean m(Object o) { return o instanceof final R(int x); } }",
        "class C { boolean m(Object o) { return o instanceof R(@Ann int x); } }",
        "class C { boolean m(Object o) { return o instanceof @Ann String s; } }",
    ] {
        let diags = run_check(
            source,
            RECORD_PATTERN_CHECK,
            DiagnosticKind::AnnotatedRecordPattern,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn direct_visit_on_unrelated_syntax_kinds_emits_no_annotation_syntax_diagnostics() {
    let source = concat!(
        "class C extends Base { @Ann int x; ",
        "void m(Object o) { boolean b = o instanceof String s; } }"
    );
    let root = parse_root(source);
    for (check_name, code, kind) in [
        (
            EXTENDS_CHECK,
            DiagnosticKind::AnnotationInterfaceExtends,
            SyntaxKind::CLASS_DECL,
        ),
        (
            DEFAULT_CHECK,
            DiagnosticKind::DefaultValueOutsideAnnotationInterface,
            SyntaxKind::FIELD_DECL,
        ),
        (
            RECORD_PATTERN_CHECK,
            DiagnosticKind::AnnotatedRecordPattern,
            SyntaxKind::TYPE_PATTERN,
        ),
    ] {
        let node = root
            .descendants()
            .find(|n| n.kind() == kind)
            .unwrap_or_else(|| panic!("missing {kind:?}"));
        let diags = direct_visit(&node, &root, check_name, code);
        assert!(diags.is_empty(), "{check_name} on {kind:?}: {diags:?}");
    }
}
