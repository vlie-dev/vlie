// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a sealed class or interface can be extended.

use vlie_analysis_inheritance_kotlin::semantic::inheritance::{
    KotlinSealedSupertypeInLocalClassCheck as LocalCheck, KotlinSupertypeListCheck as ListCheck,
};
use vlie_diagnostics::DiagnosticKind::{
    self, KSealedInheritorInDifferentModule as OtherModule,
    KSealedInheritorInDifferentPackage as OtherPackage, KSealedSupertypeInLocalClass as Local,
};

use crate::case::{Case, kotlin};

fn with_sealed(source: &str) -> Case {
    kotlin(source).and_kotlin(
        "sealed class S
         sealed interface SI
         sealed interface Gen<T>
         open class Open
         class Arg",
    )
}

#[track_caller]
fn local(source: &str, sealed: &str, name: &str) {
    with_sealed(source).reports(LocalCheck, [(Local, &[sealed, name][..])]);
}

#[test]
fn a_local_class_or_object_cannot_extend_a_sealed_type() {
    local("fun f() { class L : «S»() }", "S", "L");
    local("fun f() { class L : «SI» }", "SI", "L");
    local("fun f() { interface L : «SI» }", "SI", "L");
    local("val v = { class L : «S»() }", "S", "L");
    local("class C { init { class L : «S»() } }", "S", "L");
    local("class C { constructor() { class L : «S»() } }", "S", "L");
    local(
        "class C { val v: Int get() { class L : «S»(); return 1 } }",
        "S",
        "L",
    );
    local("fun f() { class L { inner class M : «S»() } }", "S", "M");
}

#[test]
fn an_anonymous_object_cannot_extend_a_sealed_type() {
    local("val v = object : «S»() {}", "S", "object");
    local("fun f() = object : «SI» {}", "SI", "object");
}

#[test]
fn the_sealed_type_is_named_without_its_arguments() {
    local("fun f() { class L : «Gen<Arg>» }", "Gen", "L");
}

#[test]
fn only_the_first_sealed_supertype_is_reported() {
    local("fun f() { class L : «S»(), SI }", "S", "L");
    local("fun f() { class L : Open(), «SI», Gen<Arg> }", "SI", "L");
}

#[test]
fn a_java_sealed_type_is_sealed_for_a_local_class() {
    kotlin("fun f() { class L : «J» }")
        .and_java("public sealed interface J permits K {}")
        .reports(LocalCheck, [(Local, &["J", "L"][..])]);
}

#[test]
fn a_nullable_sealed_type_is_still_sealed() {
    local("fun f() { class L : «SI?» }", "SI", "L");
}

#[test]
fn a_local_class_is_not_the_sealed_one_of_its_name() {
    for source in [
        "fun f() { open class S; class L : S() }",
        "fun f() { interface SI; object : SI {} }",
        "val v = { open class S; class L : S() }",
        "class C { init { open class S; class L : S() } }",
        "class C { val v: Int get() { open class S; class L : S(); return 1 } }",
        "fun f() { open class S; fun g() { class L : S() } }",
        // A class of the same name that the superclass of the body has.
        "open class B { open class S }
         fun f() { class K : B() { inner class L : S() } }",
    ] {
        with_sealed(source).is_clean(LocalCheck);
    }
}

#[test]
fn a_local_class_hides_the_sealed_one_only_where_it_is_in_scope() {
    local("fun f() { class L : «S»(); open class S }", "S", "L");
    local(
        "fun f() { if (true) { open class S }; class L : «S»() }",
        "S",
        "L",
    );
    local(
        "fun f() { when (1) { 1 -> { open class S }; else -> { class L : «S»() } } }",
        "S",
        "L",
    );
    local(
        "fun f() { open class S }\nfun g() { class L : «S»() }",
        "S",
        "L",
    );
}

#[test]
fn a_class_outside_of_code_can_extend_it() {
    for source in [
        "class L : S()",
        "object L : SI",
        "class C { class L : S(); object M : SI; companion object : SI }",
        "sealed class L : S()",
    ] {
        with_sealed(source).is_clean(LocalCheck);
    }
}

