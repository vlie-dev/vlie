// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for Kotlin functional (`fun interface`) checks.

use vlie_diagnostics::DiagnosticKind as D;

use super::{assert_ranges, assert_script_ranges};

#[test]
fn fun_interface_invalid_members_counts_only_abstract_methods() {
    for (source, expected) in [
        ("fun interface Empty", &["Empty"][..]),
        ("fun interface EmptyBody {}", &["EmptyBody"]),
        (
            "fun interface OnlyConcrete { fun a() {}; fun b() = 1 }",
            &["OnlyConcrete"],
        ),
        (
            "fun interface TwoAbstract { fun a(); fun b() }",
            &["TwoAbstract"],
        ),
        (
            "fun interface ThreeAbstract { fun a(); fun b(); fun c() }",
            &["ThreeAbstract"],
        ),
        // Even with a supertype, declaring 2 abstract methods is always illegal.
        (
            "interface Base\nfun interface TooManyWithSuper : Base { fun a(); fun b() }",
            &["TooManyWithSuper"],
        ),
        // Single abstract method with arbitrary concrete methods and companion is valid.
        (
            "fun interface Valid { fun invoke(x: Int): Int; fun helper() = 1; fun block() {}; companion object { fun factory() = 0 } }",
            &[],
        ),
        // Zero declared abstract methods with a supertype may inherit its SAM.
        (
            "interface Base { fun run() }\nfun interface Inherited : Base",
            &[],
        ),
        (
            "interface Base { fun run() }\nfun interface InheritedBody : Base { fun helper() = 1 }",
            &[],
        ),
        ("fun interface FromFunction : (Int) -> String", &[]),
        // Plain interfaces and classes are untouched.
        ("interface PlainEmpty {}", &[]),
        ("interface PlainTwo { fun a(); fun b() }", &[]),
        (
            "abstract class AbstractTwo { abstract fun a(); abstract fun b() }",
            &[],
        ),
    ] {
        assert_ranges(source, D::KFunInterfaceInvalidMembers, expected);
    }
}

#[test]
fn fun_interface_abstract_property_distinguishes_concrete_implementations() {
    for (source, expected) in [
        ("fun interface WithVal { fun a(); val x: Int }", &["x"][..]),
        ("fun interface WithVar { fun a(); var y: String }", &["y"]),
        (
            "fun interface Multiple { fun a(); val first: Int; var second: String }",
            &["first", "second"],
        ),
        // A getter without a body does not make the property concrete.
        (
            "fun interface BodylessGetter { fun a(); val x: Int\n get() }",
            &["x"],
        ),
        // Getter expression body, getter block body, setter body, delegate, or initializer
        // are not abstract properties.
        (
            "fun interface ConcreteExprGetter { fun a(); val x: Int get() = 1 }",
            &[],
        ),
        (
            "fun interface ConcreteBlockGetter { fun a(); val x: Int get() { return 1 } }",
            &[],
        ),
        (
            "fun interface ConcreteSetter { fun a(); var x: Int\n get() = 1\n set(v) {} }",
            &[],
        ),
        ("fun interface WithInit { fun a(); val x: Int = 1 }", &[]),
        (
            "fun interface WithDelegate { fun a(); val x: Int by lazy { 1 } }",
            &[],
        ),
        // Properties inside a companion object or nested class are not direct members.
        (
            "fun interface Nested { fun a(); companion object { val x: Int = 1 }; interface Inner { val y: Int } }",
            &[],
        ),
        // Non-fun interface may declare abstract properties.
        ("interface Plain { val x: Int; var y: String }", &[]),
    ] {
        assert_ranges(source, D::KFunInterfaceAbstractProperty, expected);
    }
}

#[test]
fn fun_interface_abstract_method_with_type_parameters_ignores_concrete_methods() {
    for (source, expected) in [
        (
            "fun interface GenericSam { fun <T> apply(x: T): T }",
            &["apply"][..],
        ),
        (
            "fun interface MultiGenericSam { fun <A, B> first(a: A); fun <C> second(c: C) }",
            &["first", "second"],
        ),
        (
            "fun interface ConcreteGeneric { fun apply(x: Int); fun <T> helper(x: T) = x; fun <U> block(u: U) {} }",
            &[],
        ),
        // Interface-level type parameters are legal; only the abstract method's own list is not.
        ("fun interface Parameterized<T> { fun apply(x: T): T }", &[]),
        (
            "fun interface ParameterizedWithGenericMethod<T> { fun <U> map(x: T): U }",
            &["map"],
        ),
        ("interface PlainInterface { fun <T> apply(x: T): T }", &[]),
        (
            "fun interface NestedGeneric { fun apply(); companion object { fun <T> make(x: T) = x } }",
            &[],
        ),
    ] {
        assert_ranges(
            source,
            D::KFunInterfaceAbstractMethodWithTypeParameters,
            expected,
        );
    }
}

