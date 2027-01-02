// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{GreenNodeBuilder, TextSize};
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_parser_java::parse_java_module_raw;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    direct_visit, offset_of, parse_root, raw, run_check, run_check_all, run_on_root, slice,
};

const MODIFIER_LIST: &str = "ModifierList";
const REDUNDANT_STRICTFP: &str = "RedundantStrictfp";
const INTERFACE_BODY: &str = "InterfaceMethodBody";
const LOCAL_VAR_MOD: &str = "ModifierOnLocalVariable";
const CATCH_MOD: &str = "CatchParameterWithIllegalModifier";

#[test]
fn javac_flags_position_anchors_reported_at_across_declaration_kinds() {
    for (source, code, mod_text, anchor) in [
        (
            "interface I { volatile int first = 1, second = 2; }",
            DiagnosticKind::JModifierNotAllowed,
            "volatile",
            "first",
        ),
        (
            "class C { default void foo() {} }",
            DiagnosticKind::JModifierNotAllowed,
            "default",
            "foo",
        ),
        (
            "enum E { A; public E() {} }",
            DiagnosticKind::JModifierNotAllowed,
            "public",
            "E()",
        ),
        (
            "private class C {}",
            DiagnosticKind::JModifierNotAllowed,
            "private",
            "class",
        ),
        (
            "final interface I {}",
            DiagnosticKind::JConflictingModifiers,
            "final",
            "interface",
        ),
        (
            "abstract enum E { A }",
            DiagnosticKind::JModifierNotAllowed,
            "abstract",
            "enum",
        ),
        (
            "abstract record R(int x) {}",
            DiagnosticKind::JModifierNotAllowed,
            "abstract",
            "record",
        ),
        (
            "final @interface Ann {}",
            DiagnosticKind::JConflictingModifiers,
            "final",
            "interface",
        ),
        (
            "public module m {}",
            DiagnosticKind::JModifierNotAllowed,
            "public",
            "module",
        ),
        (
            "class C { boolean m(Object o) { return o instanceof final R(int x); } }",
            DiagnosticKind::JModifierNotAllowed,
            "final",
            "final",
        ),
    ] {
        let diags = run_check(source, MODIFIER_LIST, code, TargetVersions::default());
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(source, diags[0].range), mod_text, "{source}");
        assert_eq!(
            diags[0].reported_at(),
            offset_of(source, anchor),
            "{source}"
        );
    }

    let mod_src = "public module demo {}";
    let mod_root = SyntaxNode::new_root(parse_java_module_raw(mod_src).green().clone());
    let diags = run_on_root(
        &mod_root,
        MODIFIER_LIST,
        DiagnosticKind::JModifierNotAllowed,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(mod_src, diags[0].range), "public");
    assert_eq!(diags[0].reported_at(), offset_of(mod_src, "module"));
}

