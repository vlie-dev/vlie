// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The modifier list of a declaration, its inherited `expect`, and the `infix`
//! modifier on a function that can't be called infix.

use vlie_analysis_declarations_kotlin::semantic::modifiers::{
    has_modifier, is_expect, modifier_range,
};
use vlie_analysis_declarations_kotlin::semantic::operators::KotlinInfixModifierCheck;
use vlie_diagnostics::DiagnosticKind;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

use crate::marked::Fixture;

/// The syntax tree of the Kotlin `source`.
fn tree(source: &str) -> SyntaxNode {
    let (db, file) = TestDb::single_kotlin(source);
    vlie_parse_queries::queries::full_cst(db.db(), file).cst()
}

/// The last node of `kind`, which is the innermost one of a nest.
fn last(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
    root.descendants()
        .filter(|node| node.kind() == kind)
        .last()
        .expect("a node of the kind")
}

/// Whether each source, whose last declaration of `kind` is asked about,
/// carries `modifier`.
#[test]
fn a_modifier_is_a_word_of_the_own_modifier_list() {
    let fun = SyntaxKind::KT_FUN_DECL;
    let property = SyntaxKind::KT_PROPERTY_DECL;
    for (source, kind, modifier, expected) in [
        ("infix fun Int.f(x: Int) {}", fun, "infix", true),
        ("private infix fun Int.f(x: Int) {}", fun, "infix", true),
        ("infix private fun Int.f(x: Int) {}", fun, "infix", true),
        ("fun f() {}", fun, "infix", false),
        ("private fun f() {}", fun, "infix", false),
        // A name in an annotation or its argument is no modifier.
        ("@Tag(infix) private fun f() {}", fun, "infix", false),
        ("@infix fun f() {}", fun, "infix", false),
        ("@Tag(infix) infix fun f() {}", fun, "infix", true),
        // Only the own list counts, not one around or inside.
        ("private class C { fun f() {} }", fun, "private", false),
        ("fun f() { const val x = 1 }", fun, "const", false),
        ("const val x = 1", property, "const", true),
        ("val const = 1", property, "const", false),
        // A word is compared whole.
        ("internal fun f() {}", fun, "intern", false),
        ("fun f() {}", fun, "", false),
    ] {
        let node = last(&tree(source), kind);
        assert_eq!(
            has_modifier(&node, modifier),
            expected,
            "`{modifier}` of the last {kind:?} in `{source}`"
        );
        assert_eq!(
            modifier_range(&node, modifier).is_some(),
            expected,
            "the range of `{modifier}` in `{source}`"
        );
    }
}

#[test]
fn the_range_of_a_modifier_is_the_word_alone() {
    for (source, modifier) in [
        ("infix fun f() {}", "infix"),
        ("/* infix */ public infix fun f() {}", "infix"),
        ("@Tag(infix) public\n  infix fun f() {}", "infix"),
        // The first of a repeated modifier is the one reported.
        ("private private fun f() {}", "private"),
    ] {
        let node = last(&tree(source), SyntaxKind::KT_FUN_DECL);
        let range = modifier_range(&node, modifier).expect(source);
        let start = if source.starts_with("private") {
            0
        } else {
            source.rfind(modifier).expect("the modifier")
        };
        assert_eq!(
            (usize::from(range.start()), usize::from(range.end())),
            (start, start + modifier.len()),
            "`{modifier}` in `{source}`"
        );
    }
}

/// An `expect` classifier makes its members `expect`, and nothing that runs.
#[test]
fn expect_is_inherited_through_classifiers_alone() {
    let property = SyntaxKind::KT_PROPERTY_DECL;
    for (source, kind, expected) in [
        ("expect val x: Int", property, true),
        ("val x: Int", property, false),
        ("expect class C { val x: Int }", property, true),
        ("expect object O { val x: Int }", property, true),
        ("class C { val x: Int = 1 }", property, false),
        ("class C { expect val x: Int }", property, true),
        ("expect class C { class D { val x: Int } }", property, true),
        (
            "expect class C { companion object { val x: Int } }",
            property,
            true,
        ),
        ("class C { expect class D { val x: Int } }", property, true),
        // A sibling or a nested `expect` says nothing about the property.
        ("expect class C\nval x: Int = 1", property, false),
        ("class C { expect class D }\nval x = 1", property, false),
        ("expect enum class E { A { val x = 1 } }", property, true),
        ("enum class E { A { val x = 1 } }", property, false),
        // A body ends the inheritance, even in an `expect` declaration.
        ("expect fun f() { val x = 1 }", property, false),
        ("expect class C { fun f() { val x = 1 } }", property, false),
        ("expect class C { init { val x = 1 } }", property, false),
        ("expect val a: Any = object { val x = 1 }", property, false),
        // The classifiers count themselves.
        ("expect class C", SyntaxKind::KT_CLASS_DECL, true),
        (
            "expect class C { class D }",
            SyntaxKind::KT_CLASS_DECL,
            true,
        ),
        ("class C { class D }", SyntaxKind::KT_CLASS_DECL, false),
        ("expect object O", SyntaxKind::KT_OBJECT_DECL, true),
        // A function is no classifier, so it passes nothing on.
        ("expect fun f()", SyntaxKind::KT_FUN_DECL, false),
        (
            "expect class C { fun f() }",
            SyntaxKind::KT_CLASS_BODY,
            true,
        ),
    ] {
        assert_eq!(
            is_expect(&last(&tree(source), kind)),
            expected,
            "the last {kind:?} in `{source}`"
        );
    }
}

