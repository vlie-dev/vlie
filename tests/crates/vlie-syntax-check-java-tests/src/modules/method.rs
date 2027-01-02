// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{direct_visit, parse_root, raw, run_check_all, run_on_root, slice};

const CHECK: &str = "JavaMethodDeclCheck";
const ABSTRACT_BODY: DiagnosticKind = DiagnosticKind::JAbstractMethodWithBody;
const NATIVE_BODY: DiagnosticKind = DiagnosticKind::JNativeMethodWithBody;

#[test]
fn abstract_and_native_methods_with_bodies_report_exact_method_node_range() {
    for (source, expected_code, expected_text) in [
        (
            "abstract class A { abstract void m() {} }",
            ABSTRACT_BODY,
            "abstract void m() {}",
        ),
        (
            "class A { native int m(int x) { return x; } }",
            NATIVE_BODY,
            "native int m(int x) { return x; }",
        ),
    ] {
        let root = parse_root(source);
        let method = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::METHOD_DECL)
            .expect("method decl");
        let diags = run_on_root(&root, CHECK, expected_code, TargetVersions::default());
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, expected_code);
        assert_eq!(diags[0].range, method.text_range(), "{source}");
        assert_eq!(slice(source, diags[0].range).trim(), expected_text);
    }
}

#[test]
fn interface_and_annotation_interface_skip_abstract_body_but_still_report_native_body() {
    for source in [
        "interface I { abstract void m() {} }",
        "@interface A { abstract int m() { return 1; } }",
    ] {
        let diags = run_check_all(source, CHECK, ABSTRACT_BODY, TargetVersions::default());
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }

    for source in [
        "interface I { native void m() {} }",
        "@interface A { native int m() { return 1; } }",
        "interface I { abstract native void m() {} }",
    ] {
        let root = parse_root(source);
        let method = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::METHOD_DECL)
            .expect("method decl");
        let diags = run_on_root(&root, CHECK, NATIVE_BODY, TargetVersions::default());
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, NATIVE_BODY);
        assert_eq!(diags[0].range, method.text_range(), "{source}");
    }
}

#[test]
fn combined_abstract_native_method_with_body_emits_both_diagnostics() {
    let source = "abstract class A { abstract native void m() {} }";
    let root = parse_root(source);
    let method = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::METHOD_DECL)
        .expect("method decl");
    let diags = run_on_root(&root, CHECK, ABSTRACT_BODY, TargetVersions::default());
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert_eq!(diags[0].kind, ABSTRACT_BODY);
    assert_eq!(diags[1].kind, NATIVE_BODY);
    assert_eq!(diags[0].range, method.text_range());
    assert_eq!(diags[1].range, method.text_range());

    let no_body = "abstract class A { abstract native void m(); }";
    let none = run_check_all(no_body, CHECK, ABSTRACT_BODY, TargetVersions::default());
    assert!(none.is_empty(), "{none:?}");
}

#[test]
fn enum_and_record_abstract_and_native_methods_are_checked() {
    for source in [
        "enum E { A; abstract void a() {} native void b() {} }",
        "record R(int x) { abstract void a() {} native void b() {} }",
    ] {
        let diags = run_check_all(source, CHECK, ABSTRACT_BODY, TargetVersions::default());
        let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
        assert_eq!(kinds, [ABSTRACT_BODY, NATIVE_BODY], "{source}: {diags:?}");
    }

    let constant_body = "enum E { A { abstract void m() {} }; abstract void m(); }";
    let diags = run_check_all(
        constant_body,
        CHECK,
        ABSTRACT_BODY,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, ABSTRACT_BODY);
    assert_eq!(
        slice(constant_body, diags[0].range).trim(),
        "abstract void m() {}"
    );

    for valid in [
        "enum E { A { void m() {} }; abstract void m(); native void n(); }",
        "record R(int x) { native void n(); void ok() {} }",
    ] {
        let diags = run_check_all(valid, CHECK, ABSTRACT_BODY, TargetVersions::default());
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn method_without_modifier_list_and_unrelated_kinds_emit_nothing() {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::METHOD_DECL));
    builder.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    builder.token(raw(SyntaxKind::VOID_KW), "void");
    builder.finish_node();
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "m");
    builder.finish_node();
    builder.start_node(raw(SyntaxKind::BLOCK));
    builder.token(raw(SyntaxKind::L_BRACE), "{");
    builder.token(raw(SyntaxKind::R_BRACE), "}");
    builder.finish_node();
    builder.finish_node();
    let synthetic = SyntaxNode::new_root(builder.finish());
    let diags = run_on_root(&synthetic, CHECK, ABSTRACT_BODY, TargetVersions::default());
    assert!(diags.is_empty(), "{diags:?}");

    let source = "class A { A() {} {} void plain() {} }";
    let root = parse_root(source);
    for kind in [
        SyntaxKind::CLASS_DECL,
        SyntaxKind::CONSTRUCTOR_DECL,
        SyntaxKind::INITIALIZER_BLOCK,
        SyntaxKind::BLOCK,
    ] {
        let node = root
            .descendants()
            .find(|n| n.kind() == kind)
            .unwrap_or_else(|| panic!("missing {kind:?}"));
        let diags = direct_visit(&node, &root, CHECK, ABSTRACT_BODY);
        assert!(diags.is_empty(), "{kind:?}: {diags:?}");
    }
}
