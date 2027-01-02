// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The shape of a delegated property's declaration, and a `@delegate:`
//! annotation on a property that has no delegate.

use vlie_analysis_declarations_kotlin::semantic::delegation::{
    KotlinDelegateAnnotationTargetCheck, KotlinDelegatedPropertyDeclarationCheck,
};
use vlie_diagnostics::DiagnosticKind;
use vlie_diagnostics::DiagnosticKind::{
    KAbstractDelegatedProperty as Abstract, KAccessorForDelegatedProperty as Accessor,
    KConstDelegatedProperty as Const, KDelegateAnnotationTargetHasNoDelegate as NoDelegate,
    KDelegatedPropertyInInterface as InInterface, KExpectedDelegatedProperty as Expect,
    KUnnamedDelegatedProperty as Unnamed, KVolatileDelegatedProperty as Volatile,
};

use crate::marked::{Expected, Fixture};

/// A delegate, and annotations by one name and by another.
const CELL: &str = "package lib
object Cell
annotation class Tag
annotation class Label(val text: String)\n";

/// The two annotations the standard library calls `Volatile`.
const JVM_VOLATILE: &str = "package kotlin.jvm\nannotation class Volatile\n";
const COMMON_VOLATILE: &str = "package kotlin.concurrent\nannotation class Volatile\n";

fn shape() -> Fixture {
    Fixture::new(|| Box::new(KotlinDelegatedPropertyDeclarationCheck))
        .with("Cell.kt", CELL)
        .with("Volatile.kt", JVM_VOLATILE)
        .with("Concurrent.kt", COMMON_VOLATILE)
}

/// Assert that each source, which imports `lib.*`, gives the reports of
/// `cases` at its marks. Each names the property `x`.
#[track_caller]
fn shapes(cases: &[(&str, &[DiagnosticKind])]) {
    for (source, kinds) in cases {
        let expected: Vec<Expected<'_>> = kinds
            .iter()
            .map(|&kind| (kind, if kind == Unnamed { &[][..] } else { &["x"] }))
            .collect();
        shape().reports(&format!("import lib.*\n{source}"), &expected);
    }
}

#[test]
fn a_plain_delegated_property_has_no_report() {
    shapes(&[
        ("val x by Cell", &[]),
        ("var x: Int by Cell", &[]),
        ("class C { val x by Cell\n private var y by Cell }", &[]),
        ("fun f() { val x by Cell }", &[]),
        ("val x = { val y by Cell }", &[]),
        ("val Int.x by Cell", &[]),
        // The same shapes without a delegate are other checks' matter.
        ("interface I { val x: Int }", &[]),
        ("abstract class C { abstract val x: Int }", &[]),
        ("const val x = 1", &[]),
        ("val x: Int get() = 1", &[]),
        ("expect val x: Int", &[]),
        ("@Volatile var x = 1", &[]),
        ("fun f() { val _ = 1 }", &[]),
    ]);
}

/// Every facet stands at the delegate.
#[test]
fn a_delegate_in_an_interface_is_reported() {
    shapes(&[
        ("interface I { val x «by Cell» }", &[InInterface]),
        (
            "fun interface I { val x «by Cell»\n fun f() }",
            &[InInterface],
        ),
        (
            "class C { interface I { val x «by Cell» } }",
            &[InInterface],
        ),
        ("interface I { class C { val x by Cell } }", &[]),
        ("interface I { object O { val x by Cell } }", &[]),
        ("interface I { companion object { val x by Cell } }", &[]),
        ("interface I { fun f() { val x by Cell } }", &[]),
        ("interface I { fun f() = { val x by Cell } }", &[]),
        ("interface I { fun f() = object { val x by Cell } }", &[]),
        ("abstract class C { val x by Cell }", &[]),
        ("enum class E { A; val x by Cell }", &[]),
    ]);
}

