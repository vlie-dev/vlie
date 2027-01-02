// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for `value` and legacy `inline` class checks.

use vlie_diagnostics::DiagnosticKind as D;

use super::{assert_args, assert_ranges, assert_script_ranges};

#[test]
fn local_value_class_covers_executable_scopes_for_value_and_inline() {
    for (source, expected) in [
        (
            "fun f() { value class LocalV(val x: Int) }",
            &[("LocalV", &["LocalV"][..])][..],
        ),
        (
            "fun f() { inline class LocalI(val x: Int) }",
            &[("LocalI", &["LocalI"][..])],
        ),
        (
            "val x = run { @JvmInline value class InLambda(val x: Int) }",
            &[("InLambda", &["InLambda"][..])],
        ),
        (
            "class C { init { value class InInit(val x: Int) } }",
            &[("InInit", &["InInit"][..])],
        ),
        (
            "val p: Int get() { value class InGetter(val x: Int); return 1 }",
            &[("InGetter", &["InGetter"][..])],
        ),
        (
            "fun f() { class Outer { value class DeepLocal(val x: Int) } }",
            &[("DeepLocal", &["DeepLocal"][..])],
        ),
        // Legal non-local scopes.
        ("@JvmInline value class TopLevel(val x: Int)", &[]),
        ("inline class LegacyTopLevel(val x: Int)", &[]),
        ("class Outer { value class Nested(val x: Int) }", &[]),
        ("interface Outer { value class Nested(val x: Int) }", &[]),
        ("object Outer { value class Nested(val x: Int) }", &[]),
        (
            "class Outer { companion object { value class Nested(val x: Int) } }",
            &[],
        ),
        // Exclusions: not plain value classes.
        ("fun f() { value interface VI }", &[]),
        ("fun f() { inline enum class IE { A } }", &[]),
        ("fun f() { inline annotation class IA }", &[]),
    ] {
        assert_args(source, D::KLocalValueClass, expected);
    }
}

#[test]
fn value_class_invalid_parameters_checks_count_mutability_vararg_and_open() {
    for (source, expected) in [
        ("value class NoCtor", &["NoCtor"][..]),
        ("value class NoCtorBody {}", &["NoCtorBody"]),
        ("value class Empty()", &["Empty"]),
        ("value class Two(val a: Int, val b: Int)", &["Two"]),
        ("value class NonProp(x: Int)", &["NonProp"]),
        ("value class Mutable(var x: Int)", &["Mutable"]),
        ("value class Vararg(vararg val xs: Int)", &["Vararg"]),
        ("value class OpenProp(open val x: Int)", &["OpenProp"]),
        ("inline class LegacyNoCtor {}", &["LegacyNoCtor"]),
        ("inline class LegacyEmpty()", &["LegacyEmpty"]),
        ("inline class LegacyNonProp(x: Int)", &["LegacyNonProp"]),
        ("inline class LegacyVar(var x: Int)", &["LegacyVar"]),
        (
            "inline class LegacyVararg(vararg val x: Int)",
            &["LegacyVararg"],
        ),
        ("inline class LegacyOpen(open val x: Int)", &["LegacyOpen"]),
        // Valid forms.
        ("value class Good(val x: Int)", &[]),
        (
            "@JvmInline value class Annotated(private val x: String)",
            &[],
        ),
        ("value class Defaulted(val x: Int = 0)", &[]),
        ("value class FinalVal(final val x: Int)", &[]),
        (
            "interface I { val x: Int }\nvalue class Overriding(override val x: Int) : I",
            &[],
        ),
        ("inline class LegacyGood(val x: Int)", &[]),
        // Exclusions: interface, enum, annotation, and plain class.
        ("value interface NotAClass", &[]),
        ("inline enum class NotAValue { A }", &[]),
        ("inline annotation class NotAValue", &[]),
        ("class Plain(var x: Int, y: String)", &[]),
    ] {
        assert_ranges(source, D::KValueClassInvalidParameters, expected);
    }
}

#[test]
fn value_class_not_final_rejects_open_and_abstract_on_value_and_inline() {
    for (source, expected) in [
        ("open value class V(val x: Int)", &["open"][..]),
        ("abstract value class V(val x: Int)", &["abstract"]),
        ("open inline class I(val x: Int)", &["open"]),
        ("abstract inline class I(val x: Int)", &["abstract"]),
        ("final value class V(val x: Int)", &[]),
        ("value class V(val x: Int)", &[]),
        ("open class Plain(val x: Int)", &[]),
        ("abstract class AbstractPlain(val x: Int)", &[]),
        ("open value interface VI", &[]),
        ("abstract inline enum class E { A }", &[]),
    ] {
        assert_ranges(source, D::KValueClassNotFinal, expected);
    }
}

#[test]
fn inner_value_class_rejects_inner_on_value_and_inline_only() {
    for (source, expected) in [
        (
            "class Outer { inner value class V(val x: Int) }",
            &["inner"][..],
        ),
        (
            "class Outer { inner inline class I(val x: Int) }",
            &["inner"],
        ),
        (
            "class Outer { value inner class V(val x: Int) }",
            &["inner"],
        ),
        ("class Outer { value class Nested(val x: Int) }", &[]),
        ("class Outer { inner class Plain(val x: Int) }", &[]),
        ("class Outer { inner value interface VI }", &[]),
    ] {
        assert_ranges(source, D::KInnerValueClass, expected);
    }
}

