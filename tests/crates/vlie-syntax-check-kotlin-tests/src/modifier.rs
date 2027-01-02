// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::ExpectedDiagnostic;
use super::check_kotlin as run_check;

use vlie_diagnostics::{Diagnostic, DiagnosticKind};

#[test]
fn class_modality_has_no_unexpected_modifier_diagnostics() {
    use DiagnosticKind::{KConflictingModifiers, KDuplicateModifier};

    let cases: &[(&str, &[ExpectedDiagnostic])] = &[
        ("open open class Foo", &[(KDuplicateModifier, 5, 9)]),
        ("open class Foo", &[]),
        (
            "abstract final class Foo",
            &[
                (KConflictingModifiers, 0, 8),
                (KConflictingModifiers, 9, 14),
            ],
        ),
        ("open abstract class Foo {}", &[]),
    ];
    for &(source, expected) in cases {
        let actual: Vec<_> = check_kotlin(source)
            .into_iter()
            .map(|diagnostic| {
                (
                    diagnostic.kind,
                    usize::from(diagnostic.range.start()),
                    usize::from(diagnostic.range.end()),
                )
            })
            .collect();
        assert_eq!(actual, expected, "{source}");
    }
}

#[test]
fn abstract_override_not_conflicting() {
    // `abstract override` is valid and required when re-abstracting a concrete inherited method
    let diags = check_kotlin("abstract class A { abstract override fun f(): String }");
    assert!(diags.is_empty());
}

#[test]
fn public_private_conflict() {
    let diags = check_kotlin("class Foo { public private val x: Int = 1 }");
    assert_eq!(diags.len(), 2);
    assert!(
        diags
            .iter()
            .all(|d| d.kind == DiagnosticKind::KConflictingModifiers)
    );
}

#[test]
fn const_on_function_not_applicable() {
    let diags = check_kotlin("const fun f() {}");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KModifierNotApplicable);
}

#[test]
fn vararg_applicability_depends_on_parameter_context() {
    for source in ["vararg fun f() {}", "vararg val x = 1"] {
        let diagnostics = check_kotlin(source);
        assert_eq!(diagnostics.len(), 1, "{source}");
        assert_eq!(diagnostics[0].kind, DiagnosticKind::KModifierNotApplicable);
        assert_eq!(usize::from(diagnostics[0].range.start()), 0);
        assert_eq!(usize::from(diagnostics[0].range.end()), "vararg".len());
    }
    for source in ["fun f(vararg x: Int) {}", "class C(vararg val x: Int)"] {
        assert!(check_kotlin(source).is_empty(), "{source}");
    }
}

#[test]
fn function_modifiers_require_function_declarations() {
    for (modifier, accepted) in [
        (
            "tailrec",
            "tailrec fun f(n: Int): Int = if (n == 0) 0 else f(n - 1)",
        ),
        (
            "operator",
            "class C { operator fun plus(other: C): C = this }",
        ),
        ("infix", "class C { infix fun same(other: C): C = this }"),
    ] {
        let rejected = format!("{modifier} val x = 1");
        let diagnostics = check_kotlin(&rejected);
        assert_eq!(diagnostics.len(), 1, "{rejected}");
        assert_eq!(diagnostics[0].kind, DiagnosticKind::KModifierNotApplicable);
        assert_eq!(usize::from(diagnostics[0].range.start()), 0);
        assert_eq!(usize::from(diagnostics[0].range.end()), modifier.len());
        assert!(check_kotlin(accepted).is_empty(), "{accepted}");
    }
}

fn check_kotlin(source: &str) -> Vec<Diagnostic> {
    run_check(source, "KModifierList")
}

#[test]
fn reified_and_dangling_modifiers_use_their_owning_declaration() {
    for (source, expected) in [
        ("reified fun f() {}", &["reified"][..]),
        ("inline fun <reified T> f() {}", &[][..]),
        ("reified val x = 1", &["reified"][..]),
        ("reified reified", &[][..]),
        ("public public fun f() {}", &["public"][..]),
    ] {
        super::assert_ranges(source, "KModifierList", expected);
    }
}

