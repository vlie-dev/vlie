// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{direct_visit, offset_of, parse_root, raw, run_check, run_on_root, slice};

const CHECK: &str = "JavaMissingDeprecatedAnnotation";
const CODE: DiagnosticKind = DiagnosticKind::JMissingDeprecatedAnnotation;

#[test]
fn reports_exact_declaration_anchor_across_all_nine_declaration_kinds() {
    for (source, anchor) in [
        ("/** @deprecated */ class Alpha {}", "class"),
        ("/** @deprecated */ interface Beta {}", "interface"),
        ("/** @deprecated */ enum Gamma { ONE }", "enum"),
        ("/** @deprecated */ record Delta(int x) {}", "record"),
        ("/** @deprecated */ @interface Epsilon {}", "interface"),
        ("class C { /** @deprecated */ void helper() {} }", "helper"),
        ("class C { /** @deprecated */ C() {} }", "C()"),
        ("class C { /** @deprecated */ int count; }", "count"),
        ("enum E { /** @deprecated */ ITEM }", "ITEM"),
    ] {
        let diags = run_check(source, CHECK, CODE, TargetVersions::default());
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        let expected_token = anchor.trim_end_matches("()");
        assert_eq!(slice(source, diags[0].range), expected_token, "{source}");
        assert_eq!(
            diags[0].range.start(),
            offset_of(source, anchor),
            "{source}"
        );
    }
}

#[test]
fn multi_declarator_field_reports_each_variable_anchor_individually() {
    let source = "class C { /** @deprecated */ int first, second = 2, third; }";
    let diags = run_check(source, CHECK, CODE, TargetVersions::default());
    assert_eq!(diags.len(), 3, "{diags:?}");
    let anchors: Vec<_> = diags.iter().map(|d| slice(source, d.range)).collect();
    assert_eq!(anchors, ["first", "second", "third"]);
    assert_eq!(diags[0].range.start(), offset_of(source, "first"));
    assert_eq!(diags[1].range.start(), offset_of(source, "second"));
    assert_eq!(diags[2].range.start(), offset_of(source, "third"));

    let annotated = "class C { /** @deprecated */ @Deprecated int first, second, third; }";
    let none = run_check(annotated, CHECK, CODE, TargetVersions::default());
    assert!(none.is_empty(), "{none:?}");
}

#[test]
fn qualified_and_parameterized_deprecated_annotations_and_trivia_suppress_warning() {
    for source in [
        "/** @deprecated */ @Deprecated class C {}",
        "/** @deprecated */ @Deprecated(since = \"1\", forRemoval = true) class C {}",
        "/** @deprecated */ @java.lang.Deprecated class C {}",
        "/** @deprecated */ @java.lang.Deprecated(since = \"1\") class C {}",
        "/** @deprecated */ @java . lang /* c */ . Deprecated(since = \"9\") class C {}",
        "class C { /** @deprecated */ @java.lang.Deprecated(since = \"2\") void m() {} }",
        "enum E { /** @deprecated */ @java.lang.Deprecated ITEM }",
    ] {
        let diags = run_check(source, CHECK, CODE, TargetVersions::default());
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn method_deprecated_annotation_after_type_parameters_suppresses_warning() {
    for source in [
        "class C { /** @deprecated */ <T> @Deprecated void m() {} }",
        concat!(
            "class C { /** @deprecated */ public <T> ",
            "@java.lang.Deprecated String m() { return null; } }"
        ),
        "class C { /** @deprecated */ <T> @Deprecated(since = \"17\") T[] m() { return null; } }",
    ] {
        let diags = run_check(source, CHECK, CODE, TargetVersions::default());
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }

    let missing = "class C { /** @deprecated */ <T> @SuppressWarnings(\"all\") void m() {} }";
    let diags = run_check(missing, CHECK, CODE, TargetVersions::default());
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(missing, diags[0].range), "m");
}

#[test]
fn non_matching_annotations_and_non_doc_comments_behave_accurately() {
    for rejected in [
        "/** @deprecated */ @other.Deprecated class C {}",
        "/** @deprecated */ @pkg.java.lang.Deprecated class C {}",
        "/** @deprecated */ @SuppressWarnings(\"deprecated\") class C {}",
    ] {
        let diags = run_check(rejected, CHECK, CODE, TargetVersions::default());
        assert_eq!(diags.len(), 1, "{rejected}: {diags:?}");
    }

    for accepted in [
        "/* @deprecated */ class C {}",
        "// @deprecated\nclass C {}",
        "/** describes @deprecated inline */ class C {}",
        "@Deprecated class C {}",
        "class C { void m() {} }",
    ] {
        let diags = run_check(accepted, CHECK, CODE, TargetVersions::default());
        assert!(diags.is_empty(), "{accepted}: {diags:?}");
    }
}

#[test]
fn nameless_recovery_nodes_skip_missing_anchors_without_panicking() {
    for decl_kind in [
        SyntaxKind::METHOD_DECL,
        SyntaxKind::CONSTRUCTOR_DECL,
        SyntaxKind::ENUM_CONSTANT,
        SyntaxKind::CLASS_DECL,
    ] {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(raw(decl_kind));
        builder.token(raw(SyntaxKind::DOC_COMMENT), "/** @deprecated */");
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let diags = run_on_root(&root, CHECK, CODE, TargetVersions::default());
        assert!(diags.is_empty(), "{decl_kind:?}: {diags:?}");
    }

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::FIELD_DECL));
    builder.token(raw(SyntaxKind::DOC_COMMENT), "/** @deprecated */");
    builder.start_node(raw(SyntaxKind::DECLARATOR));
    builder.finish_node();
    builder.start_node(raw(SyntaxKind::DECLARATOR));
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "kept");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let text = root.text().to_string();
    let diags = run_on_root(&root, CHECK, CODE, TargetVersions::default());
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(&text, diags[0].range), "kept");
}

#[test]
fn direct_visit_on_unrelated_kinds_emits_zero_diagnostics() {
    let source = concat!(
        "class C { /** @deprecated */ int field; ",
        "void m(/** @deprecated */ int p) { /** @deprecated */ int local = 1; } }"
    );
    let root = parse_root(source);
    for kind in [
        SyntaxKind::LOCAL_VAR_DECL,
        SyntaxKind::DECLARATOR,
        SyntaxKind::PARAM,
        SyntaxKind::BLOCK,
        SyntaxKind::CLASS_BODY,
        SyntaxKind::SOURCE_FILE,
    ] {
        let node = root
            .descendants()
            .find(|n| n.kind() == kind)
            .unwrap_or_else(|| panic!("missing {kind:?}"));
        let diags = direct_visit(&node, &root, CHECK, CODE);
        assert!(diags.is_empty(), "direct visit on {kind:?}: {diags:?}");
    }
}
