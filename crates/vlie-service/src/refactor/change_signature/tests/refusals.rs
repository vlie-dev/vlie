// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// The declarations whose parameters something besides their calls fixes
/// offer no rewrite at all.
#[test]
fn a_fixed_signature_offers_nothing() {
    for (name, source, at) in [
        (
            "A.java",
            "class B { void f(int a, int b) {} } class C extends B { void f(int a, int b) {} }",
            "a, ",
        ),
        (
            "A.java",
            "class C extends B { void f(int a, int b) {} } class B { void f(int a, int b) {} }",
            "a, ",
        ),
        (
            "A.java",
            "class A implements I { public void f(int a, int b) {} } interface I { void f(int a, int b); }",
            "a, ",
        ),
        (
            "A.java",
            "class A { public void f(int a, int b) {} } interface I { void f(int a, int b); } class B extends A implements I {}",
            "a, ",
        ),
        ("A.java", "interface I { void f(int a, int b); }", "a, "),
        (
            "A.java",
            "class A extends Missing { void f(int a, int b) {} }",
            "a, ",
        ),
        (
            "A.java",
            "class A { @Override void f(int a, int b) {} }",
            "a, ",
        ),
        ("A.java", "class A { native void f(int a, int b); }", "a, "),
        (
            "A.java",
            "class A { public static void main(String[] a) {} }",
            "a) {}",
        ),
        (
            "A.java",
            "class A { private void readObject(java.io.ObjectInputStream a) {} }",
            "a) {}",
        ),
        ("A.java", "class A { A(int a, int b) {} }", "a, "),
        (
            "A.java",
            "class A { java.util.Comparator<String> c = (a, b) -> 0; }",
            "a, ",
        ),
        ("A.java", "class A { void f(int a, int b { } }", "a, "),
        (
            "a.kt",
            "open class B { open fun f(a: Int, b: Int) {} }\nclass C : B() { override fun f(a: Int, b: Int) {} }",
            "a: ",
        ),
        (
            "a.kt",
            "class A { operator fun plus(a: Int) = this }",
            "a: ",
        ),
        ("a.kt", "infix fun Int.f(a: Int) = this", "a: "),
        ("a.kt", "external fun f(a: Int, b: Int)", "a: "),
        ("a.kt", "expect fun f(a: Int, b: Int)", "a: "),
        ("a.kt", "context(c: String) fun f(a: Int, b: Int) {}", "a: "),
        ("a.kt", "fun interface I { fun f(a: Int, b: Int) }", "a: "),
        ("a.kt", "fun main(a: Array<String>) {}", "a: "),
        ("a.kt", "class A(a: Int, b: Int)", "a: "),
        ("a.kt", "fun g() { fun f(a: Int, b: Int) {} }", "a: "),
        ("a.kt", "val f = fun(a: Int, b: Int) {}", "a: "),
        (
            "a.kt",
            "fun f(b: (a: Int, c: Int) -> Unit) { b(1, 2) }",
            "a: ",
        ),
    ] {
        assert_eq!(titles(name, source, at), <[&str; 0]>::default(), "{source}");
    }
}

#[test]
fn a_used_parameter_is_not_removed() {
    let moves = ["Move parameter 'a' right"];
    for body in [
        "{ return a; }",
        "{ a = 1; return 1; }",
        "{ Runnable r = () -> System.out.println(a); return 1; }",
        "{ return new Object() { int g() { return a; } }.g(); }",
    ] {
        let source = format!("class A {{ int f(int a, int b) {body} }}");
        assert_eq!(titles("A.java", &source, "a, "), moves, "{source}");
    }
    for body in [
        "= a",
        "{ println(\"$a\") }",
        "= b.also { a }",
        "{ missing { a } }",
    ] {
        let source = format!("fun f(a: Int, b: Int) {body}");
        assert_eq!(titles("a.kt", &source, "a: "), moves, "{source}");
    }
    // A removed argument would no longer give the type argument.
    assert_eq!(
        titles(
            "a.kt",
            "fun <T> f(a: T, b: Int): List<T> = listOf()",
            "a: T"
        ),
        moves
    );
    // An abstract method has no body that could use it.
    assert_eq!(
        titles(
            "A.java",
            "abstract class A { abstract void f(int a, int b); }",
            "a, "
        ),
        moves
    );
}

