// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin type nodes, and each language's view of the other's types.

use vlie_common::{KotlinVersion, TargetVersions};

use super::{Case, imported, kotlin_case, written};
use crate::refactor::types::{Slot, Unrepresentable};

#[test]
fn kotlin_writes_nullability_projections_and_function_types() {
    for (result, expected) in [
        ("String", "String"),
        ("String?", "String?"),
        ("Nothing", "Nothing"),
        ("Unit", "Unit"),
        ("Array<out String?>", "Array<out String?>"),
        ("Array<in Int>?", "Array<in Int>?"),
        ("Array<*>", "Array<*>"),
        ("(Int) -> String", "(Int) -> String"),
        ("((Int) -> String)?", "((Int) -> String)?"),
        ("String.(Int) -> Unit", "String.(Int) -> Unit"),
        ("suspend (Int) -> Int", "suspend (Int) -> Int"),
        ("(suspend () -> Unit)?", "(suspend () -> Unit)?"),
    ] {
        let case = kotlin_case(result, "");
        assert_eq!(case.write(Slot::Local), written(expected), "{result}");
    }
}

#[test]
fn kotlin_qualifies_a_shadowed_name_and_imports_a_free_one() {
    let case = kotlin_case("lib.Box<String>", "");
    assert_eq!(case.write(Slot::Other), imported("Box<String>", "lib.Box"));

    let case = kotlin_case("lib.Box<String>", "class Box");
    assert_eq!(case.write(Slot::Other), written("lib.Box<String>"));

    let case = kotlin_case("lib.Box<String>", "import other.Box");
    assert_eq!(case.write(Slot::Other), written("lib.Box<String>"));

    let case = kotlin_case("String", "class String");
    assert_eq!(case.write(Slot::Other), written("kotlin.String"));
}

#[test]
fn kotlin_platform_types_are_nullable() {
    let java = "package lib; public class J { public static String get() { return null; } }";
    let main = "package p\nfun f() { /*^*/ val x = /*<*/lib.J.get()/*>*/ }";
    let case = Case::kotlin(&[java], &[], main);
    assert_eq!(case.write(Slot::Other), written("String?"));
}

#[test]
fn kotlin_writes_a_java_type_as_kotlin_reads_it() {
    let java = "package lib; public class J { public java.util.List<Integer> list; public int n; public int[] ns; }";
    for (field, expected) in [
        ("list", "MutableList<Int?>?"),
        ("n", "Int"),
        ("ns", "IntArray?"),
    ] {
        let main = format!("package p\nfun f(j: lib.J) {{ /*^*/ val x = /*<*/j.{field}/*>*/ }}");
        let case = Case::kotlin(&[java], &[], &main);
        assert_eq!(case.write(Slot::Other), written(expected), "{field}");
    }
}

#[test]
fn kotlin_type_variables_and_definitely_non_null_types() {
    let case = Case::kotlin(
        &[],
        &[],
        "package p\nfun <T> f(t: T) { /*^*/ val x = /*<*/t/*>*/ }",
    );
    assert_eq!(case.write(Slot::Other), written("T"));

    let case = Case::kotlin(
        &[],
        &[],
        "package p\nfun <T> f(t: T & Any) { /*^*/ val x = /*<*/t/*>*/ }",
    );
    assert_eq!(case.write(Slot::Other), written("T & Any"));
    let mut case = case;
    case.set_target(TargetVersions {
        kotlin: KotlinVersion::new(1, 6),
        ..Default::default()
    });
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::Intersection));

    let case = Case::kotlin(
        &[],
        &[],
        "package p\nfun <T> f(t: T) { val x = /*<*/t/*>*/ }\nfun g() { /*^*/ }",
    );
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::OutOfScope));
}

#[test]
fn kotlin_refuses_types_that_only_inference_denotes() {
    let case = Case::kotlin(
        &[],
        &[],
        "package p\nfun f() { /*^*/ val x = /*<*/object {}/*>*/ }",
    );
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::Anonymous));

    let case = Case::kotlin(
        &[],
        &[],
        "package p\ninterface A\ninterface B\nclass X : A, B\nclass Y : A, B\nfun <T> pick(a: T, b: T): T = a\nfun f() { /*^*/ val x = /*<*/pick(X(), Y())/*>*/ }",
    );
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::Intersection));
}

#[test]
fn kotlin_member_aliases_shadow_builtin_names() {
    for body in [
        "class C { typealias String = Int\n fun f() { /*^*/ val x = /*<*/get()/*>*/ } }",
        "open class B { typealias String = Int }\nclass C : B() { fun f() { /*^*/ val x = /*<*/get()/*>*/ } }",
        "class C { companion object { class String }\n fun f() { /*^*/ val x = /*<*/get()/*>*/ } }",
    ] {
        let library = "package lib\nfun get(): String = TODO()";
        let main = format!("package p\nimport lib.get\n{body}");
        let case = Case::kotlin(&[], &[library], &main);
        assert_eq!(case.write(Slot::Other), written("kotlin.String"), "{body}");
    }
}