#[test]
fn a_local_class_of_another_supertype_is_legal() {
    for source in [
        "fun f() { class L }",
        "fun f() { class L : Open() }",
        "fun f() { class L : Missing() }",
        "fun f() { class L : (Int) -> Int { override fun invoke(i: Int) = i } }",
        "fun f() { class L : () }",
        "val v = object {}",
    ] {
        with_sealed(source).is_clean(LocalCheck);
    }
}

/// The supertype list of `source` in package `p`, where `q.S` and `q.SI` are
/// sealed.
fn in_package_p(source: &str) -> Case {
    kotlin(&format!("package p\nimport q.*\n{source}")).and_kotlin(
        "package q
         sealed class S
         sealed interface SI
         sealed interface Gen<T>
         open class Open
         class Arg",
    )
}

#[test]
fn an_inheritor_is_declared_in_the_package_of_the_sealed_type() {
    let expect = |source: &str, args: [&str; 3]| {
        in_package_p(source).reports(ListCheck, [(OtherPackage, &args[..])]);
    };
    expect("class A : «S»()", ["A", "q", "S"]);
    expect("interface A : «SI»", ["A", "q", "SI"]);
    expect("object A : «SI»", ["A", "q", "SI"]);
    expect("class A : «Gen<Arg>»", ["A", "q", "Gen"]);
    expect(
        "class C { companion object : «SI» }",
        ["Companion", "q", "SI"],
    );
    in_package_p("class A : Open()").is_clean(ListCheck);
}

#[test]
fn the_default_package_is_a_package_of_its_own() {
    kotlin("class A : «q.r.S»()")
        .and_kotlin("package q.r\nsealed class S")
        .reports(ListCheck, [(OtherPackage, &["A", "q.r", "S"][..])]);
    kotlin("import q.Sub\nclass A : S()")
        .and_kotlin("sealed class S")
        .is_clean(ListCheck);
    kotlin("package q.r\nclass A : S()")
        .and_kotlin("package q.r\nsealed class S")
        .is_clean(ListCheck);
}

#[test]
fn a_local_inheritor_is_left_to_the_local_rule() {
    // kotlinc checks neither the package nor the module of a local class.
    for source in ["fun f() { class L : S() }", "val v = object : S() {}"] {
        in_package_p(source).is_clean(ListCheck);
        in_package_p(source)
            .in_modules(&[Some("a"), Some("b")])
            .is_clean(ListCheck);
    }
}

#[test]
fn an_inheritor_of_a_java_sealed_type_is_another_rule() {
    // kotlinc reports CLASS_INHERITS_JAVA_SEALED_CLASS for these.
    kotlin("package p\nclass A : q.J")
        .and_java("package q; public sealed interface J permits K {}")
        .in_modules(&[Some("a"), Some("b")])
        .is_clean(ListCheck);
}

#[test]
fn an_inheritor_is_declared_in_the_module_of_the_sealed_type() {
    let modules = |own, declaring| {
        kotlin("class A : «S»()")
            .and_kotlin("sealed class S")
            .in_modules(&[own, declaring])
    };
    modules(Some("app"), Some("lib")).reports(ListCheck, [(OtherModule, &["A", "lib", "S"][..])]);
    let unmarked = |own, declaring| {
        kotlin("class A : S()")
            .and_kotlin("sealed class S")
            .in_modules(&[own, declaring])
    };
    unmarked(Some("app"), Some("app")).is_clean(ListCheck);
    // A module that isn't known for both sides proves nothing.
    unmarked(Some("app"), None).is_clean(ListCheck);
    unmarked(None, Some("lib")).is_clean(ListCheck);
}

#[test]
fn another_module_and_another_package_are_two_errors() {
    let expected: [(DiagnosticKind, &[&str]); 2] = [
        (OtherPackage, &["A", "q", "S"]),
        (OtherModule, &["A", "lib", "S"]),
    ];
    in_package_p("class A : ««S»»()")
        .in_modules(&[Some("app"), Some("lib")])
        .reports(ListCheck, expected);
}

#[test]
fn an_expect_class_is_extended_from_the_modules_that_implement_it() {
    kotlin("class A : S()")
        .and_kotlin("expect sealed class S()")
        .in_modules(&[Some("jvm"), Some("common")])
        .is_clean(ListCheck);
}
