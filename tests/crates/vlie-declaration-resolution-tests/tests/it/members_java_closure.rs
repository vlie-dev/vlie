// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members of a name a Java file reads over a class and its supertypes:
//! overriding against overloading, field hiding and diamonds (JLS 8.3, 8.4.2,
//! 8.4.8, 9.4.1). javac accepts or refuses each source as the case says.

use crate::member_support::{Sources, java, kotlin};
use vlie_declaration_resolution::members_over_type_closure;
use vlie_declaration_resolution::resolve::member_closure::members_over_type_closure_impl;

/// What a case asks: what it shows, the source, the class, the member name
/// and the members of the answer.
type Case<'a> = (&'a str, &'a str, &'a str, &'a str, &'a [&'a str]);

/// Check every case before failing, so one run shows all that differ.
fn check(cases: &[Case<'_>]) {
    let wrong: Vec<_> = cases
        .iter()
        .filter_map(|&(what, source, class, name, expected)| {
            let sources = Sources::new(&[java(source)]);
            let found = members_over_type_closure(
                sources.db(),
                sources.class(class),
                name,
                sources.file(0),
            );
            let found = sources.show_sorted(found);
            (found != expected).then(|| format!("{what}: expected {expected:?}, got {found:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn abstract_methods_of_unrelated_supertypes_stay_beside_each_other_at_any_depth() {
    // A class inherits the abstract method of its superclass and the one of an
    // interface its superclass doesn't implement, and neither overrides the
    // other (JLS 8.4.8). A call takes the more specific return type.
    check(&[
        (
            "both supertypes are direct",
            "abstract class A { public abstract Object f(); } interface I { String f(); } \
             abstract class D extends A implements I {}",
            "D",
            "f",
            &["A.f()", "I.f()"],
        ),
        (
            "the class method is deeper",
            "abstract class A { public abstract String f(); } abstract class B extends A {} \
             interface I { Object f(); } abstract class D extends B implements I {}",
            "D",
            "f",
            &["A.f()", "I.f()"],
        ),
        (
            "the interface method is deeper",
            "abstract class A { public abstract Object f(); } interface I { String f(); } \
             interface J extends I {} abstract class D extends A implements J {}",
            "D",
            "f",
            &["A.f()", "I.f()"],
        ),
        (
            "the superclass implements the interface, so its method overrides",
            "interface I { Object f(); } abstract class A implements I { \
             public abstract String f(); } abstract class D extends A implements I {}",
            "D",
            "f",
            &["A.f()"],
        ),
        (
            "a deeper abstract class method overrides both nearer interface methods",
            "interface I { Object f(); } interface J { Object f(); } \
             abstract class A implements I, J { public abstract String f(); } \
             abstract class B extends A {} abstract class D extends B implements I, J {}",
            "D",
            "f",
            &["A.f()"],
        ),
        (
            "the class's own method overrides all of them",
            "abstract class A { public abstract Object f(); } interface I { String f(); } \
             abstract class D extends A implements I { public abstract String f(); }",
            "D",
            "f",
            &["D.f()"],
        ),
    ]);
}

#[test]
fn a_package_private_member_is_not_inherited_through_another_package() {
    // JLS 8.2: a class of another package doesn't inherit it, so neither does
    // a class of the first package below that one.
    let sources = Sources::new(&[
        java(
            "package p; public class A { void f() {} int x; static void s() {} public void g() {} }",
        ),
        java("package q; public class B extends p.A {}"),
        java("package p; public class C extends q.B {}"),
        java("package p; public class D extends A {}"),
        java("package p; public class E extends D {}"),
    ]);
    let found = |class: &str, name: &str, enforce| {
        sources.show(members_over_type_closure_impl(
            sources.db(),
            sources.class(class),
            name,
            sources.file(2),
            enforce,
        ))
    };
    for class in ["q/B", "p/C"] {
        for name in ["f", "x", "s"] {
            assert!(found(class, name, true).is_empty(), "{name} of {class}");
        }
        assert_eq!(found(class, "g", true), ["p/A.g()"], "public, {class}");
        assert_eq!(
            found(class, "f", false),
            ["p/A.f()"],
            "to report it, {class}"
        );
    }
    for class in ["p/A", "p/D", "p/E"] {
        assert_eq!(found(class, "f", true), ["p/A.f()"], "{class}");
        assert_eq!(found(class, "x", true), ["p/A.x"], "{class}");
    }
}

#[test]
fn a_member_class_of_a_local_class_is_no_value() {
    // JLS 6.5.2, 6.5.6.1: `N` read as an expression is a variable.
    let sources = Sources::new(&[java(
        "class Base { int N; } \
         class Host { void f() { class L extends Base { class N {} int M; } } }",
    )]);
    let local = sources.local(sources.body(0, 1, 0), 0);
    for (name, expected) in [("N", "Base.N"), ("M", "L.M")] {
        let found = members_over_type_closure(sources.db(), local, name, sources.file(0));
        assert_eq!(sources.show(found), [expected], "{name}");
    }
}

#[test]
fn a_type_parameter_of_an_enclosing_class_erases_as_one_of_the_class() {
    // JLS 4.6, 8.4.2: `f(Object)` has the erasure of `f(T)`, and overrides it.
    check(&[
        (
            "unbounded",
            "class Outer<T> { class In { void f(T x) {} } \
             class Sub extends In { void f(Object x) {} } }",
            "Outer.Sub",
            "f",
            &["Outer.Sub.f(Object)"],
        ),
        (
            "bounded",
            "class Num {} class Outer<T extends Num> { class In { void f(T x) {} } \
             class Sub extends In { void f(Num x) {} } }",
            "Outer.Sub",
            "f",
            &["Outer.Sub.f(Num)"],
        ),
        (
            "a static member class doesn't see it, and `T` is a class",
            "class T {} class Outer<T> { static class In { void f(Object x) {} } \
             static class Sub extends In { void f(String x) {} } }",
            "Outer.Sub",
            "f",
            &["Outer.In.f(Object)", "Outer.Sub.f(String)"],
        ),
    ]);
}

#[test]
fn a_java_file_reads_a_kotlin_extension_with_its_receiver_as_a_parameter() {
    let sources = Sources::new(&[
        kotlin("class A\ninterface K { fun A.f() }"),
        java("class J implements K { public void f(A a) {} }"),
    ]);
    let found = |file| {
        sources.show(members_over_type_closure(
            sources.db(),
            sources.class("J"),
            "f",
            sources.file(file),
        ))
    };
    assert_eq!(found(1), ["J.f(A)"], "Java");
}

#[test]
fn a_method_hides_the_inherited_one_of_its_erased_signature_alone() {
    // JLS 8.4.2, 8.4.8.1, 8.4.9.
    check(&[
        (
            "the same parameter",
            "class B { void f(int a) {} } class S extends B { void f(int b) {} }",
            "S",
            "f",
            &["S.f(int)"],
        ),
        (
            "another primitive",
            "class B { void f(int a) {} } class S extends B { void f(long a) {} }",
            "S",
            "f",
            &["B.f(int)", "S.f(long)"],
        ),
        (
            "another number of parameters",
            "class B { void f(int a) {} } class S extends B { void f() {} void f(int a, int b) {} }",
            "S",
            "f",
            &["B.f(int)", "S.f()", "S.f(int, int)"],
        ),
        (
            "a primitive and its wrapper",
            "class B { void f(int a) {} } class S extends B { void f(Integer a) {} }",
            "S",
            "f",
            &["B.f(int)", "S.f(Integer)"],
        ),
        (
            "type arguments erase",
            "class L<T> {} class B { void f(L<String> a) {} } class S extends B { void f(L a) {} }",
            "S",
            "f",
            &["S.f(L)"],
        ),
        (
            "every primitive",
            "class B { void f(boolean a, byte b, short c, int d, long e, char f, float g, double h) {} } \
             class S extends B { void f(boolean a, byte b, short c, int d, long e, char f, float g, double h) {} }",
            "S",
            "f",
            &["S.f(boolean, byte, short, int, long, char, float, double)"],
        ),
        (
            "array dimensions",
            "class B { void f(int[] a) {} void g(int[][] a) {} } \
             class S extends B { void f(int[][] a) {} void g(int[]... a) {} }",
            "S",
            "f",
            &["B.f(int[])", "S.f(int[][])"],
        ),
        (
            "variable arity is an array",
            "class B { void g(int[][] a) {} } class S extends B { void g(int[]... a) {} }",
            "S",
            "g",
            &["S.g(int[][])"],
        ),
        (
            "a static method hides a static one",
            "class B { static void f(int a) {} } class S extends B { static void f(int a) {} }",
            "S",
            "f",
            &["S.f(int)"],
        ),
        (
            "the nearest override of three",
            "class A { void f() {} } class B extends A { void f() {} } class S extends B {}",
            "S",
            "f",
            &["B.f()"],
        ),
        (
            "a name nothing declares",
            "class B { void f() {} } class S extends B {}",
            "S",
            "g",
            &[],
        ),
    ]);
}

#[test]
fn a_type_variable_keys_by_its_first_bound_whatever_its_name() {
    check(&[
        (
            "two letters",
            "class B { <T> void f(T a) {} } class S extends B { <U> void f(U a) {} }",
            "S",
            "f",
            &["S.f(U)"],
        ),
        (
            "unbounded is Object",
            "class B { <T> void f(T a) {} } class S extends B { void f(Object a) {} }",
            "S",
            "f",
            &["S.f(Object)"],
        ),
        (
            "the first of two bounds",
            "class N {} interface I {} class B { <T extends N & I> void f(T a) {} } \
             class S extends B { void f(N a) {} }",
            "S",
            "f",
            &["S.f(N)"],
        ),
        (
            "the second bound isn't the erasure",
            "class N {} interface I {} class B { <T extends N & I> void f(T a) {} } \
             class S extends B { void f(I a) {} }",
            "S",
            "f",
            &["B.f(T)", "S.f(I)"],
        ),
        (
            "through another variable",
            "class N {} class B { <T extends N, U extends T> void f(U a) {} } \
             class S extends B { void f(N a) {} }",
            "S",
            "f",
            &["S.f(N)"],
        ),
        (
            "an array of a variable",
            "class N {} class B { <T extends N> void f(T[] a) {} } \
             class S extends B { void f(N[] a) {} }",
            "S",
            "f",
            &["S.f(N[])"],
        ),
        (
            "the method's variable hides the class's",
            "class N {} class B<T> { <T extends N> void f(T a) {} } \
             class S extends B<String> { void f(String a) {} }",
            "S",
            "f",
            &["B.f(T)", "S.f(String)"],
        ),
        (
            "a bound that leads back to its variable ends",
            "class B { <T extends U, U extends T> void f(T a) {} } \
             class S extends B { void f(Object a) {} }",
            "S",
            "f",
            &["S.f(Object)"],
        ),
        (
            "a class bound that leads back to its variable ends",
            "class B<T extends U, U extends T> { void f(T a) {} } \
             class S extends B { void f(Object a) {} }",
            "S",
            "f",
            &["S.f(Object)"],
        ),
    ]);
}

#[test]
fn type_arguments_substitute_through_the_supertypes() {
    let generic = |sub: &str| {
        format!(
            "class N {{}} class M extends N {{}} class L<T> {{}} \
             class A<K, V extends N> {{ void f(K a) {{}} void g(V a) {{}} void h(K[] a) {{}} }} \
             {sub}"
        )
    };
    for (what, sub, name, expected) in [
        (
            "an argument",
            "class S extends A<N, M> { void f(N a) {} }",
            "f",
            &["S.f(N)"][..],
        ),
        (
            "the other argument",
            "class S extends A<N, M> { void f(M a) {} }",
            "f",
            &["A.f(K)", "S.f(M)"],
        ),
        (
            "the second argument",
            "class S extends A<N, M> { void g(M a) {} }",
            "g",
            &["S.g(M)"],
        ),
        (
            "swapped on the way",
            "class B<X extends N, Y> extends A<Y, X> {} \
             class S extends B<M, N> { void f(N a) {} }",
            "f",
            &["S.f(N)"],
        ),
        (
            "a parameterized argument",
            "class B<U> extends A<L<U>, N> {} class S extends B<M> { void f(L<M> a) {} }",
            "f",
            &["S.f(L)"],
        ),
        (
            "an array argument",
            "class B<U> extends A<U[], N> {} class S extends B<M> { void f(M[] a) {} }",
            "f",
            &["S.f(M[])"],
        ),
        (
            "a primitive array argument",
            "class S extends A<int[], N> { void h(int[][] a) {} }",
            "h",
            &["S.h(int[][])"],
        ),
        (
            "an array of the argument",
            "class S extends A<N, M> { void h(N[] a) {} }",
            "h",
            &["S.h(N[])"],
        ),
        (
            "a raw superclass erases to the bounds",
            "class S extends A { void f(Object a) {} void g(N a) {} }",
            "g",
            &["S.g(N)"],
        ),
        (
            "a raw superclass erases an unbounded parameter to Object",
            "class S extends A { void f(Object a) {} }",
            "f",
            &["S.f(Object)"],
        ),
        (
            "a subclass parameter erases to its own bound",
            "class S<T extends M> extends A<T, T> { void f(M a) {} }",
            "f",
            &["A.f(K)", "S.f(M)"],
        ),
    ] {
        let source = generic(sub);
        check(&[(what, &source, "S", name, expected)]);
    }
}

#[test]
fn an_enclosing_type_argument_erases_to_its_bound() {
    // The argument `T` of `In<T>` is the parameter of `Outer`.
    check(&[(
        "a bounded parameter of the enclosing class",
        "class N {} class Outer<T extends N> { class In<U> { void f(U a) {} } \
         class S extends In<T> { void f(T a) {} } }",
        "Outer.S",
        "f",
        &["Outer.S.f(T)"],
    )]);
}

#[test]
fn a_parameter_class_keys_by_its_qualified_name() {
    let sources = Sources::new(&[
        java("package a; public class Arg { public static class In {} }"),
        java("package b; public class Arg { public static class In {} }"),
        java(
            "package p; import a.Arg; public class B { public void f(Arg x) {} public void g(Arg.In x) {} }",
        ),
        java(
            "package p; import b.Arg; public class S extends B { public void f(Arg x) {} public void g(a.Arg.In x) {} }",
        ),
    ]);
    let found = |name| {
        sources.show_sorted(members_over_type_closure(
            sources.db(),
            sources.class("p/S"),
            name,
            sources.file(3),
        ))
    };
    assert_eq!(found("f"), ["p/B.f(Arg)", "p/S.f(Arg)"], "two classes");
    assert_eq!(found("g"), ["p/S.g(In)"], "one class written two ways");
}

#[test]
fn a_field_hides_those_above_it_on_its_own_path() {
    // JLS 8.3: whatever the field's access or type, and no method hides it.
    check(&[
        (
            "a nearer field",
            "class B { int x; } class S extends B { String x; }",
            "S",
            "x",
            &["S.x"],
        ),
        (
            "a private field hides the one above it",
            "class A { int x; } class B extends A { private int x; } class S extends B {}",
            "S",
            "x",
            &[],
        ),
        (
            "a private field of the class itself",
            "class B { int x; } class S extends B { private int x; }",
            "S",
            "x",
            &["S.x"],
        ),
        (
            "an inherited private field",
            "class B { private int x; } class S extends B {}",
            "S",
            "x",
            &[],
        ),
        (
            "a method hides no field and no field a method",
            "class B { int x; void y() {} } class S extends B { void x() {} int y; }",
            "S",
            "x",
            &["B.x", "S.x()"],
        ),
        (
            "two interfaces make the name ambiguous",
            "interface I { int x = 1; } interface J { int x = 2; } class S implements I, J {}",
            "S",
            "x",
            &["I.x", "J.x"],
        ),
        (
            "one field two paths reach",
            "interface I { int x = 1; } interface J extends I {} interface K extends I {} \
             class S implements J, K {}",
            "S",
            "x",
            &["I.x"],
        ),
        (
            "hidden on one path and open on another",
            "interface I { int x = 1; } interface J extends I { int x = 2; } \
             interface K extends I {} class S implements J, K {}",
            "S",
            "x",
            &["I.x", "J.x"],
        ),
        (
            "the field of an enum constant",
            "enum E { A, B; static int A2; }",
            "E",
            "A",
            &["E.A"],
        ),
    ]);
}

#[test]
fn a_class_method_wins_over_an_interface_method_of_its_signature() {
    // JLS 8.4.8: a concrete method of the superclass, at any depth.
    check(&[
        (
            "at the same depth",
            "class B { public void f() {} } interface I { default void f() {} } \
             class S extends B implements I {}",
            "S",
            "f",
            &["B.f()"],
        ),
        (
            "the class method is deeper",
            "class A { public void f() {} } class B extends A {} interface I { default void f() {} } \
             class S extends B implements I {}",
            "S",
            "f",
            &["A.f()"],
        ),
        (
            "the interface method is deeper",
            "class B { public void f() {} } interface I { void f(); } interface J extends I {} \
             class S extends B implements J {}",
            "S",
            "f",
            &["B.f()"],
        ),
        (
            "another signature stays",
            "class B { public void f() {} } interface I { default void f(int a) {} } \
             class S extends B implements I {}",
            "S",
            "f",
            &["B.f()", "I.f(int)"],
        ),
        (
            "a deeper class method replaces only the matching interface overload",
            "class A { public void f(int x) {} } class B extends A {} \
             interface I { void f(int x); void f(); } abstract class S extends B implements I {}",
            "S",
            "f",
            &["A.f(int)", "I.f()"],
        ),
        (
            "over two interfaces",
            "class A { public void f() {} } class B extends A {} interface I { void f(); } \
             interface J { void f(); } class S extends B implements I, J {}",
            "S",
            "f",
            &["A.f()"],
        ),
    ]);
}

#[test]
fn an_interface_method_overrides_the_one_of_its_superinterface_alone() {
    check(&[
        (
            "a diamond",
            "interface I { void f(); } interface J extends I {} interface K extends I {} \
             abstract class S implements J, K {}",
            "S",
            "f",
            &["I.f()"],
        ),
        (
            "an override on one side of a diamond",
            "interface I { void f(); } interface J extends I { default void f() {} } \
             interface K extends I {} class S implements J, K {}",
            "S",
            "f",
            &["J.f()"],
        ),
        (
            "both the interface and its superinterface are direct",
            "interface I { void f(); } interface J extends I { void f(); } \
             abstract class S implements I, J {}",
            "S",
            "f",
            &["J.f()"],
        ),
        (
            "an override deeper than what it overrides",
            "interface I { void f(); } interface J extends I { void f(); } interface K extends J {} \
             abstract class S implements I, K {}",
            "S",
            "f",
            &["J.f()"],
        ),
        (
            "unrelated interfaces",
            "interface I { void f(); } interface J { void f(); } abstract class S implements I, J {}",
            "S",
            "f",
            &["I.f()", "J.f()"],
        ),
        (
            "unrelated interfaces at different depths",
            "interface I { void f(); } interface J { void f(); } interface K extends J {} \
             abstract class S implements I, K {}",
            "S",
            "f",
            &["I.f()", "J.f()"],
        ),
        (
            "a static method belongs to its interface",
            "interface I { static void f() {} } interface J extends I {} class S implements J {}",
            "S",
            "f",
            &[],
        ),
        (
            "the interface itself has it",
            "interface I { static void f() {} }",
            "I",
            "f",
            &["I.f()"],
        ),
        (
            "a private method isn't inherited",
            "interface I { private void f() {} } class S implements I {}",
            "S",
            "f",
            &[],
        ),
    ]);
}

#[test]
fn an_interface_has_the_public_methods_of_object() {
    // JLS 9.2.
    let sources = Sources::new(&[
        java(
            "package java.lang; public class Object { public boolean equals(Object o) { return true; } \
             protected void finalize() {} private static void registerNatives() {} \
             public static void s() {} }",
        ),
        java("package p; public interface I {}"),
        java("package p; public interface J { boolean equals(Object o); }"),
        java("package p; public class C {}"),
    ]);
    let found = |class: &str, name| {
        sources.show(members_over_type_closure(
            sources.db(),
            sources.class(class),
            name,
            sources.file(1),
        ))
    };
    assert_eq!(found("p/I", "equals"), ["java.lang/Object.equals(Object)"]);
    assert_eq!(found("p/J", "equals"), ["p/J.equals(Object)"]);
    for name in ["finalize", "s", "registerNatives"] {
        assert!(found("p/I", name).is_empty(), "{name} of an interface");
    }
    assert_eq!(found("p/C", "finalize"), ["java.lang/Object.finalize()"]);
    assert_eq!(found("p/C", "s"), ["java.lang/Object.s()"]);
    assert!(found("p/C", "registerNatives").is_empty());
}

#[test]
fn a_cycle_of_supertypes_ends() {
    check(&[
        (
            "two classes",
            "class A extends B { void f() {} } class B extends A { void f(int a) {} }",
            "A",
            "f",
            &["A.f()", "B.f(int)"],
        ),
        (
            "two interfaces",
            "interface I extends J { void f(); } interface J extends I {} \
             abstract class S implements J, I {}",
            "S",
            "f",
            &["I.f()"],
        ),
    ]);
}

#[test]
fn a_local_and_an_anonymous_class_follow_the_rules_of_any_class() {
    let sources = Sources::new(&[java(
        "class N {} class B<T> { void f(T a) {} int x; private int y; void g(T a) {} } \
         class H<E extends N> { <M> void m() { \
         class L extends B<E> { void f(N a) {} String x; private int z; } \
         Object o = new B<M>() { void f(Object a) {} int w; }; \
         enum K { C; static int s; } } }",
    )]);
    let method = sources.body(0, 2, 0);
    let local = sources.local(method, 0);
    let anonymous = sources.anonymous(method, 0);
    let constants = sources.local(method, 1);
    for (class, name, expected) in [
        (local, "f", &["L.f(N)"][..]),
        (local, "g", &["B.g(T)"]),
        (local, "x", &["L.x"]),
        (local, "z", &["L.z"]),
        (local, "y", &[]),
        (anonymous, "f", &["anonymous.f(Object)"]),
        (anonymous, "w", &["anonymous.w"]),
        (anonymous, "x", &["B.x"]),
        (constants, "C", &["K.C"]),
        (constants, "s", &["K.s"]),
    ] {
        let found = members_over_type_closure(sources.db(), class, name, sources.file(0));
        assert_eq!(sources.show(found), expected, "{name}");
    }
}

#[test]
fn the_instance_scope_leaves_out_static_values_before_hiding() {
    use vlie_declaration_resolution::resolve::member_closure::members_over_type_closure_instance;
    let sources = Sources::new(&[java(
        "class B { int x; } class S extends B { static int x; static int y; static void y() {} } \
         enum E { A; int a; } \
         class H { void m() { class L extends B { static int x; } enum K { C; } } }",
    )]);
    let method = sources.body(0, 3, 0);
    for (class, name, any, instance) in [
        (sources.class("S"), "x", &["S.x"][..], &["B.x"][..]),
        (sources.class("S"), "y", &["S.y", "S.y()"], &["S.y()"]),
        (sources.class("E"), "A", &["E.A"], &[]),
        (sources.class("E"), "a", &["E.a"], &["E.a"]),
        (sources.local(method, 0), "x", &["L.x"], &["B.x"]),
        (sources.local(method, 1), "C", &["K.C"], &[]),
    ] {
        let (db, file) = (sources.db(), sources.file(0));
        let found = members_over_type_closure_impl(db, class, name, file, true);
        assert_eq!(sources.show_sorted(found), any, "any {name}");
        let found = members_over_type_closure_instance(db, class, name, file, true);
        assert_eq!(sources.show_sorted(found), instance, "instance {name}");
    }
}

#[test]
fn a_type_argument_of_an_enclosing_class_substitutes() {
    // JLS 8.1.3, 8.4.2: an inner class inherited as a member of `Outer<String>`
    // has `String` for the parameter of `Outer`.
    let outer = "class Arg {} class Outer<T> { class In { void f(T a) {} } class Sub extends In {} \
                 class Box<U> { void f(U a) {} } class Arged extends Box<T> {} } ";
    let cases = [
        (
            "written in the clause",
            "class S extends Outer<Arg>.In { void f(Arg a) {} }",
            "S",
            &["S.f(Arg)"][..],
        ),
        (
            "its bound is another signature",
            "class S extends Outer<Arg>.In { void f(Object a) {} }",
            "S",
            &["Outer.In.f(T)", "S.f(Object)"],
        ),
        (
            "through a superclass in the same class",
            "class S extends Outer<Arg>.Sub { void f(Arg a) {} }",
            "S",
            &["S.f(Arg)"],
        ),
        (
            "as an argument of a superclass",
            "class S extends Outer<Arg>.Arged { void f(Arg a) {} }",
            "S",
            &["S.f(Arg)"],
        ),
        (
            "given by the superclass of the class around",
            "class Other extends Outer<Arg> { class S extends In { void f(Arg a) {} } }",
            "Other.S",
            &["Other.S.f(Arg)"],
        ),
        (
            "given further up",
            "class Mid<V> extends Outer<V> {} \
             class Other extends Mid<Arg> { class S extends In { void f(Arg a) {} } }",
            "Other.S",
            &["Other.S.f(Arg)"],
        ),
        (
            "the parameter of the class around",
            "class Other<V extends Arg> { class S extends Outer<V>.In { void f(Arg a) {} } }",
            "Other.S",
            &["Other.S.f(Arg)"],
        ),
        (
            "a raw class around",
            "class S extends Outer.In { void f(Object a) {} }",
            "S",
            &["S.f(Object)"],
        ),
    ];
    let sources: Vec<_> = cases
        .iter()
        .map(|(_, source, ..)| format!("{outer}{source}"))
        .collect();
    let cases: Vec<_> = cases
        .iter()
        .zip(&sources)
        .map(|(&(what, _, class, expected), source)| (what, source.as_str(), class, "f", expected))
        .collect();
    check(&cases);
}

#[test]
fn a_local_class_gives_an_enclosing_class_its_arguments() {
    let sources = Sources::new(&[java(
        "class Arg {} class Outer<T> { class In { void f(T a) {} void g(T a) {} } } \
         class H { void m() { class L extends Outer<Arg>.In { void f(Arg a) {} void g(Object a) {} } } }",
    )]);
    let local = sources.local(sources.body(0, 2, 0), 0);
    for (name, expected) in [
        ("f", &["L.f(Arg)"][..]),
        ("g", &["L.g(Object)", "Outer.In.g(T)"]),
    ] {
        let found = members_over_type_closure(sources.db(), local, name, sources.file(0));
        assert_eq!(sources.show_sorted(found), expected, "{name}");
    }
}

#[test]
fn a_kotlin_type_parameter_erases_to_its_class_bound() {
    // kotlinc writes `<T extends N & I>` whatever the order of the bounds.
    let sources = Sources::new(&[
        kotlin(
            "interface I\nopen class N\nopen class K {\n\
             open fun <T> f(a: T) where T : I, T : N {}\n\
             open fun <T> g(a: T) where T : N, T : I {}\n\
             open fun <T> h(a: T) where T : I, T : Comparable<T> {} }",
        ),
        java(
            "class J extends K { public void f(N a) {} public void g(N a) {} public void h(I a) {} } \
             class M extends K { public void f(I a) {} public void g(I a) {} }",
        ),
    ]);
    for (class, name, expected) in [
        ("J", "f", &["J.f(N)"][..]),
        ("J", "g", &["J.g(N)"]),
        ("J", "h", &["J.h(I)"]),
        ("M", "f", &["K.f(T)", "M.f(I)"]),
        ("M", "g", &["K.g(T)", "M.g(I)"]),
    ] {
        let found =
            members_over_type_closure(sources.db(), sources.class(class), name, sources.file(1));
        assert_eq!(sources.show_sorted(found), expected, "{class}.{name}");
    }
}

#[test]
fn a_java_file_reads_kotlin_context_parameters_as_the_first_ones() {
    let sources = Sources::new(&[
        kotlin(
            "class A\nclass B\nopen class K {\n\
             context(a: A) open fun c() {}\n\
             context(a: A) open fun B.r(x: Int) {} }",
        ),
        java(
            "class J extends K { public void c(A a) {} public void r(A a, B b, int x) {} } \
             class M extends K { public void c() {} public void r(B b, A a, int x) {} }",
        ),
    ]);
    for (class, name, expected) in [
        ("J", "c", &["J.c(A)"][..]),
        ("J", "r", &["J.r(A, B, int)"]),
        ("M", "c", &["K.c()", "M.c()"]),
        ("M", "r", &["K.B.r(Int)", "M.r(B, A, int)"]),
    ] {
        let found =
            members_over_type_closure(sources.db(), sources.class(class), name, sources.file(1));
        assert_eq!(sources.show_sorted(found), expected, "{class}.{name}");
    }
}
