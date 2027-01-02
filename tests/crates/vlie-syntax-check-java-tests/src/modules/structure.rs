// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{GreenNodeBuilder, TextSize};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, offset_of, parse_root, preview_at, raw, run_check, run_check_all, run_on_root,
    slice,
};

const STRUCTURE: &str = "JStructureCheck";

fn arg_strs(diagnostic: &Diagnostic) -> Vec<&str> {
    diagnostic.args.iter().map(AsRef::as_ref).collect()
}

#[test]
fn switch_colon_form_rejects_bare_default_and_unguarded_constant_labels() {
    let bare_default = "class A { void m(Object o) { switch (o) { case default: break; } } }";
    let diagnostics = run_check(
        bare_default,
        STRUCTURE,
        DiagnosticKind::JDefaultLabelNotAllowed,
        at_release(21),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(bare_default, diagnostics[0].range), "default");
    assert!(
        run_check(
            bare_default,
            STRUCTURE,
            DiagnosticKind::JDefaultLabelNotAllowed,
            at_release(20),
        )
        .is_empty()
    );
    assert!(
        run_check(
            bare_default,
            STRUCTURE,
            DiagnosticKind::JDefaultLabelNotAllowed,
            preview_at(20, false),
        )
        .is_empty()
    );
    assert_eq!(
        run_check(
            bare_default,
            STRUCTURE,
            DiagnosticKind::JDefaultLabelNotAllowed,
            preview_at(20, true),
        )
        .len(),
        1
    );

    let guarded_colon = "class A { void m(int n) { switch (n) { case 1 when true: break; } } }";
    let diagnostics = run_check(
        guarded_colon,
        STRUCTURE,
        DiagnosticKind::JGuardNotAllowed,
        at_release(21),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(guarded_colon, diagnostics[0].range), "when");
    assert_eq!(
        diagnostics[0].checked_at(),
        Some(offset_of(guarded_colon, ":"))
    );
}

#[test]
fn switch_rule_default_and_guard_patterns_and_order_regressions() {
    let mixed = "class A { void m(Object o) { switch (o) { case 1, default -> {} } } }";
    let diagnostics = run_check(
        mixed,
        STRUCTURE,
        DiagnosticKind::JDefaultLabelNotAllowed,
        at_release(21),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(mixed, diagnostics[0].range), "default");

    let reversed = "class A { void m(Object o) { switch (o) { case default, null -> {} } } }";
    let diagnostics = run_check(
        reversed,
        STRUCTURE,
        DiagnosticKind::JDefaultLabelNotAllowed,
        at_release(21),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(reversed, diagnostics[0].range), "default");

    let guarded_null_default =
        "class A { void m(Object o) { switch (o) { case null, default when true -> {} } } }";
    let all = run_check_all(
        guarded_null_default,
        STRUCTURE,
        DiagnosticKind::JGuardNotAllowed,
        at_release(21),
    );
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].kind, DiagnosticKind::JGuardNotAllowed);
    assert_eq!(slice(guarded_null_default, all[0].range), "when");
    assert_eq!(
        all[0].checked_at(),
        Some(offset_of(guarded_null_default, "->"))
    );

    for valid in [
        "class A { void m(Object o) { switch (o) { case R(_) when true -> {} } } }",
        "class A { void m(Object o) { switch (o) { case final _ when true -> {} } } }",
        "class A { void m(Object o) { switch (o) { case null, default -> {} } } }",
        "class A { void m(Object o) { switch (o) { case null, default: break; } } }",
    ] {
        let found = run_check_all(
            valid,
            STRUCTURE,
            DiagnosticKind::JGuardNotAllowed,
            at_release(22),
        );
        assert!(found.is_empty(), "{valid}: {found:?}");
    }
}