#[test]
fn fun_interface_abstract_method_with_default_value_reports_each_default_param() {
    for (source, expected) in [
        (
            "fun interface DefaultOne { fun apply(x: Int = 0) }",
            &["x"][..],
        ),
        (
            "fun interface DefaultMany { fun apply(a: Int = 1, b: String, c: Boolean = false) }",
            &["a", "c"],
        ),
        (
            "fun interface TwoMethods { fun first(a: Int = 1); fun second(b: Int = 2) }",
            &["a", "b"],
        ),
        (
            "fun interface ConcreteDefault { fun apply(x: Int); fun helper(y: Int = 1) = y; fun block(z: Int = 2) {} }",
            &[],
        ),
        (
            "fun interface NoDefault { fun apply(x: Int, y: String) }",
            &[],
        ),
        ("interface Plain { fun apply(x: Int = 0) }", &[]),
        (
            "abstract class AbstractClass { abstract fun apply(x: Int = 0) }",
            &[],
        ),
    ] {
        assert_ranges(
            source,
            D::KFunInterfaceAbstractMethodWithDefaultValue,
            expected,
        );
    }
}

#[test]
fn fun_interface_checks_apply_in_kotlin_scripts() {
    assert_script_ranges(
        "fun interface Bad { fun a(); fun b() }",
        D::KFunInterfaceInvalidMembers,
        &["Bad"],
    );
    assert_script_ranges(
        "fun interface Bad { fun a(); val p: Int }",
        D::KFunInterfaceAbstractProperty,
        &["p"],
    );
    assert_script_ranges(
        "fun interface Bad { fun <T> a(x: T) }",
        D::KFunInterfaceAbstractMethodWithTypeParameters,
        &["a"],
    );
    assert_script_ranges(
        "fun interface Bad { fun a(x: Int = 1) }",
        D::KFunInterfaceAbstractMethodWithDefaultValue,
        &["x"],
    );
}

#[test]
fn fun_interface_modifiers_nested_declarations_and_complex_defaults() {
    for (source, code, expected) in [
        // Suspend, operator, and extension abstract methods count as the single abstract method.
        (
            "fun interface SuspendSam { suspend fun run() }",
            D::KFunInterfaceInvalidMembers,
            &[][..],
        ),
        (
            "fun interface OpSam { operator fun invoke(x: Int): Int }",
            D::KFunInterfaceInvalidMembers,
            &[],
        ),
        (
            "fun interface ExtSam { fun String.parse(): Int }",
            D::KFunInterfaceInvalidMembers,
            &[],
        ),
        (
            "fun interface TwoSuspend { suspend fun a(); suspend fun b() }",
            D::KFunInterfaceInvalidMembers,
            &["TwoSuspend"],
        ),
        // Nested fun interface inside a class or object is checked independently.
        (
            "class Outer { fun interface Nested { fun a(); fun b() } }",
            D::KFunInterfaceInvalidMembers,
            &["Nested"],
        ),
        // Multiple supertypes allow zero declared abstract methods.
        (
            "interface A\ninterface B\nfun interface MultiSuper : A, B",
            D::KFunInterfaceInvalidMembers,
            &[],
        ),
        // Abstract property with override modifier is still abstract when it has no body.
        (
            "fun interface OverrideProp { fun a(); override val x: Int }",
            D::KFunInterfaceAbstractProperty,
            &["x"],
        ),
        // Abstract method with bounded type parameters.
        (
            "fun interface BoundedGeneric { fun <T : Comparable<T>> sort(x: T) }",
            D::KFunInterfaceAbstractMethodWithTypeParameters,
            &["sort"],
        ),
        // Default values using complex expressions (binary, lambda, call) are all detected.
        (
            "fun interface ComplexDefaults { fun run(a: Int = 1 + 2, b: () -> Unit = {}, c: List<Int> = listOf()) }",
            D::KFunInterfaceAbstractMethodWithDefaultValue,
            &["a", "b", "c"],
        ),
    ] {
        assert_ranges(source, code, expected);
    }
}
