// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bounds a Kotlin declaration gives its own type parameters, inline or in
//! its `where` clause. kotlinc 2.5.0 gives the verdict of each source.

use vlie_analysis_declarations_kotlin::semantic::generics::KotlinTypeParamBoundErrorsCheck;
use vlie_diagnostics::DiagnosticKind::{
    KBoundedByTypeParameterWithAdditionalBounds as Additional, KConflictingUpperBounds as Conflict,
    KCyclicUpperBound as Cyclic, KNameInConstraintIsNotATypeParameter as Unmatched,
    KUpperBoundIsExtensionFunctionType as Extension,
};

use crate::marked::{Expected, Fixture};

const CLASSES: &str = "open class A
open class B
interface I
interface J
enum class Kind { One }
object Single
class Host { companion object }
annotation class Note
open class Gen<X>
typealias AliasOfA = A\n";

fn bounds() -> Fixture {
    Fixture::new(|| Box::new(KotlinTypeParamBoundErrorsCheck)).with("Classes.kt", CLASSES)
}

#[track_caller]
fn all_report(cases: &[(&str, &[Expected<'_>])]) {
    for (source, expected) in cases {
        bounds().reports(source, expected);
    }
}

#[track_caller]
fn all_silent(sources: &[&str]) {
    for source in sources {
        bounds().silent(source);
    }
}

#[test]
fn a_parameter_on_a_cycle_names_the_next_one() {
    all_report(&[
        ("class C<«T» : T>", &[(Cyclic, &["T", "T"])]),
        ("class C<«T» : T?>", &[(Cyclic, &["T", "T"])]),
        ("class C<«T» : (T)>", &[(Cyclic, &["T", "T"])]),
        (
            "class C<«T» : S, «S» : T>",
            &[(Cyclic, &["T", "S"]), (Cyclic, &["S", "T"])],
        ),
        (
            "fun <«T» : S, «S»> f() where S : T {}",
            &[(Cyclic, &["T", "S"]), (Cyclic, &["S", "T"])],
        ),
        ("fun f() { fun <«T» : T> g() {} }", &[(Cyclic, &["T", "T"])]),
        ("interface C<«`T`» : T>", &[(Cyclic, &["T", "T"])]),
        ("val <«T» : T> T.p: Int get() = 1", &[(Cyclic, &["T", "T"])]),
    ]);
}

#[test]
fn a_parameter_inside_a_bound_or_under_a_qualifier_is_no_cycle() {
    all_silent(&[
        "class C<T : Comparable<T>>",
        "class C<T : Gen<S>, S : Gen<T>>",
        "class C<T : (T) -> T>",
        "class C<T, S : T, R : S>",
        "package p\nclass C<T : p.T>\nopen class T",
    ]);
}

/// kotlinc takes the bounds from a parameter on a cycle before it compares
/// them with one another.
#[test]
fn a_parameter_on_a_cycle_has_no_additional_bounds() {
    all_report(&[
        (
            "fun <«T» : S, «S» : T> f() where T : A {}",
            &[(Cyclic, &["T", "S"]), (Cyclic, &["S", "T"])],
        ),
        (
            "fun <«T»> f() where T : T, T : A {}",
            &[(Cyclic, &["T", "T"])],
        ),
    ]);
}

/// kotlinc's walk goes through every sibling a parameter is bounded by, in the
/// order they are written, and enters each parameter once.
#[test]
fn a_cycle_through_any_bound_is_found() {
    all_report(&[
        (
            "fun <«A», B, «C»> f() where A : B, A : C, C : A {}",
            &[(Cyclic, &["A", "C"]), (Cyclic, &["C", "A"])],
        ),
        (
            "fun <«A», «B», «C»> f() where A : B, A : C, B : A, C : A {}",
            &[
                (Cyclic, &["A", "B"]),
                (Cyclic, &["B", "A"]),
                (Cyclic, &["C", "A"]),
            ],
        ),
        (
            "fun <«A», «B»> f() where A : I, A : B, B : A {}",
            &[(Cyclic, &["A", "B"]), (Cyclic, &["B", "A"])],
        ),
        (
            "fun <«A», «B», «C», «D»> f() where A : B, B : C, C : B, B : D, D : A {}",
            &[
                (Cyclic, &["A", "B"]),
                (Cyclic, &["B", "C"]),
                (Cyclic, &["C", "B"]),
                (Cyclic, &["D", "A"]),
            ],
        ),
        (
            "class C<«A», B, «D»> where A : B, A : D, D : A",
            &[(Cyclic, &["A", "D"]), (Cyclic, &["D", "A"])],
        ),
        (
            "fun <«A», «B»> f() where A : B, A : B, B : A {}",
            &[(Cyclic, &["A", "B"]), (Cyclic, &["B", "A"])],
        ),
        (
            "fun <«T» : S, S> f() where T : T {}",
            &[(Cyclic, &["T", "T"])],
        ),
    ]);
    all_silent(&["fun <A, B : A, C : B> f() where C : B {}"]);
}

/// Two ways lead from `A` to `D` and back. The second is reported only when
/// the walk comes to it while `D` is still on its path.
#[test]
fn the_order_of_parameters_and_bounds_decides_which_way_of_a_cycle_is_reported() {
    all_report(&[
        (
            "fun <«A», B, «C», «D»> f() where A : C, A : B, B : D, C : D, D : A {}",
            &[
                (Cyclic, &["A", "C"]),
                (Cyclic, &["C", "D"]),
                (Cyclic, &["D", "A"]),
            ],
        ),
        (
            "fun <«B», «A», «C», «D»> f() where A : B, A : C, B : D, C : D, D : A {}",
            &[
                (Cyclic, &["B", "D"]),
                (Cyclic, &["A", "B"]),
                (Cyclic, &["C", "D"]),
                (Cyclic, &["D", "A"]),
            ],
        ),
    ]);
}

/// The bounds go from one parameter of a cycle after another. What is left of
/// one that the cycle no longer reaches is held to the other rules.
#[test]
fn the_rest_of_a_broken_cycle_keeps_its_bounds() {
    all_report(&[
        (
            "fun <«A», ««B»», C> f() where A : B, B : C, B : A {}",
            &[
                (Cyclic, &["A", "B"]),
                (Cyclic, &["B", "A"]),
                (Additional, &["B", "C"]),
            ],
        ),
        // C enters the cycle through a parameter the walk has left.
        (
            "fun <«A», «B», C, «D»> f() where A : B, A : C, B : D, C : D, D : A {}",
            &[
                (Cyclic, &["A", "B"]),
                (Cyclic, &["B", "D"]),
                (Cyclic, &["D", "A"]),
            ],
        ),
        // No cycle: two ways to one parameter.
        (
            "fun <«A», B, C> f() where A : B, A : C, B : C {}",
            &[(Additional, &["A", "B"])],
        ),
    ]);
}

#[test]
fn a_parameter_bounded_by_another_can_have_no_other_bound() {
    all_report(&[
        (
            "fun <T, «S» : T> f() where S : A {}",
            &[(Additional, &["S", "T"])],
        ),
        (
            "fun <T, «S» : I> f() where S : T {}",
            &[(Additional, &["S", "T"])],
        ),
        (
            "class C<T, «S» : T> where S : I",
            &[(Additional, &["S", "T"])],
        ),
        // Two siblings branch the chain as a class and a sibling do.
        (
            "fun <T, R, «S» : T> f() where S : R {}",
            &[(Additional, &["S", "T"])],
        ),
        (
            "fun <T : I?, «S» : T?> f() where S : I {}",
            &[(Additional, &["S", "T"])],
        ),
        (
            "fun <T, «S» : T> f() where S : T, S : A {}",
            &[(Additional, &["S", "T"])],
        ),
    ]);
    all_silent(&["fun <T, S : T, R : S> f() where T : A {}"]);
    // A bound given twice is one bound, if a repeated one.
    all_silent(&["fun <T, S : T> f() where S : T {}"]);
}

#[test]
fn a_parameter_can_have_one_class_bound() {
    all_report(&[
        ("class C<«T» : A> where T : B", &[(Conflict, &["A", "B"])]),
        (
            "interface C<«T» : A> where T : B",
            &[(Conflict, &["A", "B"])],
        ),
        (
            "fun <T, «S»> f() where S : A, S : B, T : A {}",
            &[(Conflict, &["A", "B"])],
        ),
        (
            "val <«T»> T.p: Int where T : A, T : B get() = 1",
            &[(Conflict, &["A", "B"])],
        ),
        (
            "class C<«T»> where T : I, T : B, T : A",
            &[(Conflict, &["B", "A"])],
        ),
        (
            "class C<«T» : (A)> where T : (B)",
            &[(Conflict, &["A", "B"])],
        ),
        (
            "class C<«T» : AliasOfA> where T : B",
            &[(Conflict, &["AliasOfA", "B"])],
        ),
        (
            "class C<«T» : Kind> where T : A",
            &[(Conflict, &["Kind", "A"])],
        ),
        (
            "class C<«T» : A> where T : Single",
            &[(Conflict, &["A", "Single"])],
        ),
        (
            "class C<«T» : A> where T : Host.Companion",
            &[(Conflict, &["A", "Companion"])],
        ),
    ]);
}

#[test]
fn an_interface_or_a_second_mention_of_one_class_is_no_second_class() {
    all_silent(&[
        "class C<T : A> where T : I, T : J",
        "class C<T : I> where T : J",
        "class C<T : A> where T : () -> Unit",
        "class C<T : A, S : B>",
        "class C<T : A> where T : Missing",
        // kotlinc calls these a repeated bound.
        "class C<T : A> where T : A",
        "class C<T : A> where T : AliasOfA",
        "class C<T : Gen<Int>> where T : Gen<String>",
    ]);
}

#[test]
fn a_constraint_needs_a_parameter_of_its_own_declaration() {
    all_report(&[
        ("fun <T> f() where «U» : A {}", &[(Unmatched, &["U"])]),
        (
            "class C<T> where T : A, «U» : A, «V» : B",
            &[(Unmatched, &["U"]), (Unmatched, &["V"])],
        ),
        (
            "val <T> T.p: Int where «U» : A get() = 1",
            &[(Unmatched, &["U"])],
        ),
        (
            "class Outer<S> { fun <T> f() where «S» : A, T : B {} }",
            &[(Unmatched, &["S"])],
        ),
        ("fun <T> f() where «`U`» : A {}", &[(Unmatched, &["U"])]),
    ]);
    all_silent(&[
        "fun <T> f() where `T` : A {}",
        "fun <`T`> f() where T : A {}",
    ]);
}

#[test]
fn a_function_type_with_a_receiver_is_no_bound() {
    all_report(&[
        ("class C<«T» : String.() -> Unit>", &[(Extension, &["T"])]),
        ("class C<«T» : (String.() -> Unit)>", &[(Extension, &["T"])]),
        (
            "class C<«T» : (String.() -> Unit)?>",
            &[(Extension, &["T"])],
        ),
        (
            "fun <«T»> f() where T : I, T : String.() -> Unit {}",
            &[(Extension, &["T"])],
        ),
    ]);
    all_silent(&[
        "class C<T : (String) -> Unit>",
        "class C<T : Gen<String.() -> Unit>>",
    ]);
}

#[test]
fn annotations_on_a_parameter_or_a_bound_change_neither() {
    all_report(&[
        (
            "class C<@Suppress(\"\") «T» : @Suppress(\"\") A> where T : @Suppress(\"\") B",
            &[(Conflict, &["A", "B"])],
        ),
        ("class C<«T» : @Suppress(\"\") T>", &[(Cyclic, &["T", "T"])]),
    ]);
}

#[test]
fn a_declaration_without_type_parameters_or_bounds_is_silent() {
    all_silent(&[
        "class C",
        "fun f() {}",
        "val x = 1",
        "class C<T>",
        "class C<in T, out S>",
        "inline fun <reified T> f() {}",
    ]);
}

/// kotlinc finds the name ambiguous in a bound, and reports the redeclaration
/// and a constraint that names neither.
#[test]
fn a_name_two_parameters_declare_binds_neither() {
    all_silent(&[
        "class C<T : T, T : Int>",
        "class C<T : Int, T : T>",
        "fun <T : A, T : B> f() {}",
        "fun <T, T> f() where T : A {}",
    ]);
    bounds().reports(
        "fun <T, T> f() where T : A, «U» : B {}",
        &[(Unmatched, &["U"])],
    );
}

#[test]
fn a_malformed_constraint_takes_nothing_from_the_complete_ones() {
    let broken = bounds().malformed();
    for source in [
        "fun f() where T : A {}",
        "class C where T : A",
        "fun <T> f() where : A {}",
        "fun <T> f() where U {}",
        "fun <T> f() where U : {}",
        "fun <T> f() where T A {}",
        "fun <> f() {}",
        "fun < : A> f() {}",
    ] {
        broken.silent(source);
    }
    broken.reports(
        "fun <«T» : B> f() where T : , T : A {}",
        &[(Conflict, &["B", "A"])],
    );
    broken.reports(
        "fun <T> f() where T : A, «U» : A, {}",
        &[(Unmatched, &["U"])],
    );
    broken.reports("class C<, «T» : T>", &[(Cyclic, &["T", "T"])]);
}

/// The parameters of a declaration all stand in one chain.
#[test]
fn a_long_chain_of_parameters_reports_the_cycle_at_its_end() {
    let chain: String = (0..500).map(|i| format!("T{i} : T{}, ", i + 1)).collect();
    bounds().silent(&format!("class C<{chain}T500>"));
    bounds().reports(
        &format!("class C<{chain}«T500» : T501, «T501» : T500>"),
        &[(Cyclic, &["T500", "T501"]), (Cyclic, &["T501", "T500"])],
    );
}

#[test]
fn binary_class_kinds_distinguish_classes_interfaces_and_unknown_bounds() {
    let binary = bounds().archive(
        "/virtual/java-fixtures.jar",
        include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar"),
    );
    binary.reports(
        "import com.example.*\nfun <«T» : Animal> f() where T : Dog {}",
        &[(Conflict, &["Animal", "Dog"])],
    );
    binary.silent("import com.example.*\nfun <T : Animal> f() where T : Swimmer {}");
    binary.silent("import com.example.*\nfun <T : Animal> f() where T : Missing {}");
}