#[test]
fn an_abstract_a_constant_and_an_expected_property_take_no_delegate() {
    shapes(&[
        ("abstract class C { abstract val x «by Cell» }", &[Abstract]),
        ("abstract class C { open val x by Cell }", &[]),
        ("const val x «by Cell»", &[Const]),
        ("object O { const val x «by Cell» }", &[Const]),
        ("fun f() { const val x «by Cell» }", &[Const]),
        ("expect val x: Int «by Cell»", &[Expect]),
        ("expect class C { val x: Int «by Cell» }", &[Expect]),
        (
            "expect class C { object O { val x: Int «by Cell» } }",
            &[Expect],
        ),
        ("expect class C { fun f() { val x by Cell } }", &[]),
        ("expect class C\nval x by Cell", &[]),
        ("actual val x by Cell", &[]),
    ]);
}

/// An accessor with a body replaces what the delegate does. One that only
/// carries a modifier or an annotation doesn't.
#[test]
fn an_accessor_with_a_body_conflicts_with_the_delegate() {
    shapes(&[
        ("val x: Int «by Cell»\n  get() = 1", &[Accessor]),
        ("val x: Int «by Cell»\n  get() { return 1 }", &[Accessor]),
        ("var x: Int «by Cell»\n  set(v) { }", &[Accessor]),
        (
            "var x: Int «by Cell»\n  get() = 1\n  set(v) { }",
            &[Accessor],
        ),
        ("var x: Int by Cell\n  private set", &[]),
        ("val x: Int by Cell\n  get", &[]),
        ("val x: Int by Cell\n  @Tag get", &[]),
        ("var x: Int «by Cell»\n  get\n  set(v) { }", &[Accessor]),
    ]);
}

/// `_` names nothing in a body or a script. Anywhere else it is a name, which
/// kotlinc rejects for another reason.
#[test]
fn an_unnamed_property_needs_a_body_around_it() {
    shapes(&[
        ("fun f() { val _ «by Cell» }", &[Unnamed]),
        ("val f = { val _ «by Cell» }", &[Unnamed]),
        ("class C { init { val _ «by Cell» } }", &[Unnamed]),
        ("class C { fun f() { val _ «by Cell» } }", &[Unnamed]),
        ("fun f() { val __ by Cell }", &[]),
        ("fun f() { val `_` by Cell }", &[]),
        ("val _ by Cell", &[]),
        ("class C { val _ by Cell }", &[]),
        ("fun f() { class C { val _ by Cell } }", &[]),
        ("fun f() { object { val _ by Cell } }", &[]),
    ]);
    shape()
        .script()
        .reports("import lib.*\nval _ «by Cell»", &[(Unnamed, &[])]);
    shape()
        .script()
        .silent("import lib.*\nval x by Cell\nclass C { val _ by Cell }");
}

/// kotlinc forbids the delegate of a `when` subject itself, which the syntax
/// analysis reports, and says nothing about the missing name.
#[test]
fn the_subject_of_a_when_is_no_unnamed_property() {
    shapes(&[
        ("fun f() = when (val _ by Cell) { else -> 1 }", &[]),
        ("fun f() = when (val x by Cell) { else -> 1 }", &[]),
        (
            "fun f() = when (1) { else -> { val _ «by Cell» } }",
            &[Unnamed],
        ),
    ]);
    shape()
        .script()
        .silent("import lib.*\nwhen (val _ by Cell) { else -> 1 }");
}

/// A destructuring declaration has no single name to report.
#[test]
fn a_destructuring_declaration_is_left_to_its_own_check() {
    shape()
        .malformed()
        .silent("import lib.*\nfun f() { val (a, b) by Cell }");
}

/// Each condition has its own report, so a second one is never hidden.
#[test]
fn every_facet_of_one_property_is_reported() {
    shapes(&[
        (
            "interface I { abstract val x: Int ««by Cell»» }",
            &[InInterface, Abstract],
        ),
        (
            "interface I { abstract val x: Int «««by Cell»»»\n  get() = 1 }",
            &[InInterface, Abstract, Accessor],
        ),
        (
            "interface I { abstract const val x: Int ««««by Cell»»»»\n  get() = 1 }",
            &[InInterface, Abstract, Accessor, Const],
        ),
        (
            "expect interface I { abstract const val x: Int «««««by Cell»»»»»\n  get() = 1 }",
            &[InInterface, Abstract, Expect, Accessor, Const],
        ),
        (
            "interface I { «@Volatile» abstract val x: Int ««by Cell»» }",
            &[Volatile, InInterface, Abstract],
        ),
    ]);
    shape().reports(
        "import lib.*\nfun f() { const val _ ««by Cell»» }",
        &[(Const, &["_"]), (Unnamed, &[])],
    );
}

