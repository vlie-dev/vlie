// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which functions of one name and one scope have the same signature, so that
//! no call can choose between them. kotlinc 2.5.0 gives the verdict of each
//! pair.

use vlie_analysis_declarations_kotlin::semantic::redeclaration::KotlinConflictingOverloadsCheck;
use vlie_diagnostics::DiagnosticKind::KConflictingOverloads as Conflict;

use crate::marked::Fixture;

const CLASSES: &str = "class A
class B
annotation class An(val text: String = \"\")
typealias Txt = String
typealias MaybeTxt = String?
typealias L1<T> = List<T>
typealias L2<T> = L1<T>
typealias Flip<X, Y> = Map<Y, X>
typealias Fn<T> = (T) -> T
class Out<T> { inner class In; inner class Arg<S> }
typealias OutInt = Out<Int>.In
typealias OutOf<T> = Out<T>.In
typealias NonNull<T> = List<T & Any>
typealias Loop = Loop
typealias Bad = Missing\n";

fn overloads() -> Fixture {
    Fixture::new(|| Box::new(KotlinConflictingOverloadsCheck)).with("Classes.kt", CLASSES)
}

/// Assert that `first` and `second`, two functions whose name is `f`, both
/// report, each at its name.
#[track_caller]
fn conflict(first: &str, second: &str) {
    let source = format!("{first} {{}}\n{second} {{}}").replace("f(", "«f»(");
    overloads().reports(&source, &[(Conflict, &["f"]), (Conflict, &["f"])]);
}

#[track_caller]
fn differ(first: &str, second: &str) {
    overloads().silent(&format!("{first} {{}}\n{second} {{}}"));
}

#[test]
fn functions_with_the_same_parameter_types_conflict_whatever_else_they_declare() {
    conflict("fun f()", "fun f()");
    conflict("fun f(x: A)", "fun f(y: A)");
    conflict("fun f(x: A, y: B)", "fun f(y: A, x: B)");
    conflict("fun f(x: Int)", "fun f(x: Int = 1)");
    conflict("fun f(x: Int)", "private suspend fun f(x: Int)");
    conflict("fun f(x: Int)", "fun f(x: Int,)");
    conflict(
        "fun f(): Int = TODO(); fun g()",
        "fun f(): String = TODO(); fun h()",
    );
}

#[test]
fn another_type_order_or_number_of_parameters_is_another_signature() {
    differ("fun f()", "fun f(x: A)");
    differ("fun f(x: A)", "fun f(x: B)");
    differ("fun f(x: Int, y: Long)", "fun f(x: Long, y: Int)");
    differ("fun f(x: A)", "fun f(x: A, y: A = A())");
    differ("fun f(x: A)", "fun f(x: A?)");
    differ("fun f(x: A)", "fun g(x: A)");
}

#[test]
fn a_vararg_is_another_type_than_its_element_or_an_array() {
    conflict("fun f(vararg x: Int)", "fun f(vararg y: Int)");
    differ("fun f(vararg x: Int)", "fun f(x: Int)");
    differ("fun f(vararg x: Int)", "fun f(x: IntArray)");
    differ("fun f(@An(\"vararg\") x: Int)", "fun f(vararg x: Int)");
}

#[test]
fn type_arguments_are_part_of_a_type() {
    conflict("fun f(x: List<A>)", "fun f(x: List<A>)");
    conflict("fun f(x: Array<Int>)", "fun f(x: Array<Int>)");
    conflict("fun f(x: Map<A, List<B?>>)", "fun f(x: Map<A, List<B?>>)");
    differ("fun f(x: List<A>)", "fun f(x: List<B>)");
    differ("fun f(x: List<A>)", "fun f(x: List<A?>)");
    differ("fun f(x: Array<A>)", "fun f(x: Array<B>)");
    differ("fun f(x: Map<A, B>)", "fun f(x: Map<B, A>)");
}

#[test]
fn annotations_parentheses_and_a_qualifier_change_no_type() {
    conflict("fun f(x: @An String)", "fun f(x: String)");
    conflict("fun f(x: (String))", "fun f(x: String)");
    conflict("fun f(x: (String)?)", "fun f(x: String?)");
    conflict("fun f(x: kotlin.String)", "fun f(x: String)");
    conflict("fun f(x: List<(A)>)", "fun f(x: List<@An A>)");
}

#[test]
fn an_alias_is_the_type_it_stands_for() {
    conflict("fun f(x: Txt)", "fun f(x: String)");
    conflict("fun f(x: MaybeTxt)", "fun f(x: String?)");
    conflict("fun f(x: MaybeTxt?)", "fun f(x: Txt?)");
    conflict("fun f(x: L1<Int>)", "fun f(x: List<Int>)");
    conflict("fun f(x: L2<Int>)", "fun f(x: List<Int>)");
    conflict("fun f(x: L1<Txt>?)", "fun f(x: List<String>?)");
    conflict("fun f(x: L1<L1<A>>)", "fun f(x: List<List<A>>)");
    conflict("fun f(x: Flip<Int, String>)", "fun f(x: Map<String, Int>)");
    conflict("fun f(x: Fn<Int>)", "fun f(x: (Int) -> Int)");
    conflict("fun f(x: NonNull<A?>)", "fun f(y: NonNull<A?>)");
    differ("fun f(x: MaybeTxt)", "fun f(x: String)");
    differ("fun f(x: L1<Int?>)", "fun f(x: List<Int>)");
    differ("fun f(x: Flip<Int, String>)", "fun f(x: Map<Int, String>)");
}

/// An alias that stands for itself and one that lacks an argument have no
/// known type.
#[test]
fn an_alias_that_cannot_be_expanded_is_not_compared() {
    differ("fun f(x: Loop)", "fun f(x: Loop)");
    differ("fun f(x: Bad)", "fun f(x: Bad)");
    differ("fun f(x: Flip<Int>)", "fun f(x: Flip<Int>)");
}

/// An alias of an alias is expanded however long the chain is. One in the
/// arguments of another can double the signature, so their depth is limited.
#[test]
fn aliases_are_followed_along_a_chain_and_to_a_limit_in_their_arguments() {
    let chain: String = (1..=30)
        .map(|i| format!("typealias N{i} = N{}\n", i - 1))
        .collect();
    overloads().reports(
        &format!("typealias N0 = String\n{chain}fun «f»(x: N30) {{}}\nfun «f»(x: String) {{}}"),
        &[(Conflict, &["f"]), (Conflict, &["f"])],
    );
    let nested = |alias, depth| (0..depth).fold("A".to_string(), |ty, _| format!("{alias}<{ty}>"));
    let parameter = |alias, depth| format!("fun f(x: {})", nested(alias, depth));
    conflict(&parameter("L1", 8), &parameter("List", 8));
    differ(&parameter("L1", 9), &parameter("List", 9));
    conflict(&parameter("List", 9), &parameter("List", 9));
}

/// The arguments of the class around an `inner` class are part of its type.
#[test]
fn the_arguments_of_an_outer_class_tell_two_inner_types_apart() {
    conflict("fun f(x: Out<Int>.In)", "fun f(x: Out<Int>.In)");
    conflict("fun f(x: OutInt)", "fun f(x: Out<Int>.In)");
    conflict("fun f(x: OutOf<Int>)", "fun f(x: Out<Int>.In)");
    conflict("fun f(x: Out<A>.Arg<B>)", "fun f(x: Out<A>.Arg<B>)");
    differ("fun f(x: Out<Int>.In)", "fun f(x: Out<String>.In)");
    differ("fun f(x: OutInt)", "fun f(x: Out<String>.In)");
    differ("fun f(x: OutOf<String>)", "fun f(x: Out<Int>.In)");
    differ("fun f(x: Out<A>.Arg<A>)", "fun f(x: Out<B>.Arg<A>)");
    differ("fun Out<Int>.In.f()", "fun Out<String>.In.f()");
}

#[test]
fn a_function_type_is_its_parameters_its_result_and_its_modifiers() {
    conflict("fun f(x: (A) -> B)", "fun f(x: (A) -> B)");
    conflict("fun f(x: (a: A) -> B)", "fun f(x: (A) -> B)");
    conflict("fun f(x: ((A) -> B)?)", "fun f(x: ((A) -> B)?)");
    conflict("fun f(x: suspend (A) -> B)", "fun f(x: suspend (A) -> B)");
    differ("fun f(x: (A) -> B)", "fun f(x: (B) -> B)");
    differ("fun f(x: (A) -> Unit)", "fun f(x: (A) -> Int)");
    differ("fun f(x: (A) -> B)", "fun f(x: ((A) -> B)?)");
    differ("fun f(x: suspend () -> B)", "fun f(x: () -> B)");
}

/// The receiver and the context of a function type are parameters of it, so
/// the two forms of each pair are one type.
#[test]
fn a_function_type_takes_its_receiver_and_its_context_as_parameters() {
    conflict("fun f(x: A.(B) -> Unit)", "fun f(x: (A, B) -> Unit)");
    conflict("fun f(x: A.() -> Unit)", "fun f(x: (A) -> Unit)");
    conflict(
        "fun f(x: context(A) (B) -> Unit)",
        "fun f(x: (A, B) -> Unit)",
    );
    conflict(
        "fun f(x: context(A) B.() -> Unit)",
        "fun f(x: A.(B) -> Unit)",
    );
    conflict("fun (A.(B) -> Unit).f()", "fun ((A, B) -> Unit).f()");
    differ("fun f(x: A.(B) -> Unit)", "fun f(x: B.(A) -> Unit)");
}

#[test]
fn a_receiver_is_no_parameter_of_a_function() {
    conflict("fun A.f()", "fun A.f()");
    conflict("fun Txt.f()", "fun String.f()");
    conflict("fun (@An A).f()", "fun A.f()");
    differ("fun A.f()", "fun B.f()");
    differ("fun A.f()", "fun A?.f()");
    differ("fun A.f()", "fun f()");
    differ("fun A.f()", "fun f(x: A)");
}

#[test]
fn a_context_parameter_counts_by_its_type() {
    conflict("context(a: A) fun f()", "context(z: A) fun f()");
    differ("context(a: A) fun f()", "context(a: B) fun f()");
    differ("context(a: A, b: B) fun f()", "context(a: A) fun f()");
    differ("context(a: A) fun f()", "fun f()");
    differ("context(a: Missing) fun f()", "context(a: Missing) fun f()");
}

#[test]
fn type_parameters_count_by_their_number() {
    conflict("fun <T> f()", "fun <U> f()");
    conflict("fun <T> f()", "fun <U : Number> f()");
    differ("fun <T> f()", "fun f()");
    differ("fun <T> f()", "fun <T, U> f()");
}

/// kotlinc compares two type parameters by their place, a star and a
/// projection; the check leaves each of them to it.
#[test]
fn a_type_that_has_no_known_class_or_is_projected_is_not_compared() {
    differ("fun f(x: Missing)", "fun f(x: Missing)");
    differ("fun Missing.f()", "fun Missing.f()");
    differ("fun f(x: List<Missing>)", "fun f(x: List<Missing>)");
    differ("fun f(x: (Missing) -> A)", "fun f(x: (Missing) -> A)");
    differ("fun f(x: (A) -> Missing)", "fun f(x: (A) -> Missing)");
    differ("fun f(x: Missing & Any)", "fun f(x: Missing & Any)");
    differ("fun <T> f(x: T)", "fun <T> f(x: T)");
    differ("fun f(x: List<*>)", "fun f(x: List<*>)");
    differ("fun f(x: MutableList<in A>)", "fun f(x: MutableList<in A>)");
}

/// A class of the same name stands outside the function, and the nearer name
/// is the type parameter's.
#[test]
fn a_type_parameter_hides_the_class_or_the_alias_it_is_named_like() {
    differ("fun <A> f(x: A)", "fun <B> f(x: kotlin.Int)");
    differ("fun <Txt> f(x: Txt)", "fun <T> f(x: String)");
    differ("fun <A> A.f()", "fun <T> A.f()");
}

#[test]
fn a_parameter_without_a_type_leaves_its_function_out() {
    let broken = overloads().malformed();
    broken.silent("fun f(x) {}\nfun f(x) {}");
    broken.silent("fun f(x: ) {}\nfun f(x: ) {}");
    broken.silent("fun (x: A) {}\nfun (x: A) {}");
    // The ones beside it are compared with one another.
    broken.reports(
        "fun f(x) {}\nfun «f»(x: A) {}\nfun «f»(y: A) {}",
        &[(Conflict, &["f"]), (Conflict, &["f"])],
    );
}

#[test]
fn a_class_found_by_its_import_is_the_one_found_by_its_full_name() {
    let imported = overloads().with("q.kt", "package q\nclass Q\nclass A");
    imported.reports(
        "package p\nimport q.Q as R\nfun «f»(x: R) {}\nfun «f»(x: q.Q) {}",
        &[(Conflict, &["f"]), (Conflict, &["f"])],
    );
    imported.silent("package p\nclass A\nfun f(x: A) {}\nfun f(x: q.A) {}");
}

/// Each signature against each other one. Those on one row are the same to
/// kotlinc 2.5.0, and any two on different rows are overloads.
#[test]
fn two_signatures_conflict_when_their_types_are_the_same_in_every_part() {
    let rows = [
        &[""][..],
        &["x: Int", "x: Num", "x: kotlin.Int", "x: Int = 1"],
        &["x: Int?"],
        &["vararg x: Int"],
        &["vararg x: Int?"],
        &["x: IntArray"],
        &["x: Array<Int>"],
        &["x: List<Int>"],
        &["x: List<Int?>"],
        &["x: List<List<Int>>"],
        &["x: MutableList<Int>"],
        &["x: () -> Int", "x: Producer"],
        &["x: () -> Int?"],
        &["x: (() -> Int)?"],
        &["x: suspend () -> Int"],
        &["x: (Int) -> Int", "x: Int.() -> Int", "x: Fn<Int>"],
        &["x: Int, y: Int"],
    ];
    let signatures: Vec<_> = (0..)
        .zip(rows)
        .flat_map(|(row, same)| same.iter().map(move |signature| (row, signature)))
        .collect();
    let mut text = String::new();
    let mut expected = Vec::new();
    for (place, (row, first)) in signatures.iter().enumerate() {
        for (other, second) in &signatures[place + 1..] {
            if row == other {
                expected.extend([(text.lines().count(), Conflict, "f"); 2]);
            }
            text += &format!("class C {{ fun f({first}) {{}}; fun f({second}) {{}} }}\n");
        }
    }
    text += "typealias Num = Int\ntypealias Producer = () -> Int\n";
    assert_eq!(overloads().kinds(&text), expected);
}