#[test]
fn the_offer_depends_on_the_place_in_the_list() {
    let source = "class A { void f(int a, int b, int... c) {} }";
    let of = |at| titles("A.java", source, at);
    assert_eq!(
        of("a, "),
        ["Remove unused parameter 'a'", "Move parameter 'a' right"]
    );
    assert_eq!(
        of("int b"),
        ["Remove unused parameter 'b'", "Move parameter 'b' left"]
    );
    assert_eq!(of("c) {}"), ["Remove unused parameter 'c'"]);
    assert_eq!(of("f("), <[&str; 0]>::default());
    assert_eq!(of(" {} }"), <[&str; 0]>::default());
}

/// Only a call has arguments to change, and a method reference is none.
#[test]
fn a_use_that_is_no_call_is_refused() {
    for (name, source, at) in [
        (
            "A.java",
            "class A { static void f(String a, int b) {} java.util.function.BiConsumer<String, Integer> c = A::f; }",
            "a, ",
        ),
        ("a.kt", "fun f(a: Int, b: Int) {}\nval c = ::f", "a: "),
        (
            "A.java",
            "class A { void f(String a, int b) {} }\n// file: u.kt\nval c = A::f",
            "a, ",
        ),
    ] {
        for title in [REMOVE, RIGHT] {
            refused(name, source, at, title, &Refusal::NotACall);
        }
    }
    // Kotlin writes these calls of Java methods without arguments.
    for (method, usage) in [
        ("int get(int a) { return 1; }", "x[1]"),
        (
            "void setSize(int a) {} int getSize() { return 1; }",
            "x.size = 1",
        ),
    ] {
        refused(
            "A.java",
            &format!(
                "public class A {{ public {method} }}\n// file: u.kt\nfun g(x: A) {{ {usage} }}"
            ),
            "a) {",
            REMOVE,
            &Refusal::NotACall,
        );
    }
}