#[test]
fn javac_flags_position_handles_type_unnamed_and_record_patterns_and_params() {
    for (kind, anchor) in [
        (SyntaxKind::TYPE_PATTERN, "String"),
        (SyntaxKind::UNNAMED_PATTERN, "_"),
        (SyntaxKind::RECORD_PATTERN, "public"),
        (SyntaxKind::PARAM, "public"),
        (SyntaxKind::RECORD_COMPONENT, "public"),
    ] {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(raw(kind));
        builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
        builder.token(raw(SyntaxKind::PUBLIC_KW), "public");
        builder.finish_node();
        builder.token(raw(SyntaxKind::WHITESPACE), " ");
        if kind == SyntaxKind::TYPE_PATTERN {
            builder.start_node(raw(SyntaxKind::CLASS_TYPE));
            builder.token(raw(SyntaxKind::IDENT), "String");
            builder.finish_node();
        } else if kind == SyntaxKind::UNNAMED_PATTERN {
            builder.token(raw(SyntaxKind::IDENT), "_");
        } else {
            builder.start_node(raw(SyntaxKind::NAME));
            builder.token(raw(SyntaxKind::IDENT), "x");
            builder.finish_node();
        }
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let text = root.text().to_string();
        let diags = run_on_root(
            &root,
            MODIFIER_LIST,
            DiagnosticKind::JModifierNotAllowed,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{kind:?}: {diags:?}");
        assert_eq!(slice(&text, diags[0].range), "public");
        assert_eq!(diags[0].reported_at(), offset_of(&text, anchor), "{kind:?}");
    }
}

#[test]
fn default_keyword_duplicate_disallowed_local_catch_and_valid_cases() {
    let dup = "interface I { default default void m() {} }";
    let diags = run_check_all(
        dup,
        MODIFIER_LIST,
        DiagnosticKind::JDuplicateModifier,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, DiagnosticKind::JDuplicateModifier);
    assert_eq!(slice(dup, diags[0].range), "default");
    assert_eq!(
        usize::from(diags[0].range.start()),
        dup.rfind("default").unwrap()
    );

    for (source, anchor) in [
        ("class A { default void m() {} }", "m()"),
        ("default class A {}", "class"),
        ("interface I { default int x = 1; }", "x"),
        ("@interface A { default int m(); }", "m()"),
    ] {
        let diags = run_check_all(
            source,
            MODIFIER_LIST,
            DiagnosticKind::JModifierNotAllowed,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::JModifierNotAllowed);
        assert_eq!(slice(source, diags[0].range), "default");
        assert_eq!(
            diags[0].reported_at(),
            offset_of(source, anchor),
            "{source}"
        );
    }

    for source in [
        "class A { void m() { try (@A default R r = open()) {} } }",
        "class A { void m() { try (final default R r = open()) {} } }",
    ] {
        let diags = run_check(
            source,
            LOCAL_VAR_MOD,
            DiagnosticKind::JModifierOnLocalVariable,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(source, diags[0].range), "default");
    }

    let catch_src = "class A { void m() { try {} catch (default Exception e) {} } }";
    let diags = run_check(
        catch_src,
        CATCH_MOD,
        DiagnosticKind::JCatchParameterWithIllegalModifier,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(catch_src, diags[0].range), "default");
    assert_eq!(diags[0].reported_at(), offset_of(catch_src, "e)"));

    let valid = "interface I { default void m() {} }";
    assert!(
        run_check_all(
            valid,
            MODIFIER_LIST,
            DiagnosticKind::JModifierNotAllowed,
            TargetVersions::default(),
        )
        .is_empty()
    );
    assert!(
        run_check(
            valid,
            INTERFACE_BODY,
            DiagnosticKind::JIllegalMethodBody,
            TargetVersions::default(),
        )
        .is_empty()
    );
}

#[test]
fn abstract_native_and_abstract_synchronized_on_class_emit_only_modifier_not_allowed() {
    for (source, disallowed) in [
        ("abstract native class A {}", "native"),
        ("native abstract class A {}", "native"),
        ("abstract synchronized class A {}", "synchronized"),
        ("synchronized abstract class A {}", "synchronized"),
    ] {
        let diags = run_check_all(
            source,
            MODIFIER_LIST,
            DiagnosticKind::JModifierNotAllowed,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::JModifierNotAllowed,
            "{source}"
        );
        assert_eq!(slice(source, diags[0].range), disallowed, "{source}");
        assert_eq!(
            diags[0].reported_at(),
            offset_of(source, "class"),
            "{source}"
        );
    }

    let valid_class = "abstract strictfp class A {}";
    let diags = run_check_all(
        valid_class,
        MODIFIER_LIST,
        DiagnosticKind::JAbstractStrictfp,
        TargetVersions::default(),
    );
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn repeated_contextual_modifiers_ignore_spaced_non_sealed_and_unexpected_identifiers() {
    for source in [
        "non - sealed non - sealed class A {}",
        "non - sealed non-sealed class A {}",
        "sealed class A {}",
        "non-sealed class A {}",
    ] {
        let diags = run_check(
            source,
            MODIFIER_LIST,
            DiagnosticKind::JDuplicateModifier,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }

    let repeated = "non-sealed non-sealed class A {}";
    let diags = run_check(
        repeated,
        MODIFIER_LIST,
        DiagnosticKind::JDuplicateModifier,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(repeated, diags[0].range), "non-sealed");
    assert_eq!(
        usize::from(diags[0].range.start()),
        repeated.rfind("non-sealed").unwrap()
    );

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::CLASS_DECL));
    builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    for (kind, text) in [
        (SyntaxKind::IDENT, "foo"),
        (SyntaxKind::WHITESPACE, " "),
        (SyntaxKind::IDENT, "foo"),
        (SyntaxKind::WHITESPACE, " "),
        (SyntaxKind::IDENT, "non"),
        (SyntaxKind::MINUS, "-"),
        (SyntaxKind::IDENT, "other"),
        (SyntaxKind::WHITESPACE, " "),
        (SyntaxKind::IDENT, "non"),
        (SyntaxKind::MINUS, "-"),
        (SyntaxKind::IDENT, "other"),
    ] {
        builder.token(raw(kind), text);
    }
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let diags = run_on_root(
        &root,
        MODIFIER_LIST,
        DiagnosticKind::JDuplicateModifier,
        TargetVersions::default(),
    );
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn every_conflict_pair_in_both_orders_reports_later_modifier_and_caps_at_first() {
    use DiagnosticKind::{
        JAbstractNative, JAbstractStrictfp, JAbstractSynchronized, JConflictingModifiers,
    };

    for (first, second, code) in [
        ("public", "protected", JConflictingModifiers),
        ("private", "protected", JConflictingModifiers),
        ("public", "private", JConflictingModifiers),
        ("abstract", "final", JConflictingModifiers),
        ("abstract", "private", JConflictingModifiers),
        ("abstract", "static", JConflictingModifiers),
        ("abstract", "strictfp", JAbstractStrictfp),
        ("native", "strictfp", JConflictingModifiers),
        ("abstract", "native", JAbstractNative),
        ("abstract", "synchronized", JAbstractSynchronized),
    ] {
        for (a, b) in [(first, second), (second, first)] {
            let source = format!("abstract class C {{ {a} {b} void m(); }}");
            let diags = run_check(&source, MODIFIER_LIST, code, TargetVersions::default());
            assert_eq!(diags.len(), 1, "{source}: {diags:?}");
            assert_eq!(slice(&source, diags[0].range), b, "{source}");
            assert_eq!(
                diags[0].reported_at(),
                offset_of(&source, "m()"),
                "{source}"
            );
        }
    }

    for (a, b) in [("final", "volatile"), ("volatile", "final")] {
        let source = format!("class C {{ {a} {b} int f = 1; }}");
        let diags = run_check(
            &source,
            MODIFIER_LIST,
            JConflictingModifiers,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(&source, diags[0].range), b, "{source}");
    }

    for (a, b) in [
        ("default", "static"),
        ("static", "default"),
        ("default", "private"),
        ("private", "default"),
        ("default", "abstract"),
        ("abstract", "default"),
    ] {
        let source = format!("interface I {{ {a} {b} void m() {{}} }}");
        let diags = run_check(
            &source,
            MODIFIER_LIST,
            JConflictingModifiers,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(&source, diags[0].range), b, "{source}");
    }

    let triple_access = "class C { public private protected int x; }";
    let diags = run_check_all(
        triple_access,
        MODIFIER_LIST,
        JConflictingModifiers,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, JConflictingModifiers);
    assert_eq!(slice(triple_access, diags[0].range), "private");
}

#[test]
fn inner_class_and_class_strictfp_allow_method_only_pairs_and_cap_three_way_conflicts() {
    use DiagnosticKind::{JAbstractNative, JConflictingModifiers};

    for valid in [
        "class C { abstract private class Inner {} }",
        "class C { abstract static class Inner {} }",
        "abstract strictfp class C {}",
    ] {
        let diags = run_check_all(
            valid,
            MODIFIER_LIST,
            JConflictingModifiers,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }

    let triple_method = "abstract class C { abstract native synchronized void m(); }";
    let diags = run_check_all(
        triple_method,
        MODIFIER_LIST,
        JAbstractNative,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, JAbstractNative);
    assert_eq!(slice(triple_method, diags[0].range), "native");
}

#[test]
fn implicit_interface_conflicts_local_static_boundary_and_interface_contextual_conflicts() {
    for source in ["final @interface Ann {}", "final interface I {}"] {
        let diags = run_check_all(
            source,
            MODIFIER_LIST,
            DiagnosticKind::JConflictingModifiers,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::JConflictingModifiers);
        assert_eq!(slice(source, diags[0].range), "final");
        assert_eq!(diags[0].reported_at(), offset_of(source, "interface"));
    }

    for owner in ["interface Outer", "@interface Outer"] {
        for access in ["private", "protected"] {
            for member in [
                "class M {}",
                "interface M {}",
                "enum M { A }",
                "record M() {}",
                "@interface M {}",
            ] {
                let source = format!("{owner} {{ {access} {member} }}");
                let diags = run_check_all(
                    &source,
                    MODIFIER_LIST,
                    DiagnosticKind::JConflictingModifiers,
                    TargetVersions::default(),
                );
                assert_eq!(diags.len(), 1, "{source}: {diags:?}");
                assert_eq!(
                    diags[0].kind,
                    DiagnosticKind::JConflictingModifiers,
                    "{source}"
                );
                assert_eq!(slice(&source, diags[0].range), access, "{source}");
            }
        }
    }
}

#[test]
fn local_static_block_statement_boundary_and_interface_contextual_conflicts() {
    for local in [
        "class C { void m() { static class B {} } }",
        "class C { void m() { static interface I {} } }",
        "class C { void m() { static enum E { A } } }",
        "class C { void m() { static record R() {} } }",
        "class C { void m() { static @interface Ann {} } }",
    ] {
        let diags = run_check_all(
            local,
            MODIFIER_LIST,
            DiagnosticKind::JModifierNotAllowed,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{local}: {diags:?}");
    }

    let annotated_static = "class C { void m() { @A static class B {} } }";
    let diags = run_check_all(
        annotated_static,
        MODIFIER_LIST,
        DiagnosticKind::JModifierNotAllowed,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, DiagnosticKind::JModifierNotAllowed);
    assert_eq!(slice(annotated_static, diags[0].range), "static");

    for (source, expected) in [
        ("sealed non-sealed interface I {}", vec!["non-sealed"]),
        ("non-sealed sealed interface I {}", vec!["sealed"]),
        ("final sealed interface I {}", vec!["final", "sealed"]),
        ("sealed final interface I {}", vec!["final", "final"]),
        (
            "final non-sealed interface I {}",
            vec!["final", "non-sealed"],
        ),
        ("non-sealed final interface I {}", vec!["final", "final"]),
    ] {
        let diags = run_check_all(
            source,
            MODIFIER_LIST,
            DiagnosticKind::JConflictingModifiers,
            TargetVersions::default(),
        );
        let spans: Vec<_> = diags.iter().map(|d| slice(source, d.range)).collect();
        assert_eq!(spans, expected, "{source}: {diags:?}");
        for d in &diags {
            assert_eq!(d.kind, DiagnosticKind::JConflictingModifiers, "{source}");
        }
    }
}

#[test]
fn redundant_strictfp_anchors_allowed_declarations_and_skips_disallowed_or_detached() {
    for (source, anchor) in [
        ("strictfp class A {}", "class"),
        ("strictfp interface I {}", "interface"),
        ("strictfp enum E { A }", "enum"),
        ("strictfp record R() {}", "record"),
        ("strictfp @interface Ann {}", "interface"),
        ("class A { strictfp void calc() {} }", "calc"),
    ] {
        let diags = run_check(
            source,
            REDUNDANT_STRICTFP,
            DiagnosticKind::JRedundantStrictfp,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(source, diags[0].range), anchor, "{source}");
        assert_eq!(
            diags[0].range.start(),
            offset_of(source, anchor),
            "{source}"
        );
    }

    for suppressed in [
        "class A { strictfp int x; }",
        "class A { strictfp A() {} }",
        "@interface A { strictfp int m(); }",
        "strictfp module m {}",
    ] {
        let diags = run_check(
            suppressed,
            REDUNDANT_STRICTFP,
            DiagnosticKind::JRedundantStrictfp,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{suppressed}: {diags:?}");
    }

    let mut detached_builder = GreenNodeBuilder::new();
    detached_builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    detached_builder.token(raw(SyntaxKind::STRICTFP_KW), "strictfp");
    detached_builder.finish_node();
    let detached = SyntaxNode::new_root(detached_builder.finish());
    assert!(
        run_on_root(
            &detached,
            REDUNDANT_STRICTFP,
            DiagnosticKind::JRedundantStrictfp,
            TargetVersions::default(),
        )
        .is_empty()
    );

    let mut nameless_builder = GreenNodeBuilder::new();
    nameless_builder.start_node(raw(SyntaxKind::METHOD_DECL));
    nameless_builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    nameless_builder.token(raw(SyntaxKind::STRICTFP_KW), "strictfp");
    nameless_builder.finish_node();
    nameless_builder.finish_node();
    let nameless = SyntaxNode::new_root(nameless_builder.finish());
    assert!(
        run_on_root(
            &nameless,
            REDUNDANT_STRICTFP,
            DiagnosticKind::JRedundantStrictfp,
            TargetVersions::default(),
        )
        .is_empty()
    );
}

#[test]
fn interface_method_body_check_exact_range_modifiers_and_non_interface_negatives() {
    for source in [
        "interface I { void m() { int x = 1; } }",
        "interface I { public void m() { int x = 1; } }",
        "interface I { abstract void m() { int x = 1; } }",
    ] {
        let root = parse_root(source);
        let block = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::BLOCK)
            .expect("method block");
        let diags = run_on_root(
            &root,
            INTERFACE_BODY,
            DiagnosticKind::JIllegalMethodBody,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].range, block.text_range(), "{source}");
        assert_eq!(slice(source, diags[0].range).trim(), "{ int x = 1; }");
    }

    for valid in [
        "interface I { default void m() {} }",
        "interface I { public default void m() {} }",
        "interface I { static void m() {} }",
        "interface I { private void m() {} }",
        "interface I { void m(); }",
        "class C { void m() {} }",
        "enum E { A; void m() {} }",
        "record R(int x) { void m() {} }",
        "@interface Ann { int m() { return 1; } }",
    ] {
        let diags = run_check(
            valid,
            INTERFACE_BODY,
            DiagnosticKind::JIllegalMethodBody,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }

    let root = parse_root("interface I { class C { C() {} } }");
    for kind in [
        SyntaxKind::CLASS_DECL,
        SyntaxKind::CONSTRUCTOR_DECL,
        SyntaxKind::BLOCK,
    ] {
        let node = root.descendants().find(|n| n.kind() == kind).expect("node");
        assert!(
            direct_visit(
                &node,
                &root,
                INTERFACE_BODY,
                DiagnosticKind::JIllegalMethodBody,
            )
            .is_empty()
        );
    }
}

#[test]
fn local_variable_and_catch_parameter_modifier_checks_cover_direct_and_list_paths() {
    for (source, expected) in [
        (
            "class C { void m() { try (@A public R r = open()) {} } }",
            vec!["public"],
        ),
        (
            "class C { void m() { try (@A private R r = open()) {} } }",
            vec!["private"],
        ),
        (
            "class C { void m() { try (@A protected R r = open()) {} } }",
            vec!["protected"],
        ),
        (
            "class C { void m() { try (@A static R r = open()) {} } }",
            vec!["static"],
        ),
        (
            "class C { void m() { try (final static R r = open()) {} } }",
            vec!["static"],
        ),
        (
            "class C { void m() { try (final public static R r = open()) {} } }",
            vec!["public", "static"],
        ),
        (
            "class C { void m() { try (@A default R r = open()) {} } }",
            vec!["default"],
        ),
    ] {
        let diags = run_check(
            source,
            LOCAL_VAR_MOD,
            DiagnosticKind::JModifierOnLocalVariable,
            TargetVersions::default(),
        );
        let spans: Vec<_> = diags.iter().map(|d| slice(source, d.range)).collect();
        assert_eq!(spans, expected, "{source}: {diags:?}");
        for d in &diags {
            assert_eq!(d.range.len(), TextSize::of(slice(source, d.range)));
        }
    }

    let mut direct_builder = GreenNodeBuilder::new();
    direct_builder.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    direct_builder.token(raw(SyntaxKind::STATIC_KW), "static");
    direct_builder.token(raw(SyntaxKind::WHITESPACE), " ");
    direct_builder.token(raw(SyntaxKind::DEFAULT_KW), "default");
    direct_builder.finish_node();
    let direct_root = SyntaxNode::new_root(direct_builder.finish());
    let direct_text = direct_root.text().to_string();
    let diags = run_on_root(
        &direct_root,
        LOCAL_VAR_MOD,
        DiagnosticKind::JModifierOnLocalVariable,
        TargetVersions::default(),
    );
    let spans: Vec<_> = diags.iter().map(|d| slice(&direct_text, d.range)).collect();
    assert_eq!(spans, ["static", "default"]);

    let multi_catch = concat!(
        "class C { void m() { ",
        "try {} catch (public static final Exception e) {} ",
        "try {} catch (private IOException | RuntimeException ex) {} ",
        "try {} catch (@A final Exception ok) {} } }"
    );
    let diags = run_check(
        multi_catch,
        CATCH_MOD,
        DiagnosticKind::JCatchParameterWithIllegalModifier,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 3, "{diags:?}");
    let spans: Vec<_> = diags.iter().map(|d| slice(multi_catch, d.range)).collect();
    assert_eq!(spans, ["public", "static", "private"]);
    assert_eq!(diags[0].reported_at(), offset_of(multi_catch, "e)"));
    assert_eq!(diags[1].reported_at(), offset_of(multi_catch, "e)"));
    assert_eq!(diags[2].reported_at(), offset_of(multi_catch, "ex)"));
}