#[test]
fn value_class_invalid_member_distinguishes_backing_fields_delegates_and_computed_props() {
    for (source, expected) in [
        (
            "value class V(val x: Int) { val field = 1 }",
            &[("field", &["'field'"][..])][..],
        ),
        (
            "inline class I(val x: Int) { var mutable = 2 }",
            &[("mutable", &["'mutable'"][..])],
        ),
        (
            "value class V(val x: Int) { val a = 1; val b: String = \"s\" }",
            &[("a", &["'a'"][..]), ("b", &["'b'"][..])],
        ),
        // Computed properties (getter only, no direct `=`), init blocks, methods,
        // and companion object properties are valid.
        (
            "value class V(val x: Int) {\n\
                val doubled: Int get() = x * 2\n\
                val block: Int get() { return x + 1 }\n\
                init { require(x >= 0) }\n\
                fun inc() = V(x + 1)\n\
                companion object { val ZERO = V(0); val lazyVal by lazy { V(1) } }\n\
             }",
            &[],
        ),
        ("value class V(val x: Int)", &[]),
        ("class Plain(val x: Int) { val field = 1 }", &[]),
    ] {
        assert_args(source, D::KValueClassBackingField, expected);
    }

    for (source, expected) in [
        (
            "value class V(val x: Int) { val d by lazy { x } }",
            &[("d", &["'d'"][..])][..],
        ),
        (
            "inline class I(val x: Int) { val d by lazy { x } }",
            &[("d", &["'d'"][..])],
        ),
        (
            "value class V(val x: Int) { val a by d1; val b by d2 }",
            &[("a", &["'a'"][..]), ("b", &["'b'"][..])],
        ),
        ("value class V(val x: Int) { val field = 1 }", &[]),
        ("class Plain(val x: Int) { val d by lazy { x } }", &[]),
    ] {
        assert_args(source, D::KValueClassDelegatedProperty, expected);
    }
}

#[test]
fn value_class_checks_apply_in_kotlin_scripts() {
    assert_script_ranges(
        "fun f() { value class Local(val x: Int) }",
        D::KLocalValueClass,
        &["Local"],
    );
    assert_script_ranges(
        "value class Bad(var x: Int)",
        D::KValueClassInvalidParameters,
        &["Bad"],
    );
    assert_script_ranges(
        "open value class Bad(val x: Int)",
        D::KValueClassNotFinal,
        &["open"],
    );
    assert_script_ranges(
        "class Outer { inner value class Bad(val x: Int) }",
        D::KInnerValueClass,
        &["inner"],
    );
    assert_script_ranges(
        "value class Bad(val x: Int) { val y = 1 }",
        D::KValueClassBackingField,
        &["y"],
    );
    assert_script_ranges(
        "value class Bad(val x: Int) { val y by lazy { 1 } }",
        D::KValueClassDelegatedProperty,
        &["y"],
    );
}

#[test]
fn value_class_generic_secondary_ctor_modifier_order_and_control_flow_scopes() {
    // Generic value classes, private primary constructors, secondary constructors, and interfaces are valid.
    for source in [
        "@JvmInline value class Box<T>(val value: T)",
        "@JvmInline value class Secret private constructor(val raw: String) { constructor(n: Int) : this(n.toString()) }",
        "interface Printable\n@JvmInline value class Meter(val v: Int) : Printable, Comparable<Meter>",
    ] {
        assert_ranges(source, D::KValueClassInvalidParameters, &[]);
        assert_ranges(source, D::KValueClassNotFinal, &[]);
        assert_ranges(source, D::KInnerValueClass, &[]);
        assert_ranges(source, D::KLocalValueClass, &[]);
    }

    // Modifier ordering variations for ValueClassNotFinal and ValueClassInvalidParameters.
    assert_ranges(
        "value open class V(val x: Int)",
        D::KValueClassNotFinal,
        &["open"],
    );
    assert_ranges(
        "value abstract class V(val x: Int)",
        D::KValueClassNotFinal,
        &["abstract"],
    );
    assert_ranges(
        "inline abstract class I(val x: Int)",
        D::KValueClassNotFinal,
        &["abstract"],
    );
    assert_ranges(
        "value class PrivateOpen(private open val x: Int)",
        D::KValueClassInvalidParameters,
        &["PrivateOpen"],
    );

    // Property with both initializer and getter still has a backing field.
    assert_args(
        "value class V(val x: Int) { val withField: Int = 1\n get() = field + x }",
        D::KValueClassBackingField,
        &[("withField", &["'withField'"])],
    );

    // Local value classes inside control-flow blocks and anonymous functions.
    for (source, name) in [
        (
            "fun f(c: Boolean) { if (c) { value class InIf(val x: Int) } }",
            "InIf",
        ),
        (
            "fun f() { while (false) { inline class InWhile(val x: Int) } }",
            "InWhile",
        ),
        ("val g = fun() { value class InAnon(val x: Int) }", "InAnon"),
    ] {
        assert_args(source, D::KLocalValueClass, &[(name, &[name])]);
    }
}
