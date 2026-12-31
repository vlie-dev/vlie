// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checked exceptions that a change adds or removes: those of the `throws`
//! clause and those that evaluating a new argument throws, at each body that
//! calls the function with or without saying so.

use super::{Answers, assert_changes, assert_refuses};

#[test]
fn a_constructor_keeps_what_its_implicit_super_call_throws() {
    let base = "class Base { Base() throws java.io.IOException {} }";
    let removed = &[("throws", "")];
    for body in ["", "super();", "int x = 1;"] {
        let source = format!(
            "class Sub extends Base {{ Sub() throws java.io.IOException {{ {body} }} }}\n{base}",
        );
        assert_refuses("Sub.java", &source, "Sub()", removed, "the body throws");
    }
    for source in [
        // Another constructor answers for the call.
        "class Sub extends Base { Sub(int i) throws java.io.IOException { this(); } \
         Sub() throws java.io.IOException {} }",
        // A field or an initializer runs in each constructor that calls `super()`.
        "class Sub { java.io.Reader in = new java.io.FileReader(\"x\"); \
         Sub(int i) throws java.io.IOException {} }",
        "class Sub { { if (true) throw new java.io.IOException(); } \
         Sub(int i) throws java.io.IOException {} }",
    ] {
        let source = format!("{source}\n{base}");
        assert_refuses("Sub.java", &source, "Sub(int i)", removed, "throws");
    }
    for source in [
        "class Sub { Sub(int i) throws java.io.IOException {} }",
        "class Sub extends Free { Sub(int i) throws java.io.IOException { int x = i; } }\n\
         class Free { Free() {} }",
    ] {
        assert_changes("Sub.java", source, "Sub(int i)", removed, &["Sub(int i) {"]);
    }
}

#[test]
fn a_class_that_calls_a_constructor_without_saying_so_handles_what_it_throws() {
    let added = "java.io.IOException";
    let kept: Answers<'_> = &[("throws", added), ("keep_delegating_overload", "true")];
    let kept_with: Answers<'_> = &[
        ("parameters", "int i = 0"),
        ("throws", added),
        ("keep_delegating_overload", "true"),
    ];
    for callers in [
        "class Sub extends Base {}",
        "class Sub extends Base { Sub() {} }",
        "class Use { Object h() { return new Base() {}; } }",
        "class Use { Base base = new Base(); }",
        "class Use { void h() { class Local extends Base {} } }",
    ] {
        let source = format!("class Base {{ Base() {{}} }}\n{callers}");
        for answers in [&[("throws", added)][..], kept_with] {
            assert_refuses("Base.java", &source, "Base()", answers, "IOException");
        }
    }
    let handled = "\
class Base { Base() {} }
class Sub extends Base { Sub() throws java.io.IOException {} }
class Use { Base base = new Base(); Use() throws Exception {} }";
    assert_changes(
        "Base.java",
        handled,
        "Base()",
        &kept[..1],
        &["Base() throws"],
    );
    // Another constructor takes the implicit call.
    let other = "\
class Base { Base(int... all) {} Base() {} }
class Sub extends Base {}";
    let expected = &["Base(int... all) throws"];
    assert_changes("Base.java", other, "Base(int... all)", &kept[..1], expected);
    let constant = "enum Kind { A; Kind() {} }";
    assert_refuses("Kind.java", constant, "Kind()", &kept[..1], "IOException");
}

#[test]
fn what_evaluating_a_default_throws_is_handled_at_every_caller() {
    let source = |callers: &str| {
        format!(
            "import java.io.*;\nclass B {{\n    \
             static int read() throws IOException {{ return 1; }}\n    \
             void f() {{}}\n}}\n{callers}",
        )
    };
    for (added, thrown) in [
        ("Reader r = new FileReader(\"x\")", "FileNotFoundException"),
        ("int x = read()", "IOException"),
        ("int x = 1 + read()", "IOException"),
    ] {
        for callers in [
            "class C { void h(B b) { b.f(); } }",
            "class C { Runnable h(B b) { return () -> b.f(); } }",
            "class C { B b = new B(); { b.f(); } }",
            "class C { void h(B b) { try { b.f(); } finally { } } }",
        ] {
            let source = source(callers);
            for keep in ["false", "true"] {
                let answers = &[("parameters", added), ("keep_delegating_overload", keep)];
                assert_refuses("B.java", &source, "f()", answers, thrown);
            }
        }
        let handled = source(
            "class C { void h(B b) throws IOException { b.f(); } }\n\
             class D { void h(B b) { try { b.f(); } catch (IOException e) { } } }\n\
             class E { java.util.concurrent.Callable<B> h(B b) { \
             return () -> { b.f(); return b; }; } }",
        );
        assert_changes("B.java", &handled, "f()", &[("parameters", added)], &[]);
        let overload = format!("void f() throws {thrown} {{ f(");
        let answers = &[("parameters", added), ("keep_delegating_overload", "true")];
        assert_changes("B.java", &handled, "f()", answers, &[&overload]);
    }
    // The type of a constructor's own argument counts too.
    let sub = "\
import java.io.*;
class B { B() {} }
class S extends B { S() {} }";
    let added = &[("parameters", "Reader r = new FileReader(\"x\")")];
    assert_refuses("B.java", sub, "B()", added, "FileNotFoundException");
}

#[test]
fn a_catch_stays_reachable_through_what_a_default_throws() {
    let source = "\
import java.io.*;
class B {
    static int read() throws IOException { return 1; }
    void f() throws IOException {}
}
class C { void h(B b) { try { b.f(); } catch (IOException e) { } } }";
    assert_refuses(
        "B.java",
        source,
        "f()",
        &[("throws", "")],
        "would catch nothing",
    );
    let answers = &[("throws", ""), ("parameters", "int x = read()")];
    assert_changes(
        "B.java",
        source,
        "f()",
        answers,
        &["void f(int x) {}", "b.f(B.read())"],
    );
    // The overload still declares what the method did.
    let answers = &[
        ("throws", ""),
        ("parameters", "int x = 1"),
        ("keep_delegating_overload", "true"),
    ];
    assert_changes(
        "B.java",
        source,
        "f()",
        answers,
        &["void f() throws IOException { f(1); }"],
    );
}

#[test]
fn an_exception_nested_in_a_class_is_caught_by_its_simple_name() {
    let source = |caller: &str| {
        format!(
            "class B {{\n    static class E extends Exception {{}}\n    \
             void f() {{}}\n    {caller}\n}}",
        )
    };
    let added = &[("throws", "B.E")];
    for caller in [
        "void h() { try { f(); } catch (E e) { } }",
        "void h() throws E { f(); }",
    ] {
        assert_changes(
            "B.java",
            &source(caller),
            "f()",
            added,
            &["void f() throws"],
        );
    }
    let unhandled = source("void h() { f(); }");
    assert_refuses("B.java", &unhandled, "f()", added, "E");
}

#[test]
fn a_functional_interface_that_throws_takes_a_changed_method() {
    let source = |interface: &str| {
        format!(
            "class B {{ void f() {{}} }}\n\
             interface Io {{ void run() throws java.io.IOException; }}\n\
             class C {{ {interface} h(B b) {{ return b::f; }} \
             {interface} l(B b) {{ return () -> b.f(); }} }}",
        )
    };
    let added = &[("throws", "java.io.IOException")];
    assert_changes("B.java", &source("Io"), "f()", added, &["b::f", "b.f()"]);
    assert_refuses("B.java", &source("Runnable"), "f()", added, "IOException");
}
