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

fn arg_strs(diagnostic: &Diagnostic) -> Vec<&str> {
    diagnostic.args.iter().map(AsRef::as_ref).collect()
}

fn assert_shared_gate(
    source: &str,
    below: u8,
    final_release: u8,
    expected_name: &str,
    expected_stage: JavacStage,
) -> Diagnostic {
    let found = run_check(
        source,
        FEATURE_GATE,
        DiagnosticKind::JFeatureBelowMinVersion,
        at_release(below),
    );
    assert_eq!(found.len(), 1, "{source} @ {below}: {found:?}");
    let release_str = final_release.to_string();
    assert_eq!(
        arg_strs(&found[0]),
        [expected_name, release_str.as_str()],
        "{source}"
    );
    assert_eq!(found[0].javac_stage(), Some(expected_stage), "{source}");
    assert!(
        run_check(
            source,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(final_release),
        )
        .is_empty(),
        "{source} @ {final_release}"
    );
    found.into_iter().next().expect("checked len == 1")
}

#[test]
fn shared_features_report_exact_stages_args_and_deduplicate_per_feature() {
    let repeated_same = "interface I { private void a() {} private void b() {} }";
    let deduped = run_check(
        repeated_same,
        FEATURE_GATE,
        DiagnosticKind::JFeatureBelowMinVersion,
        at_release(8),
    );
    assert_eq!(deduped.len(), 1, "{deduped:?}");
    assert_eq!(arg_strs(&deduped[0]), ["A private interface method", "9"]);
    assert_eq!(deduped[0].javac_stage(), Some(JavacStage::Parser));

    let two_distinct = "class A { void m(int n) { switch (n) { case 0, 1 -> {} } } }";
    let both = run_check(
        two_distinct,
        FEATURE_GATE,
        DiagnosticKind::JFeatureBelowMinVersion,
        at_release(11),
    );
    assert_eq!(both.len(), 2, "{both:?}");
    assert_eq!(arg_strs(&both[0]), ["Several labels in one case", "14"]);
    assert_eq!(arg_strs(&both[1]), ["A switch rule", "14"]);
    assert_eq!(both[0].javac_stage(), Some(JavacStage::Parser));
    assert_eq!(both[1].javac_stage(), Some(JavacStage::Parser));
}

#[test]
fn private_interface_methods_anchor_open_paren_and_handle_missing_param_list() {
    let source = "interface I { private void m() {} }";
    let diag = assert_shared_gate(
        source,
        8,
        9,
        "A private interface method",
        JavacStage::Parser,
    );
    assert_eq!(slice(source, diag.range), "private void m");
    assert_eq!(diag.reported_at(), offset_of(source, "("));

    for unaffected in [
        "class C { private void m() {} }",
        "enum E { X; private void m() {} }",
        "interface I { Object o = new Object() { private void m() {} }; }",
        "interface I { class Nested { private void m() {} } }",
    ] {
        assert!(
            run_check(
                unaffected,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                at_release(8),
            )
            .is_empty(),
            "{unaffected}"
        );
    }

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::INTERFACE_DECL));
    builder.start_node(raw(SyntaxKind::CLASS_BODY));
    builder.start_node(raw(SyntaxKind::METHOD_DECL));
    builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    builder.token(raw(SyntaxKind::PRIVATE_KW), "private");
    builder.finish_node();
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "m");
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
        at_release(8),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(&text, diagnostics[0].range), "private m");
    assert_eq!(diagnostics[0].reported_at(), diagnostics[0].range.start());
}