#[test]
fn external_modifier_is_recognized_in_duplicates() {
    let source = "external external fun f()";
    let diagnostics = super::check_kotlin(source, "KModifierList");
    assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
    assert_eq!(
        diagnostics[0].kind,
        DiagnosticKind::KDuplicateModifier,
        "{source}"
    );
    assert_eq!(
        usize::from(diagnostics[0].range.start()),
        "external ".len(),
        "{source}"
    );
    assert!(super::check_kotlin("external fun f()", "KModifierList").is_empty());
}

#[test]
fn unknown_tokens_in_partial_modifier_list_do_not_become_modifiers() {
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind as K;

    // A real parse only includes recognized modifier keywords. Partial public
    // CSTs can contain arbitrary identifier tokens, which must be ignored.
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(K::KT_FUN_DECL as u16));
    builder.start_node(RawKind(K::KT_MODIFIER_LIST as u16));
    for (index, modifier) in ["unknown", "unknown", "external", "external"]
        .into_iter()
        .enumerate()
    {
        if index != 0 {
            builder.token(RawKind(K::WHITESPACE as u16), " ");
        }
        builder.token(RawKind(K::IDENT as u16), modifier);
    }
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.name() == "KModifierList")
        .unwrap();
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::KDuplicateModifier);
    assert_eq!(
        usize::from(diagnostics[0].range.start()),
        "unknown unknown external ".len()
    );
}

#[test]
fn every_kotlin_modifier_keyword_is_recognized_as_a_duplicate() {
    // Exercise all 31 KtModifier variants via duplicate detection on a natural owner.
    let cases = [
        ("abstract abstract class C", "abstract"),
        ("final final class C", "final"),
        ("open open class C", "open"),
        ("annotation annotation class C", "annotation"),
        ("sealed sealed class C", "sealed"),
        ("data data class C(val x: Int)", "data"),
        ("class C { override override fun f() {} }", "override"),
        ("class C { lateinit lateinit var x: String }", "lateinit"),
        ("class O { inner inner class I }", "inner"),
        ("enum enum class E { A }", "enum"),
        ("class C { companion companion object {} }", "companion"),
        ("inline inline fun f() {}", "inline"),
        ("value value class V(val x: Int)", "value"),
        (
            "inline fun f(noinline noinline g: () -> Unit) {}",
            "noinline",
        ),
        (
            "inline fun f(crossinline crossinline g: () -> Unit) {}",
            "crossinline",
        ),
        ("inline fun <reified reified T> f() {}", "reified"),
        ("fun f(vararg vararg xs: Int) {}", "vararg"),
        ("suspend suspend fun f() {}", "suspend"),
        ("tailrec tailrec fun f() {}", "tailrec"),
        (
            "class C { operator operator fun plus(o: C) = this }",
            "operator",
        ),
        ("class C { infix infix fun to(o: C) = this }", "infix"),
        ("external external fun f()", "external"),
        ("const const val X = 1", "const"),
        ("expect expect class C", "expect"),
        ("actual actual class C", "actual"),
        ("public public class C", "public"),
        ("private private class C", "private"),
        ("class O { protected protected class I }", "protected"),
        ("internal internal class C", "internal"),
        ("class C<out out T>", "out"),
        ("class C<in in T>", "in"),
    ];
    for (source, keyword) in cases {
        let diagnostics = check_kotlin(source);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(
            diagnostics[0].kind,
            DiagnosticKind::KDuplicateModifier,
            "{source}"
        );
        assert_eq!(&source[diagnostics[0].range], keyword, "{source}");
    }
}

#[test]
fn private_open_and_abstract_are_compatible_on_classes_and_objects_only() {
    use DiagnosticKind::KConflictingModifiers;

    for source in [
        "private open class C",
        "open private class C",
        "private abstract class C",
        "abstract private class C",
        "private open interface I",
        "private open object O",
        "private abstract object O",
    ] {
        assert!(check_kotlin(source).is_empty(), "{source}");
    }

    for (source, expected) in [
        (
            "class C { private open fun f() {} }",
            &["private", "open"][..],
        ),
        ("class C { open private fun f() {} }", &["open", "private"]),
        (
            "abstract class C { private abstract fun f() }",
            &["private", "abstract"],
        ),
        (
            "abstract class C { abstract private fun f() }",
            &["abstract", "private"],
        ),
        ("class C { private open val x = 1 }", &["private", "open"]),
        (
            "abstract class C { private abstract val x: Int }",
            &["private", "abstract"],
        ),
    ] {
        let diagnostics = check_kotlin(source);
        assert!(
            diagnostics.iter().all(|d| d.kind == KConflictingModifiers),
            "{source}: {diagnostics:?}"
        );
        let actual: Vec<_> = diagnostics.iter().map(|d| source[d.range].trim()).collect();
        assert_eq!(actual, expected, "{source}");
    }
}

