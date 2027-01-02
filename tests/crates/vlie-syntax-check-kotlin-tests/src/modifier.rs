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