#[test]
fn private_safe_varargs_checks_qualified_annotation_and_excludes_static_or_final() {
    for source in [
        "class A { @SafeVarargs private void m(String... s) {} }",
        "class A { @java.lang.SafeVarargs private void m(String... s) {} }",
    ] {
        let diag = assert_shared_gate(
            source,
            8,
            9,
            "@SafeVarargs on a private method",
            JavacStage::Attribution,
        );
        assert_eq!(slice(source, diag.range).trim(), "m", "{source}");
    }

    for unaffected in [
        "class A { @SafeVarargs private static void m(String... s) {} }",
        "class A { @SafeVarargs private final void m(String... s) {} }",
        "class A { @SafeVarargs public final void m(String... s) {} }",
        "class A { private void m(String... s) {} }",
    ] {
        assert!(
            run_check(
                unaffected,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                at_release(8),
            )
            .is_empty(),
            "{unaffected}"
        );
    }
}

#[test]
fn diamond_with_anonymous_class_handles_qualified_types_and_negatives() {
    for source in [
        "class A { Object x = new Box<>() {}; }",
        "class A { Object x = new Outer<String>.Inner<>() {}; }",
    ] {
        let diag = assert_shared_gate(
            source,
            8,
            9,
            "A diamond on an anonymous class",
            JavacStage::Attribution,
        );
        assert_eq!(slice(source, diag.range), "<>", "{source}");
    }

    for unaffected in [
        "class A { Object x = new Box<>(); }",
        "class A { Object x = new Box<String>() {}; }",
        "class A { Object x = new Outer<String>.Inner<Integer>() {}; }",
    ] {
        assert!(
            run_check(
                unaffected,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                at_release(8),
            )
            .is_empty(),
            "{unaffected}"
        );
    }
}

#[test]
fn try_resource_variables_cover_name_field_access_this_and_reported_offset() {
    for (source, expr, after) in [
        ("class A { void m(R r) { try (r) {} } }", "r", ") {}"),
        (
            "class A { R r; void m(A a) { try (a.r) {} } }",
            "a.r",
            ") {}",
        ),
        ("class A { void m() { try (this) {} } }", "this", ") {}"),
        ("class A { void m(R a, R b) { try (a; b) {} } }", "a", "; b"),
    ] {
        let diag = assert_shared_gate(
            source,
            8,
            9,
            "A variable as a try resource",
            JavacStage::Parser,
        );
        assert_eq!(slice(source, diag.range).trim(), expr, "{source}");
        assert_eq!(diag.reported_at(), offset_of(source, after), "{source}");
    }

    let declared = "class A { void m() { try (R r = open()) {} } }";
    assert!(
        run_check(
            declared,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(8),
        )
        .is_empty()
    );
}

#[test]
fn module_declaration_gates_at_module_keyword_with_missing_keyword_fallback() {
    let open_mod = "open module m.n {}";
    let diag = assert_shared_gate(open_mod, 8, 9, "A module declaration", JavacStage::Parser);
    assert_eq!(slice(open_mod, diag.range), "module");

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::MODULE_DECL));
    builder.token(raw(SyntaxKind::IDENT), "open");
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.token(raw(SyntaxKind::IDENT), "m");
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let text = root.text().to_string();
    let diagnostics = run_on_root(
        &root,
        FEATURE_GATE,
        DiagnosticKind::JFeatureBelowMinVersion,
        at_release(8),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(&text, diagnostics[0].range), "open m");
    assert_eq!(diagnostics[0].javac_stage(), Some(JavacStage::Parser));
}

#[test]
fn var_lambda_parameters_unrestricted_at_nine_rejected_at_ten_accepted_at_eleven() {
    let lambda = "class A { Object f = (var x) -> x; }";
    assert!(
        run_check(
            lambda,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(9),
        )
        .is_empty()
    );
    let diag = assert_shared_gate(
        lambda,
        10,
        11,
        "'var' on a lambda parameter",
        JavacStage::Parser,
    );
    assert_eq!(slice(lambda, diag.range), "var x");

    let annotated = "class A { Object f = (@Ann var x) -> x; }";
    let diag = assert_shared_gate(
        annotated,
        10,
        11,
        "'var' on a lambda parameter",
        JavacStage::Parser,
    );
    assert_eq!(slice(annotated, diag.range), "var x");

    let non_lambda = "class A { void m(var x) {} }";
    assert!(
        run_check(
            non_lambda,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(10),
        )
        .is_empty()
    );
}