#[test]
fn visibility_on_plain_class_param_checks_all_four_visibility_modifiers() {
    for vis in ["public", "private", "protected", "internal"] {
        let rejected = format!("class C({vis} x: Int)");
        super::assert_ranges(&rejected, DiagnosticKind::KModifierNotApplicable, &[vis]);

        let val_ok = format!("class C({vis} val x: Int)");
        super::assert_ranges(&val_ok, DiagnosticKind::KModifierNotApplicable, &[]);

        let var_ok = format!("class C({vis} var x: Int)");
        super::assert_ranges(&var_ok, DiagnosticKind::KModifierNotApplicable, &[]);
    }
}

#[test]
fn modifier_not_applicable_covers_all_seven_owner_restricted_modifiers() {
    use DiagnosticKind::KModifierNotApplicable;

    for (source, expected) in [
        ("const class C", &["const"][..]),
        ("const fun f() {}", &["const"]),
        ("const val x = 1", &[]),
        ("lateinit class C", &["lateinit"]),
        ("lateinit fun f() {}", &["lateinit"]),
        ("class C { lateinit var x: String }", &[]),
        ("vararg class C", &["vararg"]),
        ("vararg fun f() {}", &["vararg"]),
        ("vararg val x = 1", &["vararg"]),
        ("fun f(vararg x: Int) {}", &[]),
        ("class C(vararg val x: Int)", &[]),
        ("reified class C", &["reified"]),
        ("reified fun f() {}", &["reified"]),
        ("reified val x = 1", &["reified"]),
        ("inline fun <reified T> f() {}", &[]),
        ("tailrec class C", &["tailrec"]),
        ("tailrec val x = 1", &["tailrec"]),
        ("tailrec fun f() {}", &[]),
        ("operator class C", &["operator"]),
        ("operator val x = 1", &["operator"]),
        ("class C { operator fun inc() = this }", &[]),
        ("infix class C", &["infix"]),
        ("infix val x = 1", &["infix"]),
        ("class C { infix fun join(o: C) = this }", &[]),
    ] {
        super::assert_ranges(source, KModifierNotApplicable, expected);
    }
}

#[test]
fn star_projection_modifiers_distinguish_type_positions_from_call_type_arguments() {
    use DiagnosticKind::{KConflictingModifiers, KDuplicateModifier, KModifierNotApplicable};

    for (source, code, expected) in [
        ("val x: List<in *>", KModifierNotApplicable, &["in"][..]),
        ("val x: List<out *>", KModifierNotApplicable, &["out"]),
        (
            "typealias T = Map<in *, out *>",
            KModifierNotApplicable,
            &["in", "out"],
        ),
        (
            "val x: List<in out *>",
            KConflictingModifiers,
            &["in", "out"],
        ),
        (
            "val x: List<in out *>",
            KModifierNotApplicable,
            &["in", "out"],
        ),
        ("val x: List<out out *>", KDuplicateModifier, &["out"]),
        (
            "val x: List<out out *>",
            KModifierNotApplicable,
            &["out", "out"],
        ),
        // Call-site type arguments are excluded from type-position star-projection checks.
        ("fun f() { foo<in *>() }", KModifierNotApplicable, &[]),
        ("val x: List<*>", KModifierNotApplicable, &[]),
        ("val x: List<in Int>", KModifierNotApplicable, &[]),
    ] {
        super::assert_ranges(source, code, expected);
    }
}