#[test]
fn receiver_parameter_forbids_array_brackets_and_varargs() {
    for (source, after) in [
        ("class A { void m(A this[]) {} }", "["),
        (
            "class Outer { class Inner { Inner(Outer Outer.this[]) {} } }",
            "[",
        ),
        (
            "class Outer { class Inner { Inner(Outer... Outer.this) {} } }",
            ")",
        ),
        ("class A { void m(A... this) {} }", ")"),
    ] {
        let diagnostics = run_check(
            source,
            STRUCTURE,
            DiagnosticKind::JReceiverArrayOrVarargs,
            at_release(22),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(source, diagnostics[0].range), "this", "{source}");
        let after_offset = offset_of(source, after);
        assert_eq!(diagnostics[0].reported_at(), after_offset, "{source}");
        assert_eq!(diagnostics[0].checked_at(), Some(after_offset), "{source}");
    }

    for valid in [
        "class A { void m(A this) {} }",
        "class Outer { class Inner { Inner(Outer Outer.this) {} } }",
    ] {
        assert!(
            run_check(
                valid,
                STRUCTURE,
                DiagnosticKind::JReceiverArrayOrVarargs,
                at_release(22),
            )
            .is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn varargs_old_array_syntax_reports_exact_brackets_range() {
    let single = "class A { void m(int... x[]) {} }";
    let diagnostics = run_check(
        single,
        STRUCTURE,
        DiagnosticKind::JVarargsAndOldArraySyntax,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(single, diagnostics[0].range), "[]");

    let multi = "class A { void m(String... xs[][]) {} }";
    let diagnostics = run_check(
        multi,
        STRUCTURE,
        DiagnosticKind::JVarargsAndOldArraySyntax,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(multi, diagnostics[0].range), "[][]");

    for valid in [
        "class A { void m(int[]... xs) {} }",
        "class A { void m(int xs[]) {} }",
    ] {
        assert!(
            run_check(
                valid,
                STRUCTURE,
                DiagnosticKind::JVarargsAndOldArraySyntax,
                at_release(22),
            )
            .is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn record_component_rejects_every_modifier_keyword_and_reports_first() {
    let modifiers = [
        "public",
        "protected",
        "private",
        "abstract",
        "transient",
        "volatile",
        "synchronized",
        "native",
        "strictfp",
        "default",
        "static",
        "final",
    ];
    for modifier in modifiers {
        let source = format!("record R({modifier} int x) {{}}");
        let diagnostics = run_check(
            &source,
            STRUCTURE,
            DiagnosticKind::JRecordComponentModifier,
            at_release(22),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(&source, diagnostics[0].range), modifier, "{source}");
    }

    for (mods, first) in [
        ("public final", "public"),
        ("sealed final", "sealed"),
        ("non-sealed final", "non-sealed"),
        ("non-sealed static", "non-sealed"),
        ("private transient", "private"),
    ] {
        let source = format!("record R({mods} int x) {{}}");
        let diagnostics = run_check(
            &source,
            STRUCTURE,
            DiagnosticKind::JRecordComponentModifier,
            at_release(22),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(&source, diagnostics[0].range), first, "{source}");
    }
}

#[test]
fn record_component_partial_non_prefix_and_varargs_old_array_syntax() {
    for tokens in [
        &[(SyntaxKind::IDENT, "non"), (SyntaxKind::MINUS, "-")][..],
        &[
            (SyntaxKind::IDENT, "non"),
            (SyntaxKind::MINUS, "-"),
            (SyntaxKind::IDENT, "other"),
        ][..],
    ] {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::RECORD_COMPONENT));
        for &(kind, text) in tokens {
            builder.token(raw(kind), text);
        }
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let diagnostics = run_on_root(
            &root,
            STRUCTURE,
            DiagnosticKind::JRecordComponentModifier,
            at_release(22),
        );
        assert!(diagnostics.is_empty(), "{tokens:?}: {diagnostics:?}");
    }

    let varargs_old = "record R(int... x[]) {}";
    let diagnostics = run_check(
        varargs_old,
        STRUCTURE,
        DiagnosticKind::JRecordComponentOldArraySyntax,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(varargs_old, diagnostics[0].range), "[]");

    let valid = "record R(@Ann int[] a, int... b) {}";
    assert!(
        run_check_all(
            valid,
            STRUCTURE,
            DiagnosticKind::JRecordComponentModifier,
            at_release(22),
        )
        .is_empty()
    );
}

#[test]
fn unnamed_local_without_initializer_checks_blocks_switches_and_for_loops() {
    let code = DiagnosticKind::JUnnamedVariableWithoutInitializer;
    for source in [
        "class A { void m() { int _; } }",
        "class A { void m(int n) { switch (n) { case 1: int _; break; } } }",
        "class A { void m(int n) { switch (n) { case 1 -> int _; } } }",
        "class A { void m() { for (int _; ; ) {} } }",
        "class A { void m() { int a = 1, _; } }",
    ] {
        assert!(
            run_check(source, STRUCTURE, code, at_release(21)).is_empty(),
            "{source} @ 21"
        );
        let diagnostics = run_check(source, STRUCTURE, code, at_release(22));
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(source, diagnostics[0].range).trim(), "_", "{source}");
        assert_eq!(
            diagnostics[0].reported_at(),
            diagnostics[0].range.end(),
            "{source}"
        );
    }

    let two = "class A { void m() { int _, _; } }";
    let diagnostics = run_check(two, STRUCTURE, code, at_release(22));
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");

    for valid in [
        "class A { void m() { int _ = 1; } }",
        "class A { void m() { for (int _ = 0; ; ) {} } }",
        "class A { void m() { int x; } }",
        "class A { int _; }",
    ] {
        assert!(
            run_check(valid, STRUCTURE, code, at_release(22)).is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn restricted_declaration_names_cover_all_five_type_kinds_including_annotations() {
    let code = DiagnosticKind::JRestrictedTypeNotAllowed;
    let cases = [
        ("var", 9u8, 10u8),
        ("yield", 13, 14),
        ("record", 15, 16),
        ("sealed", 16, 17),
        ("permits", 16, 17),
    ];
    for (name, below, restricted) in cases {
        let forms = [
            format!("class {name} {{}}"),
            format!("interface {name} {{}}"),
            format!("enum {name} {{}}"),
            format!("record {name}() {{}}"),
            format!("@interface {name} {{}}"),
        ];
        for source in &forms {
            assert!(
                run_check(source, STRUCTURE, code, at_release(below)).is_empty(),
                "{source} @ {below}"
            );
            let diagnostics = run_check(source, STRUCTURE, code, at_release(restricted));
            assert_eq!(
                diagnostics.len(),
                1,
                "{source} @ {restricted}: {diagnostics:?}"
            );
            assert_eq!(slice(source, diagnostics[0].range), name, "{source}");
            assert_eq!(arg_strs(&diagnostics[0]), [name], "{source}");
        }
    }
}

#[test]
fn constructor_name_validation_across_all_owner_kinds() {
    let code = DiagnosticKind::JInvalidMethodDeclaration;
    for (source, expected) in [
        ("enum E { A; E() {} }", None),
        ("enum E { A; private Wrong() {} }", Some("Wrong")),
        ("record R(int x) { R(int x) { this.x = x; } }", None),
        ("record R(int x) { R {} }", None),
        ("record R(int x) { Wrong(int x) {} }", Some("Wrong")),
        ("class A { Object o = new Object() { A() {} }; }", Some("A")),
        ("enum E { A { E() {} }; }", Some("E")),
        ("A() {} void main() {}", Some("A")),
        ("interface I { Wrong() {} }", None),
        ("@interface Ann { Wrong() {} }", None),
    ] {
        let diagnostics = run_check(source, STRUCTURE, code, at_release(25));
        match expected {
            Some(name) => {
                assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
                assert_eq!(slice(source, diagnostics[0].range), name, "{source}");
            }
            None => assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}"),
        }
    }
}

#[test]
fn non_sealed_spelling_flags_comments_and_whitespace_but_not_other_words() {
    let code = DiagnosticKind::JNonSealedSpelling;
    for (source, expected) in [
        ("non/* */-sealed class A {}", "non/* */-sealed"),
        ("non - sealed class A {}", "non - sealed"),
        ("non -sealed class A {}", "non -sealed"),
        ("non- sealed class A {}", "non- sealed"),
        ("non-/* */sealed class A {}", "non-/* */sealed"),
    ] {
        let diagnostics = run_check(source, STRUCTURE, code, at_release(22));
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(slice(source, diagnostics[0].range), expected, "{source}");
    }

    assert!(run_check("non-sealed class A {}", STRUCTURE, code, at_release(22)).is_empty());

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    builder.token(raw(SyntaxKind::IDENT), "non");
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.token(raw(SyntaxKind::MINUS), "-");
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.token(raw(SyntaxKind::IDENT), "other");
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    assert!(run_on_root(&root, STRUCTURE, code, at_release(22)).is_empty());
}

#[test]
fn compact_source_file_package_declaration_rejected_only_for_implicit_class() {
    let code = DiagnosticKind::JCompactSourceFileWithPackage;
    let source = "package p.q; void main() {}";
    let diagnostics = run_check(source, STRUCTURE, code, at_release(25));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(source, diagnostics[0].range), "package p.q;");

    for valid in ["package p; class A {}", "void main() {}"] {
        assert!(
            run_check(valid, STRUCTURE, code, at_release(25)).is_empty(),
            "{valid}"
        );
    }
}

#[test]
fn initializer_in_interface_and_annotation_reports_block_or_fallback() {
    let code = DiagnosticKind::JInitializerInInterface;
    for source in [
        "interface I { {} static {} }",
        "@interface Ann { {} static {} }",
    ] {
        let diagnostics = run_check(source, STRUCTURE, code, at_release(22));
        assert_eq!(diagnostics.len(), 2, "{source}: {diagnostics:?}");
        for diagnostic in &diagnostics {
            assert_eq!(slice(source, diagnostic.range).trim(), "{}", "{source}");
        }
    }

    for valid in [
        "class C { {} static {} }",
        "enum E { A; {} static {} }",
        "record R() { static {} }",
    ] {
        assert!(
            run_check(valid, STRUCTURE, code, at_release(22)).is_empty(),
            "{valid}"
        );
    }

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::INTERFACE_DECL));
    builder.start_node(raw(SyntaxKind::CLASS_BODY));
    builder.start_node(raw(SyntaxKind::INITIALIZER_BLOCK));
    builder.token(raw(SyntaxKind::STATIC_KW), "static");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let text = root.text().to_string();
    let diagnostics = run_on_root(&root, STRUCTURE, code, at_release(22));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(&text, diagnostics[0].range), "static");
    assert_eq!(diagnostics[0].reported_at(), TextSize::from(0));
}

#[test]
fn type_pattern_checks_final_without_variable_and_var_placement() {
    let switch_final = "class A { void m(Object o) { switch (o) { case final String -> {} } } }";
    let diagnostics = run_check(
        switch_final,
        STRUCTURE,
        DiagnosticKind::JModifierNotAllowed,
        at_release(22),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(switch_final, diagnostics[0].range), "final");

    let missing_type = "class A { boolean m(Object o) { return o instanceof R(final); } }";
    assert!(
        run_check(
            missing_type,
            STRUCTURE,
            DiagnosticKind::JModifierNotAllowed,
            at_release(22),
        )
        .is_empty()
    );

    let root = parse_root(missing_type);
    assert!(
        root.descendants()
            .any(|n| n.kind() == SyntaxKind::RECORD_PATTERN)
    );

    for top_level in [
        "class A { boolean m(Object o) { return o instanceof var v; } }",
        "class A { void m(Object o) { switch (o) { case var v -> {} } } }",
        "class A { void m(Object o) { switch (o) { case var v: break; } } }",
    ] {
        let diagnostics = run_check(
            top_level,
            STRUCTURE,
            DiagnosticKind::JRestrictedTypeNotAllowed,
            at_release(22),
        );
        assert_eq!(diagnostics.len(), 1, "{top_level}: {diagnostics:?}");
        assert_eq!(slice(top_level, diagnostics[0].range).trim(), "var");
        assert_eq!(arg_strs(&diagnostics[0]), ["var"]);
        assert!(
            run_check(
                top_level,
                STRUCTURE,
                DiagnosticKind::JRestrictedTypeNotAllowed,
                at_release(9),
            )
            .is_empty(),
            "{top_level} @ 9"
        );
    }

    for nested in [
        "class A { boolean m(Object o) { return o instanceof R(var v); } }",
        "class A { void m(Object o) { switch (o) { case R(var v) -> {} } } }",
    ] {
        assert!(
            run_check(
                nested,
                STRUCTURE,
                DiagnosticKind::JRestrictedTypeNotAllowed,
                at_release(22),
            )
            .is_empty(),
            "{nested}"
        );
    }
}