#[test]
fn switch_rules_and_multiple_case_labels_preview_window_and_ranges() {
    let rule = "class A { void m(int n) { switch (n) { case 0 -> {} } } }";
    let diag = assert_shared_gate(rule, 11, 14, "A switch rule", JavacStage::Parser);
    assert_eq!(slice(rule, diag.range), "->");
    for preview in [12, 13] {
        assert_eq!(
            run_check(
                rule,
                FEATURE_GATE,
                DiagnosticKind::JPreviewFeatureDisabled,
                preview_at(preview, false),
            )
            .len(),
            1
        );
        assert!(
            run_check_all(
                rule,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                preview_at(preview, true),
            )
            .is_empty()
        );
    }

    let multi = "class A { void m(int n) { switch (n) { case 0, 1: break; } } }";
    let diag = assert_shared_gate(
        multi,
        11,
        14,
        "Several labels in one case",
        JavacStage::Parser,
    );
    assert_eq!(slice(multi, diag.range).trim(), "1");
    assert_eq!(
        run_check(
            multi,
            FEATURE_GATE,
            DiagnosticKind::JPreviewFeatureDisabled,
            preview_at(13, false),
        )
        .len(),
        1
    );
    assert!(
        run_check_all(
            multi,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            preview_at(13, true),
        )
        .is_empty()
    );

    let single = "class A { void m(int n) { switch (n) { case 0: break; } } }";
    assert!(
        run_check(
            single,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(11),
        )
        .is_empty()
    );

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::SWITCH_RULE));
    builder.token(raw(SyntaxKind::DEFAULT_KW), "default");
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.start_node(raw(SyntaxKind::BLOCK));
    builder.token(raw(SyntaxKind::L_BRACE), "{");
    builder.token(raw(SyntaxKind::R_BRACE), "}");
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let text = root.text().to_string();
    let diagnostics = run_on_root(
        &root,
        FEATURE_GATE,
        DiagnosticKind::JFeatureBelowMinVersion,
        at_release(11),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(&text, diagnostics[0].range), "default");
}

#[test]
fn case_null_preview_window_colon_and_arrow_forms_and_body_negative() {
    for source in [
        "class A { void m(Object o) { switch (o) { case null -> {} } } }",
        "class A { void m(Object o) { switch (o) { case null: break; } } }",
    ] {
        let diag = assert_shared_gate(source, 16, 21, "'case null'", JavacStage::Attribution);
        assert_eq!(slice(source, diag.range).trim(), "null", "{source}");
        for preview in [17, 20] {
            assert_eq!(
                run_check(
                    source,
                    FEATURE_GATE,
                    DiagnosticKind::JPreviewFeatureDisabled,
                    preview_at(preview, false),
                )
                .len(),
                1
            );
            assert!(
                run_check_all(
                    source,
                    FEATURE_GATE,
                    DiagnosticKind::JFeatureBelowMinVersion,
                    preview_at(preview, true),
                )
                .is_empty()
            );
        }
    }

    let body_null = "class A { Object m(int n) { return switch (n) { default -> null; }; } }";
    assert!(
        run_check(
            body_null,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(16),
        )
        .is_empty()
    );
}