/// Assert that each source reports the name of the function at each marked
/// `infix`. The verdicts are kotlinc's `INAPPLICABLE_INFIX_MODIFIER`.
#[track_caller]
fn infix_reports(cases: &[(&str, &[&str])]) {
    let fixture = Fixture::new(|| Box::new(KotlinInfixModifierCheck));
    for (source, names) in cases {
        let args: Vec<[&str; 1]> = names.iter().map(|name| [*name]).collect();
        let expected: Vec<_> = args
            .iter()
            .map(|args| (DiagnosticKind::KInapplicableInfixModifier, &args[..]))
            .collect();
        fixture.reports(source, &expected);
    }
}

#[test]
fn infix_needs_a_receiver() {
    infix_reports(&[
        ("«infix» fun f(x: Int) {}", &["f"]),
        ("infix fun Int.f(x: Int) {}", &[]),
        ("infix fun <T> T.f(x: T) {}", &[]),
        ("class C { infix fun f(x: Int) {} }", &[]),
        ("interface I { infix fun f(x: Int) }", &[]),
        ("object O { infix fun f(x: Int) {} }", &[]),
        (
            "class C { companion object { infix fun f(x: Int) {} } }",
            &[],
        ),
        ("enum class E { A { infix fun f(x: Int) {} } }", &[]),
        // A context parameter is no receiver.
        ("class C\ncontext(c: C) «infix» fun f(x: Int) {}", &["f"]),
        ("class C\ncontext(c: C) infix fun Int.f(x: Int) {}", &[]),
    ]);
}

#[test]
fn infix_needs_exactly_one_value_parameter() {
    infix_reports(&[
        ("class C { «infix» fun f() {} }", &["f"]),
        ("class C { «infix» fun f(x: Int, y: Int) {} }", &["f"]),
        ("class C { «infix» fun f(x: Int, y: Int = 1) {} }", &["f"]),
        ("«infix» fun Int.f() {}", &["f"]),
        ("«infix» fun Int.f(x: Int, y: Int) {}", &["f"]),
        ("«infix» fun Int.f(vararg x: Int) {}", &["f"]),
        ("class C { «infix» fun f(vararg x: Int) {} }", &["f"]),
        ("class C { infix fun f(x: Int = 1) {} }", &[]),
        ("infix fun Int.f(noinline x: () -> Int) {}", &[]),
        ("class C { fun f() {}\n fun g(vararg x: Int) {} }", &[]),
    ]);
}

/// A function of a body is no member of the class around that body.
#[test]
fn a_local_infix_function_is_no_member() {
    infix_reports(&[
        ("class C { init { «infix» fun f(x: Int) {} } }", &["f"]),
        ("class C { fun g() { «infix» fun f(x: Int) {} } }", &["f"]),
        ("class C { fun g() { infix fun Int.f(x: Int) {} } }", &[]),
        (
            "class C { constructor() { «infix» fun f(x: Int) {} } }",
            &["f"],
        ),
        (
            "class C { val p: Int get() { «infix» fun f(x: Int) {}; return 1 } }",
            &["f"],
        ),
        (
            "class C { val p = run { «infix» fun f(x: Int) {} } }",
            &["f"],
        ),
        // The class a body declares has members of its own.
        ("fun g() { class C { infix fun f(x: Int) {} } }", &[]),
        ("fun g() { object { infix fun f(x: Int) {} } }", &[]),
    ]);
}

/// The report stands at the modifier, wherever it is in the list, and names
/// the function without its backticks.
#[test]
fn an_infix_report_names_the_function_at_the_modifier() {
    infix_reports(&[
        ("public «infix» fun f(x: Int) {}", &["f"]),
        ("«infix» public fun f(x: Int) {}", &["f"]),
        ("@Tag(infix) «infix» fun f(x: Int) {}", &["f"]),
        ("«infix» fun `a b`(x: Int) {}", &["a b"]),
        (
            "«infix» fun f(x: Int) {}\n«infix» fun g(x: Int) {}",
            &["f", "g"],
        ),
    ]);
}

/// An unfinished declaration has neither a name nor a parameter to judge.
#[test]
fn an_unfinished_infix_function_has_no_report() {
    let fixture = Fixture::new(|| Box::new(KotlinInfixModifierCheck)).malformed();
    for source in ["infix fun", "infix fun f", "infix fun (x: Int) {}", "infix"] {
        fixture.silent(source);
    }
    fixture.reports(
        "«infix» fun f(",
        &[(DiagnosticKind::KInapplicableInfixModifier, &["f"])],
    );
}