/// The report of `@Volatile` stands at the annotation: the whole of `@A`, or
/// the one entry of a `@[A B]` group.
#[test]
fn a_volatile_delegate_is_reported_at_the_annotation() {
    shapes(&[
        ("«@Volatile» var x by Cell", &[Volatile]),
        ("class C { «@Volatile» var x by Cell }", &[Volatile]),
        ("«@kotlin.jvm.Volatile» var x by Cell", &[Volatile]),
        ("«@kotlin.concurrent.Volatile» var x by Cell", &[Volatile]),
        ("@[«Volatile» Tag] var x by Cell", &[Volatile]),
        ("@[Tag «Volatile»] var x by Cell", &[Volatile]),
        ("@Tag «@Volatile» private var x by Cell", &[Volatile]),
        ("@Tag var x by Cell", &[]),
        ("@Gone var x by Cell", &[]),
        ("fun f() { «@Volatile» var x by Cell }", &[Volatile]),
    ]);
}

/// The annotation is what its name resolves to, by alias or not.
#[test]
fn the_volatile_annotation_is_recognized_by_its_declaration() {
    for (source, expected) in [
        (
            "import kotlin.jvm.Volatile as Shared\n«@Shared» var x by lib.Cell",
            &[(Volatile, &["x"][..])][..],
        ),
        (
            "typealias Shared = Volatile\n«@Shared» var x by lib.Cell",
            &[(Volatile, &["x"])],
        ),
        // A class of the same name is another annotation.
        (
            "annotation class Volatile\n@Volatile var x by lib.Cell",
            &[],
        ),
        (
            "class C { annotation class Volatile\n @Volatile var x by lib.Cell }",
            &[],
        ),
        (
            "annotation class Volatile\n«@kotlin.jvm.Volatile» var x by lib.Cell",
            &[(Volatile, &["x"])],
        ),
    ] {
        shape().reports(source, expected);
    }
    Fixture::new(|| Box::new(KotlinDelegatedPropertyDeclarationCheck))
        .with(
            "Nested.kt",
            "package kotlin.jvm\nclass Outer { annotation class Volatile }",
        )
        .silent("@kotlin.jvm.Outer.Volatile var x by Any()");
}

/// `@Volatile` marks a field, which a delegate takes the place of. kotlinc
/// rejects it on an accessor or the property alone for another reason.
#[test]
fn the_use_site_target_decides_whether_a_field_is_marked() {
    shapes(&[
        ("«@field:Volatile» var x by Cell", &[Volatile]),
        ("«@delegate:Volatile» var x by Cell", &[Volatile]),
        ("«@delegate : Volatile» var x by Cell", &[Volatile]),
        ("@delegate:[Tag «Volatile»] var x by Cell", &[Volatile]),
        ("@get:Volatile var x by Cell", &[]),
        ("@set:Volatile var x by Cell", &[]),
        ("@property:Volatile var x by Cell", &[]),
        ("@get:[Volatile Tag] «@Volatile» var x by Cell", &[Volatile]),
    ]);
}

/// Assert that each source reports each marked annotation, with the name of
/// the property it is on.
#[track_caller]
fn no_delegate(cases: &[(&str, &[&str])]) {
    let fixture =
        Fixture::new(|| Box::new(KotlinDelegateAnnotationTargetCheck)).with("Cell.kt", CELL);
    for (source, names) in cases {
        let args: Vec<[&str; 1]> = names.iter().map(|name| [*name]).collect();
        let expected: Vec<Expected<'_>> = args.iter().map(|args| (NoDelegate, &args[..])).collect();
        fixture.reports(&format!("import lib.*\n{source}"), &expected);
    }
}