#[test]
fn local_type_declarations_cover_blocks_switch_cases_and_enum_statement_parents() {
    for (source, header) in [
        ("class A { void m() { interface I {} } }", "interface I"),
        ("class A { void m() { if (true) enum E { X } } }", "enum E"),
        (
            "class A { void m() { while (true) enum E { X } } }",
            "enum E",
        ),
        (
            "class A { void m() { do enum E { X } while (false); } }",
            "enum E",
        ),
        ("class A { void m() { for (;;) enum E { X } } }", "enum E"),
        (
            "class A { void m(int[] xs) { for (int x : xs) enum E { X } } }",
            "enum E",
        ),
        ("class A { void m() { L: enum E { X } } }", "enum E"),
        (
            "class A { void m(int n) { switch (n) { case 1: enum E {} } } }",
            "enum E",
        ),
        (
            "class A { void m(int n) { switch (n) { case 1: interface I {} } } }",
            "interface I",
        ),
    ] {
        let diag = assert_shared_gate(
            source,
            14,
            16,
            "A local enum, record or interface",
            JavacStage::Parser,
        );
        assert_eq!(slice(source, diag.range), header, "{source}");
    }

    let local_iface = "class A { void m() { interface I {} } }";
    assert_eq!(
        run_check(
            local_iface,
            FEATURE_GATE,
            DiagnosticKind::JPreviewFeatureDisabled,
            preview_at(15, false),
        )
        .len(),
        1
    );
    assert!(
        run_check_all(
            local_iface,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            preview_at(15, true),
        )
        .is_empty()
    );

    let iface_in_if = "class A { void m() { if (true) interface I {} } }";
    assert!(
        run_check(
            iface_in_if,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(14),
        )
        .is_empty()
    );
}

#[test]
fn flexible_constructor_bodies_preview_window_this_empty_stmt_and_first_super_negative() {
    for (source, call) in [
        (
            "class A { A() { int x = 1; this(x); } A(int x) {} }",
            "this(x)",
        ),
        ("class A extends B { A() { ; super(); } }", "super()"),
    ] {
        let diag = assert_shared_gate(
            source,
            21,
            25,
            "A statement before super() or this()",
            JavacStage::Attribution,
        );
        assert_eq!(slice(source, diag.range).trim(), call, "{source}");
        for preview in [22, 24] {
            assert_eq!(
                run_check(
                    source,
                    FEATURE_GATE,
                    DiagnosticKind::JPreviewFeatureDisabled,
                    preview_at(preview, false),
                )
                .len(),
                1
            );
            assert!(
                run_check_all(
                    source,
                    FEATURE_GATE,
                    DiagnosticKind::JFeatureBelowMinVersion,
                    preview_at(preview, true),
                )
                .is_empty()
            );
        }
    }

    let first_super = "class A extends B { A() { super(); int x = 1; } }";
    assert!(
        run_check(
            first_super,
            FEATURE_GATE,
            DiagnosticKind::JFeatureBelowMinVersion,
            at_release(21),
        )
        .is_empty()
    );
}

#[test]
fn java_base_transitive_preview_window_modifiers_and_prefix_regression() {
    for source in [
        "module m { requires transitive java.base; }",
        "module m { requires static transitive java.base; }",
        "module m { requires transitive static java.base; }",
    ] {
        let diag = assert_shared_gate(
            source,
            23,
            25,
            "'requires transitive java.base'",
            JavacStage::Attribution,
        );
        assert!(
            slice(source, diag.range).trim().starts_with("requires "),
            "{source}"
        );
        assert_eq!(
            run_check(
                source,
                FEATURE_GATE,
                DiagnosticKind::JPreviewFeatureDisabled,
                preview_at(24, false),
            )
            .len(),
            1
        );
        assert!(
            run_check_all(
                source,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                preview_at(24, true),
            )
            .is_empty()
        );
        let forced = run_check(
            source,
            FEATURE_GATE,
            DiagnosticKind::PreviewFeatureUse,
            forced_preview_at(25, true),
        );
        let forced_names: Vec<&str> = forced.iter().map(|d| d.args[0].as_str()).collect();
        assert_eq!(
            forced_names,
            ["A module declaration", "'requires transitive java.base'"],
            "{source}: {forced:?}"
        );
    }

    for unaffected in [
        "module m { requires java.base; }",
        "module m { requires transitive java.sql; }",
        "module m { requires transitive foo.java.base; }",
    ] {
        assert!(
            run_check(
                unaffected,
                FEATURE_GATE,
                DiagnosticKind::JFeatureBelowMinVersion,
                at_release(23),
            )
            .is_empty(),
            "{unaffected}"
        );
    }
}
