// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members of a name a Kotlin file reads over a class and its supertypes,
//! Kotlin and Java ones. kotlinc 2.5 decides each case.

use crate::member_support::{Sources, java, kotlin};
use vlie_declaration_resolution::members_over_type_closure;
use vlie_salsa::Language;

/// What a case shows, its sources, the class, the member name and the members
/// the last source finds.
type Case<'a> = (
    &'a str,
    &'a [(Language, &'a str)],
    &'a str,
    &'a str,
    &'a [&'a str],
);

fn check(cases: &[Case<'_>]) {
    let wrong: Vec<_> = cases
        .iter()
        .filter_map(|&(what, files, class, name, expected)| {
            let sources = Sources::new(files);
            let found = members_over_type_closure(
                sources.db(),
                sources.class(class),
                name,
                sources.file(files.len() - 1),
            );
            let found = sources.show_sorted(found);
            (found != expected).then(|| format!("{what}: expected {expected:?}, got {found:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn members_of_unrelated_supertypes_stay_beside_each_other_at_any_depth() {
    check(&[
        (
            "a deeper property of a class implements one of an interface",
            &[kotlin(
                "open class Mid { val x: String = \"\" }\nopen class Base : Mid()\n\
                 interface I { val x: Any }\nclass D : Base(), I",
            )],
            "D",
            "x",
            &["Mid.x"],
        ),
        (
            "a property its class overrides",
            &[kotlin(
                "interface I { val x: Any }\nopen class Mid : I { override val x: String = \"\" }\n\
                 open class Base : Mid()\nclass D : Base(), I",
            )],
            "D",
            "x",
            &["Mid.x"],
        ),
        (
            "a delegated property replaces the concrete superclass property",
            &[kotlin(
                "open class Base { open val x: Any = 0 }\n\
                 interface I { val x: Int }\n\
                 open class D(i: I) : Base(), I by i\nclass Leaf(i: I) : D(i)",
            )],
            "Leaf",
            "x",
            &["I.x"],
        ),
        (
            "a delegated extension property replaces only its signature",
            &[kotlin(
                "open class Base { open val String.x: Any get() = 0; val Int.x: Int get() = 0 }\n\
                 interface I { val String.x: String }\nclass D(i: I) : Base(), I by i",
            )],
            "D",
            "x",
            &["Base.Int.x", "I.String.x"],
        ),
        (
            "a deeper abstract function",
            &[kotlin(
                "abstract class A { abstract fun f(): String }\nabstract class B : A()\n\
                 interface J { fun f(): Any }\nabstract class K : B(), J",
            )],
            "K",
            "f",
            &["A.f()", "J.f()"],
        ),
    ]);
}

#[test]
fn a_typealias_in_a_parameter_type_is_the_type_it_stands_for() {
    check(&[
        (
            "a function type",
            &[kotlin(
                "typealias F = (Int) -> Unit\nopen class B { open fun f(x: F) {} }\n\
                 class C : B() { override fun f(x: (Int) -> Unit) {} }",
            )],
            "C",
            "f",
            &["C.f((Int) ->)"],
        ),
        (
            "an array",
            &[kotlin(
                "typealias S = Array<String>\nopen class B { open fun f(x: S) {} }\n\
                 class C : B() { override fun f(x: Array<String>) {} }",
            )],
            "C",
            "f",
            &["C.f(Array)"],
        ),
        (
            "a class",
            &[kotlin(
                "class A\ntypealias S = A\nopen class B { open fun f(x: S) {} }\n\
                 class C : B() { override fun f(x: A) {} }",
            )],
            "C",
            "f",
            &["C.f(A)"],
        ),
        (
            "another arity stays an overload",
            &[kotlin(
                "typealias F = (Int) -> Unit\nopen class B { open fun f(x: F) {} }\n\
                 class C : B() { fun f(x: () -> Unit) {} }",
            )],
            "C",
            "f",
            &["B.f(F)", "C.f(() ->)"],
        ),
    ]);
}

#[test]
fn a_kotlin_override_of_a_java_method_hides_it() {
    check(&[
        (
            "a primitive",
            &[
                java("public interface I { void f(int x); }"),
                kotlin("class C : I { override fun f(x: Int) {} }"),
            ],
            "C",
            "f",
            &["C.f(Int)"],
        ),
        (
            "a wrapper",
            &[
                java("public interface I { void f(Integer x); }"),
                java("package java.lang; public final class Integer {}"),
                kotlin("class C : I { override fun f(x: Int?) {} }"),
            ],
            "C",
            "f",
            &["C.f(Int)"],
        ),
        (
            "an array of a class",
            &[
                java("public interface I { void f(String[] x); }"),
                java("package java.lang; public final class String {}"),
                kotlin("class C : I { override fun f(x: Array<String>) {} }"),
            ],
            "C",
            "f",
            &["C.f(Array)"],
        ),
        (
            "an array of a primitive",
            &[
                java("public interface I { void f(int[] x); }"),
                kotlin("class C : I { override fun f(x: IntArray) {} }"),
            ],
            "C",
            "f",
            &["C.f(IntArray)"],
        ),
        (
            "a wrapper, which is a platform type to Kotlin",
            &[
                java("public interface I { void f(Integer x); }"),
                java("package java.lang; public final class Integer {}"),
                kotlin("class C : I { override fun f(x: Int) {} }"),
            ],
            "C",
            "f",
            &["C.f(Int)"],
        ),
        (
            "a deeper Kotlin override replaces a Java platform method",
            &[
                java("public interface I { void f(Integer x); }"),
                java("package java.lang; public final class Integer {}"),
                kotlin(
                    "open class A : I { override fun f(x: Int) {} }\nopen class B : A()\nclass C : B(), I",
                ),
            ],
            "C",
            "f",
            &["A.f(Int)"],
        ),
        (
            "a deeper nullable Kotlin override leaves the Java primitive overload",
            &[
                java("public interface I { void f(int x); void f(Integer x); }"),
                java("package java.lang; public final class Integer {}"),
                kotlin(
                    "abstract class A : I { override fun f(x: Int?) {} }\n\
                     abstract class B : A()\nabstract class C : B(), I",
                ),
            ],
            "C",
            "f",
            &["A.f(Int)", "I.f(int)"],
        ),
        (
            "a nullable parameter overrides no primitive one",
            &[
                java("public interface I { void f(int x); }"),
                kotlin("abstract class C : I { fun f(x: Int?) {} }"),
            ],
            "C",
            "f",
            &["C.f(Int)", "I.f(int)"],
        ),
        (
            "nullable Kotlin override keeps the distinct Java primitive overload",
            &[
                java("public interface I { void f(int x); void f(Integer x); }"),
                java("package java.lang; public final class Integer {}"),
                kotlin("abstract class C : I { override fun f(x: Int?) {} }"),
            ],
            "C",
            "f",
            &["C.f(Int)", "I.f(int)"],
        ),
        (
            "a Kotlin reader retains both Java overloads in the same boxed bucket",
            &[
                java("public class I { public void f(int x) {} public void f(Integer x) {} }"),
                java("package java.lang; public final class Integer {}"),
                kotlin("class Use"),
            ],
            "I",
            "f",
            &["I.f(Integer)", "I.f(int)"],
        ),
        (
            "an array of a type argument",
            &[
                java("public interface I<T> { void f(T[] x); }"),
                kotlin("class C : I<Int> { override fun f(x: Array<Int>) {} }"),
            ],
            "C",
            "f",
            &["C.f(Array)"],
        ),
        (
            "a type argument that is a primitive in Kotlin",
            &[
                java("public interface I<T> { void f(T x); }"),
                kotlin("class C : I<Int> { override fun f(x: Int) {} }"),
            ],
            "C",
            "f",
            &["C.f(Int)"],
        ),
        (
            "the primitive overload alone",
            &[
                java("public interface I { void f(int x); void f(long x); }"),
                kotlin("abstract class C : I { override fun f(x: Int) {} }"),
            ],
            "C",
            "f",
            &["C.f(Int)", "I.f(long)"],
        ),
    ]);
}

#[test]
fn a_property_two_paths_reach_is_one_member() {
    // The private field of `A` hides the path through `A`, and `J` opens
    // another to the same property.
    let sources = Sources::new(&[
        java("public abstract class A implements K { private int x; }"),
        kotlin(
            "interface K { val x: Int }\ninterface J : K\n\
             fun f() { abstract class L : A(), J }",
        ),
    ]);
    let function = vlie_hir_queries::FunctionLoc::of_member(
        sources.db(),
        sources.file(1),
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
    );
    let local = sources.local(function, 0);
    let found = members_over_type_closure(sources.db(), local, "x", sources.file(1));
    assert_eq!(sources.show(found), ["K.x"]);
}

#[test]
fn an_inner_class_of_a_local_class_is_no_value() {
    let sources = Sources::new(&[kotlin(
        "open class Base { val N = 1 }\nfun f() { class L : Base() { inner class N } }",
    )]);
    let local = sources.local(sources.body(0, 1, 0), 0);
    let found = members_over_type_closure(sources.db(), local, "N", sources.file(0));
    assert_eq!(sources.show(found), ["Base.N"]);
}

#[test]
fn a_typealias_in_a_local_class_is_the_type_it_stands_for() {
    let sources = Sources::new(&[kotlin(
        "typealias F = (Int) -> Unit\n\
         open class B { open fun f(x: (Int) -> Unit) {}; open fun g(x: () -> Unit) {} }\n\
         class H { fun m() { class L : B() { override fun f(x: F) {}; fun g(x: F) {} } } }",
    )]);
    let local = sources.local(sources.body(0, 2, 0), 0);
    for (name, expected) in [("f", &["L.f(F)"][..]), ("g", &["B.g(() ->)", "L.g(F)"])] {
        let found = members_over_type_closure(sources.db(), local, name, sources.file(0));
        assert_eq!(sources.show_sorted(found), expected, "{name}");
    }
}

#[test]
fn a_context_parameter_is_part_of_what_an_override_repeats() {
    // kotlinc accepts all three classes, and `override` only in `M`.
    let sources = Sources::new(&[kotlin(
        "class A\nclass B\n\
         open class K { context(a: A) open fun c() {}\ncontext(a: B) open fun c() {} }\n\
         class L : K() { fun c() {} }\n\
         class M : K() { context(b: A) override fun c() {} }",
    )]);
    for (class, expected) in [
        ("K", &["K.c()", "K.c()"][..]),
        ("L", &["K.c()", "K.c()", "L.c()"]),
        ("M", &["K.c()", "M.c()"]),
    ] {
        let found =
            members_over_type_closure(sources.db(), sources.class(class), "c", sources.file(0));
        assert_eq!(sources.show_sorted(found), expected, "{class}");
    }
}
