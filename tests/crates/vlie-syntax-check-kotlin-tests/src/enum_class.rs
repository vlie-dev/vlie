// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for `enum class` structural checks: type parameters,
//! constructor visibility, `super` delegation, modality, and entry arity.

use vlie_diagnostics::DiagnosticKind as D;

use super::{assert_args, assert_ranges, assert_script_ranges};

#[test]
fn enum_type_parameters_report_exact_list_span() {
    for (source, expected) in [
        ("enum class E<T> { A }", &["<T>"][..]),
        ("enum class E<K, V : Any> { A }", &["<K, V : Any>"]),
        ("enum class E { A }", &[]),
        ("class Plain<T>", &[]),
        ("interface Generic<T>", &[]),
        ("data class Pair<A, B>(val a: A, val b: B)", &[]),
    ] {
        assert_ranges(source, D::KTypeParametersInEnum, expected);
    }
}

#[test]
fn enum_abstract_and_open_modifiers_report_offending_token() {
    for (source, expected) in [
        ("abstract enum class E { A }", &["abstract"][..]),
        ("open enum class E { A }", &["open"]),
        ("enum open class E { A }", &["open"]),
        ("enum abstract class E { A }", &["abstract"]),
        // When both are written, the first offending modality token is anchored.
        ("abstract open enum class E { A }", &["abstract"]),
        ("enum class E { A }", &[]),
        ("abstract class C", &[]),
        ("open class C", &[]),
    ] {
        assert_ranges(source, D::KAbstractOrOpenModifierOnEnum, expected);
    }
}

#[test]
fn enum_constructor_visibility_checks_all_non_private_levels() {
    for (source, expected) in [
        (
            "enum class E public constructor(val n: Int) { A(1) }",
            &["public"][..],
        ),
        (
            "enum class E protected constructor(val n: Int) { A(1) }",
            &["protected"],
        ),
        (
            "enum class E internal constructor(val n: Int) { A(1) }",
            &["internal"],
        ),
        ("enum class E private constructor(val n: Int) { A(1) }", &[]),
        ("enum class E(val n: Int) { A(1) }", &[]),
        (
            "enum class E(val n: Int) {\n\
                A(1);\n\
                public constructor() : this(0)\n\
                protected constructor(s: String) : this(s.length)\n\
                internal constructor(a: Int, b: Int) : this(a + b)\n\
                private constructor(b: Boolean) : this(if (b) 1 else 0)\n\
             }",
            &["public", "protected", "internal"],
        ),
        (
            "enum class E public constructor(val n: Int) {\n\
                A(1);\n\
                internal constructor() : this(0)\n\
             }",
            &["public", "internal"],
        ),
        (
            "class Plain public constructor(val n: Int) {\n\
                protected constructor() : this(0)\n\
                internal constructor(s: String) : this(s.length)\n\
             }",
            &[],
        ),
    ] {
        assert_ranges(source, D::KNonPrivateConstructorInEnum, expected);
    }
}

#[test]
fn enum_super_delegation_reports_every_secondary_constructor_super_call() {
    for (source, expected) in [
        (
            "enum class E(val n: Int) { A(1); constructor() : super() }",
            &["super()"][..],
        ),
        (
            "enum class E { A; constructor(x: Int) : super(x); constructor(s: String) : super(s, 1) }",
            &["super(x)", "super(s, 1)"],
        ),
        (
            "enum class E(val n: Int) { A(1); constructor() : this(0) }",
            &[],
        ),
        ("enum class E { A; constructor(x: Int) }", &[]),
        (
            "open class Base(val x: Int)\nclass Sub : Base { constructor() : super(1) }",
            &[],
        ),
        ("enum class E { A { fun f() { super.toString() } } }", &[]),
    ] {
        assert_ranges(source, D::KDelegationSuperCallInEnumConstructor, expected);
    }
}

#[test]
fn enum_entry_arity_reports_exact_diagnostic_arguments_and_ranges() {
    for (source, expected) in [
        (
            "enum class Color(val rgb: Int) { RED, GREEN(1), BLUE(1, 2) }",
            &[
                ("RED", &["RED", "0", "Color", "1"][..]),
                ("BLUE", &["BLUE", "2", "Color", "1"][..]),
            ][..],
        ),
        (
            "enum class Simple { OK, EXTRA(1), TWO(1, 2) }",
            &[
                ("EXTRA", &["EXTRA", "1", "Simple", "0"][..]),
                ("TWO", &["TWO", "2", "Simple", "0"][..]),
            ],
        ),
        (
            "enum class Range(val a: Int, val b: Int = 0, val c: Int = 1) { BAD, OK1(1), OK2(1, 2), OK3(1, 2, 3), TOO_MANY(1, 2, 3, 4) }",
            &[
                ("BAD", &["BAD", "0", "Range", "1..3"][..]),
                ("TOO_MANY", &["TOO_MANY", "4", "Range", "1..3"][..]),
            ],
        ),
        (
            "enum class Multi(val a: Int, val b: Int) {\n\
                ZERO,\n\
                ONE(1),\n\
                TWO(1, 2),\n\
                THREE(1, 2, 3);\n\
                constructor() : this(0, 0)\n\
             }",
            &[
                ("ONE", &["ONE", "1", "Multi", "0 or 2"][..]),
                ("THREE", &["THREE", "3", "Multi", "0 or 2"][..]),
            ],
        ),
    ] {
        assert_args(source, D::KEnumEntryConstructorArityMismatch, expected);
    }
}

