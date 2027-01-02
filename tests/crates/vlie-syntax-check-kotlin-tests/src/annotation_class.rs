// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for `annotation class` member, supertype, and local-scope
//! checks.

use vlie_diagnostics::DiagnosticKind as D;

use super::{assert_args, assert_script_ranges};

#[test]
fn annotation_class_member_reports_each_function_and_property_with_name_arg() {
    for (source, expected) in [
        (
            "annotation class A { fun helper() {} }",
            &[("helper", &["helper"][..])][..],
        ),
        (
            "annotation class A { val x: Int = 1 }",
            &[("x", &["x"][..])],
        ),
        (
            "annotation class A { var y: String = \"\" }",
            &[("y", &["y"][..])],
        ),
        (
            "annotation class A { fun f() {}; val p: Int; fun g() = 1 }",
            &[("f", &["f"][..]), ("p", &["p"][..]), ("g", &["g"][..])],
        ),
        // Primary constructor parameters, nested classes, and companion objects are legal.
        (
            "annotation class A(val name: String, val count: Int = 0)",
            &[],
        ),
        (
            "annotation class A { companion object { const val TAG = \"a\"; fun create() = 1 } }",
            &[],
        ),
        (
            "annotation class A { class Nested { fun f() {}; val x = 1 }; enum class Mode { FAST } }",
            &[],
        ),
        // Regular classes and interfaces are untouched.
        ("class Plain { fun f() {}; val x = 1 }", &[]),
        ("interface Plain { fun f(); val x: Int }", &[]),
    ] {
        assert_args(source, D::KAnnotationClassMember, expected);
    }
}

#[test]
fn annotation_class_supertype_reports_list_span_and_class_name() {
    for (source, expected) in [
        (
            "annotation class Tag : Marker",
            &[(": Marker", &["Tag"][..])][..],
        ),
        (
            "annotation class Tag(val id: Int) : Base(), Marker",
            &[(": Base(), Marker", &["Tag"][..])],
        ),
        ("annotation class Tag : Any()", &[(": Any()", &["Tag"][..])]),
        ("annotation class Tag", &[]),
        ("annotation class Tag(val id: Int) {}", &[]),
        ("class Plain : Base(), Marker", &[]),
        ("interface Plain : Marker", &[]),
    ] {
        assert_args(source, D::KAnnotationClassSupertype, expected);
    }
}

#[test]
fn local_annotation_class_detects_all_executable_scopes_and_nested_local_classes() {
    for (source, expected) in [
        (
            "fun f() { annotation class Local }",
            &[("Local", &["Local"][..])][..],
        ),
        (
            "val x = run { annotation class InLambda }",
            &[("InLambda", &["InLambda"][..])],
        ),
        (
            "class C { init { annotation class InInit } }",
            &[("InInit", &["InInit"][..])],
        ),
        (
            "class C { constructor() { annotation class InCtor } }",
            &[("InCtor", &["InCtor"][..])],
        ),
        (
            "val x: Int get() { annotation class InGetter; return 1 }",
            &[("InGetter", &["InGetter"][..])],
        ),
        (
            "var x: Int = 0\nset(v) { annotation class InSetter }",
            &[("InSetter", &["InSetter"][..])],
        ),
        // An annotation class inside a local class is still inside a KT_BLOCK ancestor.
        (
            "fun f() { class LocalOuter { annotation class DeepLocal } }",
            &[("DeepLocal", &["DeepLocal"][..])],
        ),
        // Top-level and members of non-local classes, interfaces, and objects are allowed.
        ("annotation class TopLevel", &[]),
        ("class Outer { annotation class Member }", &[]),
        ("interface Outer { annotation class Member }", &[]),
        ("object Outer { annotation class Member }", &[]),
        (
            "class Outer { companion object { annotation class Member } }",
            &[],
        ),
        // Non-annotation local classes are untouched.
        ("fun f() { class LocalPlain }", &[]),
    ] {
        assert_args(source, D::KLocalAnnotationClass, expected);
    }
}

#[test]
fn annotation_class_checks_apply_in_kotlin_scripts() {
    assert_script_ranges(
        "annotation class A { fun f() {} }",
        D::KAnnotationClassMember,
        &["f"],
    );
    assert_script_ranges(
        "annotation class A : Marker",
        D::KAnnotationClassSupertype,
        &[": Marker"],
    );
    assert_script_ranges(
        "fun f() { annotation class Local }",
        D::KLocalAnnotationClass,
        &["Local"],
    );
    // Top-level annotation class in a script is directly under KT_SOURCE_FILE, not KT_BLOCK.
    assert_script_ranges("annotation class TopLevel", D::KLocalAnnotationClass, &[]);
}

#[test]
fn annotation_class_nested_control_flow_scopes_and_mixed_body_members() {
    // Mixed body: functions and properties fail, while nested types, typealiases, and companion pass.
    assert_args(
        "annotation class Mixed(val tag: String) {\n\
            class Nested { fun ok() {} }\n\
            interface NestedIface { val ok: Int }\n\
            object NestedObj { val ok = 1 }\n\
            companion object { fun ok() = 1 }\n\
            typealias Alias = Int\n\
            fun badFun() {}\n\
            val badProp: Int = 1\n\
        }",
        D::KAnnotationClassMember,
        &[("badFun", &["badFun"]), ("badProp", &["badProp"])],
    );

    // Generic and delegated supertypes on annotation classes still report the full supertype list.
    assert_args(
        "annotation class Gen : Comparable<Gen>, Marker",
        D::KAnnotationClassSupertype,
        &[(": Comparable<Gen>, Marker", &["Gen"])],
    );

    // Local annotation classes inside control-flow blocks and anonymous functions.
    for (source, name) in [
        (
            "fun f(c: Boolean) { if (c) { annotation class InIf } }",
            "InIf",
        ),
        (
            "fun f(x: Int) { when (x) { else -> { annotation class InWhen } } }",
            "InWhen",
        ),
        (
            "fun f() { try { annotation class InTry } finally { annotation class InFinally } }",
            "InTry",
        ),
        (
            "fun f() { for (i in xs) { annotation class InFor } }",
            "InFor",
        ),
        ("val g = fun() { annotation class InAnon }", "InAnon"),
    ] {
        let diags = super::check_kotlin(source, D::KLocalAnnotationClass);
        assert!(
            diags.iter().any(|d| source[d.range].trim() == name),
            "{source}: {diags:?}"
        );
    }
}