#[test]
fn a_taken_signature_is_refused() {
    for (name, source, at, title, reason) in [
        (
            "A.java",
            "class A { void f(int a, String b) {} void f(String b) {} }",
            "a, ",
            REMOVE,
            Refusal::SignatureTaken,
        ),
        (
            "A.java",
            "class A { void f(int a, String b) {} void f(String b, int a) {} }",
            "a, ",
            RIGHT,
            Refusal::SignatureTaken,
        ),
        (
            "A.java",
            "record A(int size) { int size(int a) { return 1; } }",
            "a) {",
            REMOVE,
            Refusal::SignatureTaken,
        ),
        (
            "a.kt",
            "fun f(a: Int, b: String) {}\nfun f(b: String) {}",
            "a: Int",
            REMOVE,
            Refusal::SignatureTaken,
        ),
        (
            "a.kt",
            "fun f(a: Int) {}\n// file: b.kt\nfun f() {}",
            "a: Int",
            REMOVE,
            Refusal::SignatureTaken,
        ),
        (
            "a.kt",
            "class A { val size = 1\n fun getSize(a: Int) = 1 }",
            "a: Int",
            REMOVE,
            Refusal::SignatureTaken,
        ),
        (
            "A.java",
            "class A extends B { void f(int a, String b) {} } class B { void f(String b) {} }",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
        (
            "A.java",
            "class A { void f(int a, String b) {} } class B extends A { void f(String b) {} }",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
        (
            "A.java",
            "class A extends B<String> { void f(int a, String b) {} } class B<T> { void f(T b) {} }",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
        // The edited function's own type variable can stand for any type too.
        (
            "A.java",
            "class A<T> { void f(int a, T b) {} } class B extends A<String> { void f(String b) {} }",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
        (
            "A.java",
            "class A<T> { void f(int a, T[] b) {} } class B extends A<String> { void f(String[] b) {} }",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
        // A class file writes its type variables in a form of its own.
        (
            "A.java",
            "abstract class A implements Comparable<String> { public int compareTo(int a, String b) { return 0; } }",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
        // Neither overrides the other, and both erase to `f(Object)`.
        (
            "A.java",
            "class A extends B<String> { void f(int a, Object b) {} } class B<T> { void f(T b) {} }",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
        // A class can implement one by the other.
        (
            "A.java",
            "class A { public void f(int a, String b) {} } interface I<T> { void f(T b); }
abstract class C extends A implements I<String> {}",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
        // Whether `Missing` is a `String` isn't known.
        (
            "A.java",
            "class A extends B<Missing> { void f(int a, String b) {} } class B<T> { void f(T b) {} }",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
        (
            "a.kt",
            "val size = 1\nfun getSize(a: Int) = 1",
            "a: Int",
            REMOVE,
            Refusal::SignatureTaken,
        ),
        (
            "a.kt",
            "val String.size get() = 1\nfun String.getSize(a: Int) = 1",
            "a: Int",
            REMOVE,
            Refusal::SignatureTaken,
        ),
        (
            "A.java",
            "class A { public boolean equals(int a, Object b) { return true; } }",
            "a, ",
            REMOVE,
            Refusal::WouldOverride,
        ),
    ] {
        refused(name, source, at, title, &reason);
    }
    // The accessor of an extension property takes the receiver.
    check(
        "a.kt",
        "val String.size get() = 1\nfun getSize(a: Int) = 1",
        "a: Int",
        REMOVE,
        "val String.size get() = 1\nfun getSize() = 1",
    );
}

/// A type variable stands for the argument the subclass gives it, and not
/// for any type.
#[test]
fn a_generic_relative_takes_another_overload() {
    for (removed, kept) in [
        (
            "class A extends B<String> { void f(int a, Integer b) {} } class B<T> { void f(T b) {} }",
            "class A extends B<String> { void f(Integer b) {} } class B<T> { void f(T b) {} }",
        ),
        (
            "class A<T> { void f(int a, T b) {} } class B extends A<String> { void f(Integer b) {} }",
            "class A<T> { void f(T b) {} } class B extends A<String> { void f(Integer b) {} }",
        ),
        (
            "class A extends B { void f(int a, String b) {} } class B<T> { void f(T b) {} }",
            "class A extends B { void f(String b) {} } class B<T> { void f(T b) {} }",
        ),
        (
            "class A extends B { <T> void f(int a, T b) {} } class B { void f(String b) {} }",
            "class A extends B { <T> void f(T b) {} } class B { void f(String b) {} }",
        ),
    ] {
        check("A.java", removed, "a, ", REMOVE, kept);
    }
}

/// Kotlin has no suspending function beside one that isn't.
#[test]
fn a_suspending_relative_takes_no_signature_of_another_function() {
    let class = "abstract class A : I { suspend fun f(a: Int, b: String) {} }";
    for relative in [
        "interface I { fun f(b: String) }",
        "interface I { suspend fun f(b: String) }",
    ] {
        let source = format!("{relative}\n{class}");
        refused("a.kt", &source, "a: Int", REMOVE, &Refusal::WouldOverride);
    }
    let kept =
        "interface I { fun f(b: Int) }\nabstract class A : I { suspend fun f(b: String) {} }";
    let source = format!("interface I {{ fun f(b: Int) }}\n{class}");
    check("a.kt", &source, "a: Int", REMOVE, kept);
}

/// An interface of Kotlin has the members of `Any` too.
#[test]
fn a_kotlin_interface_takes_no_signature_of_any() {
    for source in [
        "interface A { fun equals(a: Int, b: Any?) = true }",
        "interface A { fun hashCode(a: Int) = 1 }",
    ] {
        refused("a.kt", source, "a: Int", REMOVE, &Refusal::WouldOverride);
    }
    let kept = "interface A { fun equals(b: String) = true }";
    let source = "interface A { fun equals(a: Int, b: String) = true }";
    check("a.kt", source, "a: Int", REMOVE, kept);
}

#[test]
fn a_call_that_could_mean_another_overload_is_refused() {
    let reason = Refusal::OtherOverload("f".into());
    refused(
        "A.java",
        "class A { void f(int a, long b) {} void f(Object b) {} void g() { f(1, 2L); } }",
        "a, ",
        REMOVE,
        &reason,
    );
    refused(
        "a.kt",
        "fun f(a: Int, b: Long) {}\nfun f(b: Any, c: Int = 1) {}\nfun g() { f(1, 2L) }",
        "a: Int",
        REMOVE,
        &reason,
    );
    check(
        "A.java",
        "class A { void f(int a, long b) {} void f() {} void g() { f(1, 2L); f(); } }",
        "a, ",
        REMOVE,
        "class A { void f(long b) {} void f() {} void g() { f(2L); f(); } }",
    );
}

/// The function would take a call that names another overload now.
#[test]
fn a_call_of_another_overload_must_not_move_to_the_changed_function() {
    let reason = Refusal::OtherOverload("f".into());
    for (name, source, at, title) in [
        (
            "A.java",
            "class A { void f(int a, String b) {} void f(Object b) {} void g() { f(\"x\"); } }",
            "a, ",
            REMOVE,
        ),
        (
            "A.java",
            "class A { void f(int a, String b) {} void f(Object a, Object b) {} void g() { f(\"x\", 1); } }",
            "a, ",
            RIGHT,
        ),
        (
            "A.java",
            "class A extends B { void f(int a, String b) {} void g() { f(\"x\"); } } class B { void f(Object b) {} }",
            "a, ",
            REMOVE,
        ),
        (
            "a.kt",
            "fun f(a: Int, b: String) {}\nfun f(b: Any) {}\nfun g() { f(\"x\") }",
            "a: Int",
            REMOVE,
        ),
        (
            "a.kt",
            "fun f(a: Int, b: String) {}\nfun f(b: Any) {}\n// file: U.java\nclass U { void g() { AKt.f(\"x\"); } }",
            "a: Int",
            REMOVE,
        ),
    ] {
        refused(name, source, at, title, &reason);
    }
    // No call passes as many arguments as the changed function takes.
    check(
        "A.java",
        "class A { void f(int a, String b) {} void f(Object b, int c, int d) {} void g() { f(\"x\", 1, 2); } }",
        "a, ",
        REMOVE,
        "class A { void f(String b) {} void f(Object b, int c, int d) {} void g() { f(\"x\", 1, 2); } }",
    );
}

/// `kotlinc` compares a function with the constructors of the class of its
/// name (`FirConflictsHelpers.kt`).
#[test]
fn a_kotlin_function_must_not_repeat_a_constructor() {
    for source in [
        "class Foo\nfun Foo(a: Int): Foo = Foo()",
        "fun Foo(a: Int): Foo = Foo()\n// file: b.kt\nclass Foo()",
        "class Foo(val x: String)\nfun Foo(a: Int, x: String): Foo = Foo(x)",
        "class A { class Foo\n fun Foo(a: Int): Foo = Foo() }",
    ] {
        refused("a.kt", source, "a: Int", REMOVE, &Refusal::SignatureTaken);
    }
    for (before, after) in [
        (
            "class Foo(val x: String)\nfun Foo(a: Int) = 1",
            "class Foo(val x: String)\nfun Foo() = 1",
        ),
        (
            "class Foo private constructor()\nfun Foo(a: Int) = 1",
            "class Foo private constructor()\nfun Foo() = 1",
        ),
        (
            "class Foo\nfun Int.Foo(a: Int) = 1",
            "class Foo\nfun Int.Foo() = 1",
        ),
        (
            "object Foo\nfun Foo(a: Int) = 1",
            "object Foo\nfun Foo() = 1",
        ),
    ] {
        check("a.kt", before, "a: Int", REMOVE, after);
    }
}

/// Java unboxes an argument for a Kotlin `Int` as for its own `int`.
#[test]
fn a_boxed_java_argument_of_a_kotlin_primitive_can_throw() {
    let source = |ty: &str, arguments: &str| {
        format!(
            "fun f(a: {ty}, b: Int) {{}}\n// file: U.java\nclass U {{ int n() {{ return 1; }} void g(Integer boxed) {{ AKt.f({arguments}); }} }}"
        )
    };
    refused(
        "a.kt",
        &source("Int", "boxed, 1"),
        "a: Int",
        REMOVE,
        &Refusal::NoStatement,
    );
    refused(
        "a.kt",
        &source("Int", "boxed, n()"),
        "a: Int",
        RIGHT,
        &Refusal::EvaluationOrder,
    );
    check(
        "a.kt",
        &source("Int?", "boxed, 1"),
        "a: Int",
        REMOVE,
        &source("", "1").replace("a: , ", ""),
    );
}

/// A call that stands as a statement of its own unboxes nothing.
#[test]
fn a_kept_call_must_not_lose_the_unboxing_of_its_result() {
    let java = |ty: &str, call: &str| {
        format!(
            "class A {{ void f({ty}int b) {{}} static Integer boxed() {{ return null; }} static int plain() {{ return 1; }} void g() {{ {call}; }} }}"
        )
    };
    refused(
        "A.java",
        &java("int a, ", "f(boxed(), 1)"),
        "a, ",
        REMOVE,
        &Refusal::NoStatement,
    );
    for (ty, value) in [("int a, ", "plain()"), ("Integer a, ", "boxed()")] {
        check(
            "A.java",
            &java(ty, &format!("f({value}, 1)")),
            "a, ",
            REMOVE,
            &java("", &format!("{value}; f(1)")),
        );
    }
    let kotlin = |ty: &str, body: &str, caller: &str| {
        format!(
            "fun f(a: {ty}, b: Int) {{}}\nfun g(x: Int?) {{ {body} }}\n// file: U.java\nclass U {{ static Integer boxed() {{ return null; }} void g() {{ {caller} }} }}"
        )
    };
    for (body, caller) in [("f(U.boxed(), 1)", ""), ("", "AKt.f(boxed(), 1);")] {
        refused(
            "a.kt",
            &kotlin("Int", body, caller),
            "a: ",
            REMOVE,
            &Refusal::NoStatement,
        );
    }
    check(
        "a.kt",
        &kotlin("Int?", "f(U.boxed(), 1)", "AKt.f(boxed(), 1);"),
        "a: ",
        REMOVE,
        &kotlin("", "U.boxed(); f(1)", "boxed(); AKt.f(1);").replace("a: , ", ""),
    );
    // The check has unboxed `x` already.
    check(
        "a.kt",
        &kotlin("Int", "if (x != null) { f(x, 1) }", ""),
        "a: ",
        REMOVE,
        &kotlin("", "if (x != null) { f(1) }", "").replace("a: , ", ""),
    );
}

/// A hoisted value has no parameter to take a type from, whatever branch
/// gives it.
#[test]
fn a_branch_that_takes_its_type_from_the_parameter_cannot_stand_alone() {
    let source = |ty: &str, argument: &str| {
        format!(
            "fun n() = 1
fun <T> none(): List<T> = throw Exception()
fun f(a: {ty}) {{}}
fun g() {{ f({argument}) }}"
        )
    };
    for (ty, argument) in [
        ("List<Int>", "when (n()) { 1 -> none() else -> none() }"),
        (
            "List<Int>",
            "try { none() } catch (e: Exception) { none() }",
        ),
        ("(Int) -> Int", "if (n() > 0) ({ it }) else ({ it + 1 })"),
    ] {
        refused(
            "a.kt",
            &source(ty, argument),
            "a: ",
            REMOVE,
            &Refusal::NoStatement,
        );
    }
}

#[test]
fn a_changed_declaration_makes_the_action_stale() {
    let source = "class A { void f(int a, int b) {} }";
    let mut db = vlie_salsa::TestDb::new();
    let (file, id) = db.add_java(source);
    db.seal_workspace();
    let at = TextRange::empty((source.find("a, ").unwrap() as u32).into());
    let mut offered = RemoveParameter.offer_range(db.db(), file, at);
    offered.extend(MoveParameter.offer_range(db.db(), file, at));
    assert_eq!(offered.len(), 2);
    let compute = |db: &vlie_salsa::TestDb, data| {
        crate::fixes::compute_fix(db.db(), file, data, &FormatOptions::default()).map(|_| ())
    };
    for (_, data) in &offered {
        assert_eq!(compute(&db, data), Ok(()));
    }
    db.set_file_text(file, "class A { void f(int c, int b) {} }");
    for (_, data) in &offered {
        assert_eq!(compute(&db, data), Err(TransactionError::StaleContent(id)));
    }
    db.set_file_text(file, "class A { int f(int a, int b) { return a; } }");
    assert_eq!(
        compute(&db, &offered[0].1),
        Err(TransactionError::Refused(Refusal::Used))
    );
}

/// A call on a subclass sees the overloads the subclass adds.
#[test]
fn a_new_name_must_not_meet_an_overload_of_the_receiver() {
    use crate::refactor::signature::{ChangeSignatureOptions, change_signature};

    for call in ["b.f(1)", "b.<String>f(1)", "make().f(1)"] {
        let source = format!(
            "class A {{ <T> void f(long a) {{}} }}
class B extends A {{ void g(int a) {{}} }}
class U {{ B make() {{ return null; }} void h(B b) {{ {call}; }} }}"
        );
        let writer = workspace("A.java", &source);
        let db = writer.test_db().db();
        let file = writer.source_file(0);
        let at = u32::try_from(source.find("f(long").unwrap()).unwrap();
        let symbol = crate::navigation::symbol_at(db, file, at.into()).unwrap();
        let options = ChangeSignatureOptions {
            name: Some("g".into()),
            ..ChangeSignatureOptions::default()
        };
        assert_eq!(
            change_signature(db, file, symbol, &options, &FormatOptions::default()),
            Err(TransactionError::Refused(Refusal::OtherOverload(
                "g".into()
            ))),
            "{call}"
        );
    }
}