#[test]
fn third_modifier_order_preserves_first_diagnostic_per_token() {
    use DiagnosticKind::{KConflictingModifiers, KDuplicateModifier};

    // `in out in`: first two conflict; third is duplicate of `in`.
    let in_out_in = check_kotlin("class C<in out in T>");
    let kinds: Vec<_> = in_out_in.iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        [
            KConflictingModifiers,
            KConflictingModifiers,
            KDuplicateModifier
        ]
    );

    // `final open open`: first two conflict; third conflicts with `final` before seeing `open`.
    let final_open_open = check_kotlin("final open open class C");
    let kinds: Vec<_> = final_open_open.iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        [
            KConflictingModifiers,
            KConflictingModifiers,
            KConflictingModifiers
        ]
    );

    // Detached KT_MODIFIER_LIST (no parent) still checks duplicates and conflicts.
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(rowan::SyntaxKind(
        vlie_syntax_kind::SyntaxKind::KT_MODIFIER_LIST as u16,
    ));
    builder.token(
        rowan::SyntaxKind(vlie_syntax_kind::SyntaxKind::IDENT as u16),
        "public",
    );
    builder.token(
        rowan::SyntaxKind(vlie_syntax_kind::SyntaxKind::WHITESPACE as u16),
        " ",
    );
    builder.token(
        rowan::SyntaxKind(vlie_syntax_kind::SyntaxKind::IDENT as u16),
        "private",
    );
    builder.finish_node();
    let detached = vlie_syntax::parser::SyntaxNode::new_root(builder.finish());
    let detached_diags = super::run_check_on_root(&detached, "KModifierList");
    assert_eq!(
        detached_diags.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [KConflictingModifiers, KConflictingModifiers]
    );
}

#[test]
fn modifier_checks_apply_in_kotlin_scripts() {
    super::assert_script_ranges(
        "open open class C",
        DiagnosticKind::KDuplicateModifier,
        &["open"],
    );
    super::assert_script_ranges(
        "public private val x = 1",
        DiagnosticKind::KConflictingModifiers,
        &["public", "private"],
    );
    super::assert_script_ranges(
        "const fun f() {}",
        DiagnosticKind::KModifierNotApplicable,
        &["const"],
    );
}

#[test]
fn modifier_interactions_with_annotations_multi_conflicts_and_nested_star_projections() {
    use DiagnosticKind::{KConflictingModifiers, KDuplicateModifier, KModifierNotApplicable};

    // Interleaved annotations do not disrupt duplicate or conflict detection.
    let annotated = check_kotlin("@A public @B private class C");
    assert_eq!(
        annotated
            .iter()
            .map(|d| (d.kind, "@A public @B private class C"[d.range].trim()))
            .collect::<Vec<_>>(),
        [
            (KConflictingModifiers, "public"),
            (KConflictingModifiers, "private"),
        ]
    );

    // Two independent conflict groups in one modifier list report all four tokens.
    let two_groups = check_kotlin("public private open final class C");
    assert_eq!(
        two_groups
            .iter()
            .map(|d| (d.kind, "public private open final class C"[d.range].trim()))
            .collect::<Vec<_>>(),
        [
            (KConflictingModifiers, "public"),
            (KConflictingModifiers, "private"),
            (KConflictingModifiers, "open"),
            (KConflictingModifiers, "final"),
        ]
    );

    // Precedence: conflict is checked before applicability; duplicate is reported on the 2nd token,
    // while applicability is reported on the 1st token.
    let dup_not_app = check_kotlin("lateinit lateinit fun f() {}");
    assert_eq!(
        dup_not_app
            .iter()
            .map(|d| (d.kind, "lateinit lateinit fun f() {}"[d.range].trim()))
            .collect::<Vec<_>>(),
        [
            (KModifierNotApplicable, "lateinit"),
            (KDuplicateModifier, "lateinit"),
        ]
    );

    // `private vararg x: Int` on a plain class param flags `private` (not applicable without val/var)
    // while accepting `vararg`.
    super::assert_ranges(
        "class C(private vararg x: Int)",
        KModifierNotApplicable,
        &["private"],
    );

    // Nested and nullable star projections in type arguments still report KModifierNotApplicable.
    super::assert_ranges(
        "val m: Map<String, List<out *>?>",
        KModifierNotApplicable,
        &["out"],
    );
    super::assert_ranges(
        "fun f(x: Array<in Array<out *>>)",
        KModifierNotApplicable,
        &["out"],
    );
}
