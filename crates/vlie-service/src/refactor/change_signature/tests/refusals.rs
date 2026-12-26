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
        ("a.kt", "fun f(a: Int, b: Int = 1) {}", "a: "),
        (
            "a.kt",
            "class A { @JvmOverloads fun f(a: Int, b: Int) {} }",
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

/// The issue's third acceptance criterion, with every other use that isn't
/// a call.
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