#[test]
fn a_delegate_target_needs_a_delegate() {
    no_delegate(&[
        ("«@delegate:Tag» val x = 1", &["x"]),
        ("@delegate:Tag val x by Cell", &[]),
        ("class C { «@delegate:Tag» var x = 1 }", &["x"]),
        ("class C { «@delegate:Tag» val x get() = 1 }", &["x"]),
        ("val o = object { «@delegate:Tag» val x = 1 }", &["x"]),
        ("fun f() = object { «@delegate:Tag» val x = 1 }", &["x"]),
        ("interface I { «@delegate:Tag» val x: Int }", &["x"]),
        ("«@delegate:Tag» val `a b` = 1", &["a b"]),
        ("«@delegate:lib.Tag» val x = 1", &["x"]),
        ("«@delegate:Label(\"a\")» val x = 1", &["x"]),
    ]);
}

#[test]
fn only_the_delegate_target_asks_for_a_delegate() {
    no_delegate(&[
        ("@Tag val x = 1", &[]),
        ("@field:Tag val x = 1", &[]),
        ("@get:Tag val x = 1", &[]),
        ("@property:Tag val x = 1", &[]),
        // A space on either side of the colon changes nothing.
        ("«@delegate :Tag» val x = 1", &["x"]),
        ("«@delegate: Tag» val x = 1", &["x"]),
        ("«@`delegate`:Tag» val x = 1", &["x"]),
        ("@Label(\"delegate:\") val x = 1", &[]),
        ("@lib.Tag val x = 1", &[]),
    ]);
}

/// A group is reported once for each annotation in it.
#[test]
fn each_annotation_of_a_delegate_group_is_reported() {
    no_delegate(&[
        ("@delegate:[«Tag» «Label(\"a\")»] val x = 1", &["x", "x"]),
        ("@delegate:[«Tag» Gone] val x = 1", &["x"]),
        (
            "«@delegate:Tag» «@delegate:Label(\"a\")» val x = 1",
            &["x", "x"],
        ),
        ("@[Tag Label(\"a\")] val x = 1", &[]),
    ]);
}

/// A constructor's `val` or `var` declares a property, a plain parameter none.
#[test]
fn a_constructor_property_is_a_property() {
    no_delegate(&[
        ("class C(«@delegate:Tag» val x: Int)", &["x"]),
        ("class C(«@delegate:Tag» var x: Int)", &["x"]),
        ("class C(@delegate:Tag x: Int)", &[]),
        ("class C(@Tag val x: Int)", &[]),
        ("fun f() { class C(«@delegate:Tag» val x: Int) }", &["x"]),
        ("fun f(@delegate:Tag x: Int) {}", &[]),
    ]);
}

/// kotlinc checks a local variable's annotations by another rule, and an
/// unresolved annotation only for its name.
#[test]
fn a_local_or_an_unresolved_annotation_is_not_reported() {
    no_delegate(&[
        ("fun f() { @delegate:Tag val x = 1 }", &[]),
        ("val f = { @delegate:Tag val x = 1 }", &[]),
        (
            "fun f() = when (@delegate:Tag val x = 1) { else -> x }",
            &[],
        ),
        ("@delegate:Gone val x = 1", &[]),
        ("@delegate:gone.Tag val x = 1", &[]),
        ("@delegate:Tag fun f() {}", &[]),
    ]);
}

#[test]
fn an_unfinished_annotation_or_property_has_no_report() {
    let fixture = Fixture::new(|| Box::new(KotlinDelegateAnnotationTargetCheck))
        .with("Cell.kt", CELL)
        .malformed();
    for source in [
        "import lib.*\n@delegate: val x = 1",
        "import lib.*\n@delegate val x = 1",
        "import lib.*\n@delegate:Tag val",
        "import lib.*\n@ val x = 1",
        "import lib.*\n@delegate:[] val x = 1",
        "import lib.*\nclass C { @delegate:Tag val (a, b) = 1 }",
    ] {
        fixture.silent(source);
    }
}