#[test]
fn enum_entry_arity_merges_and_dedups_overlapping_constructor_intervals() {
    // Primary accepts 1..3, secondary accepts 0..2 and duplicate 1..3.
    // Every count in 0..=3 is valid; 4 must be rejected.
    let source = r#"
enum class Overlap(val a: Int, val b: Int = 0, val c: Int = 0) {
    ZERO,
    EMPTY(),
    ONE(1),
    TWO(1, 2),
    THREE(1, 2, 3),
    FOUR(1, 2, 3, 4);
    constructor(x: String = "", y: String = "") : this(0)
    constructor(x: Long, y: Long = 0, z: Long = 0) : this(x.toInt())
}
"#;
    assert_args(
        source,
        D::KEnumEntryConstructorArityMismatch,
        &[("FOUR", &["FOUR", "4", "Overlap", "0..2 or 1..3"])],
    );
}

#[test]
fn enum_entry_arity_handles_entries_with_bodies_and_named_args() {
    let source = r#"
enum class WithBody(val x: Int) {
    VALID(1) { override fun label() = "ok" },
    NAMED(x = 1),
    MISSING { override fun label() = "bad" },
    EXCESS(1, 2) { override fun label() = "bad" };
    open fun label() = ""
}
"#;
    assert_ranges(
        source,
        D::KEnumEntryConstructorArityMismatch,
        &["MISSING", "EXCESS"],
    );
}

#[test]
fn enum_entry_arity_bails_on_vararg_constructors_and_spread_or_lambda_args() {
    for source in [
        "enum class VarPrimary(vararg val xs: Int) { A, B(1), C(1, 2, 3) }",
        "enum class VarSecondary(val x: Int) { A, B(1, 2); constructor(vararg xs: String) : this(0) }",
        "enum class Spread(val a: Int, val b: Int) { A(*arr), B(1, *arr) }",
        "enum class Lambda(val f: () -> Unit) { A({ }), B(1, { }) }",
    ] {
        assert_ranges(source, D::KEnumEntryConstructorArityMismatch, &[]);
    }
    // A spread or lambda only bails that entry, not its sibling entries.
    assert_ranges(
        "enum class Mixed(val a: Int, val b: Int) { OK(*arr), ALSO_OK({ }), BAD(1) }",
        D::KEnumEntryConstructorArityMismatch,
        &["BAD"],
    );
}

#[test]
fn enum_checks_apply_in_kotlin_scripts() {
    assert_script_ranges("enum class E<T> { A }", D::KTypeParametersInEnum, &["<T>"]);
    assert_script_ranges(
        "open enum class E { A }",
        D::KAbstractOrOpenModifierOnEnum,
        &["open"],
    );
    assert_script_ranges(
        "enum class E public constructor(val n: Int) { A(1) }",
        D::KNonPrivateConstructorInEnum,
        &["public"],
    );
    assert_script_ranges(
        "enum class E { A; constructor() : super() }",
        D::KDelegationSuperCallInEnumConstructor,
        &["super()"],
    );
    assert_script_ranges(
        "enum class E(val x: Int) { A }",
        D::KEnumEntryConstructorArityMismatch,
        &["A"],
    );
}

#[test]
fn enum_nested_declarations_and_empty_parens_and_annotated_visibility() {
    // Nested enum inside a class or object is checked independently.
    assert_ranges(
        "class Outer { enum class Inner<T> { A } }",
        D::KTypeParametersInEnum,
        &["<T>"],
    );
    assert_ranges(
        "object Outer { enum class Inner @Ann public constructor(val x: Int) { A(1) } }",
        D::KNonPrivateConstructorInEnum,
        &["public"],
    );
    assert_ranges(
        "enum class E { A; @Ann protected constructor(x: Int) : this() }",
        D::KNonPrivateConstructorInEnum,
        &["protected"],
    );

    // Explicit empty parens `A()` counts as 0 arguments, same as bare `A`.
    assert_args(
        "enum class ZeroVsOne(val x: Int) { BARE, PARENS(), ONE(1), TRAILING(1,) }",
        D::KEnumEntryConstructorArityMismatch,
        &[
            ("BARE", &["BARE", "0", "ZeroVsOne", "1"]),
            ("PARENS", &["PARENS", "0", "ZeroVsOne", "1"]),
        ],
    );

    // Spread in a non-first argument position still bails only that entry.
    assert_ranges(
        "enum class SpreadPos(val a: Int, val b: Int) { OK(1, *xs), BAD(1, 2, 3) }",
        D::KEnumEntryConstructorArityMismatch,
        &["BAD"],
    );

    // Disjoint constructor ranges (0, 2, 4..5): 1, 3, and 6 fail while 0, 2, 4, 5 pass.
    let disjoint = r#"
enum class Disjoint {
    E0,
    E1(1),
    E2(1, 2),
    E3(1, 2, 3),
    E4(1, 2, 3, 4),
    E5(1, 2, 3, 4, 5),
    E6(1, 2, 3, 4, 5, 6);
    constructor()
    constructor(a: Int, b: Int)
    constructor(a: Int, b: Int, c: Int, d: Int, e: Int = 0)
}
"#;
    assert_args(
        disjoint,
        D::KEnumEntryConstructorArityMismatch,
        &[
            ("E1", &["E1", "1", "Disjoint", "0 or 2 or 4..5"]),
            ("E3", &["E3", "3", "Disjoint", "0 or 2 or 4..5"]),
            ("E6", &["E6", "6", "Disjoint", "0 or 2 or 4..5"]),
        ],
    );
}
