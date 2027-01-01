// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::{assert_changes, assert_refuses};

#[test]
fn a_super_call_with_type_arguments_leaves_the_delegating_overload() {
    let keep = &[
        ("parameters", "int n, int extra = 0"),
        ("keep_delegating_overload", "true"),
    ];
    for (call, expected) in [
        ("super.<String>f(n)", "super.<String>f(n, 0);"),
        ("super.f(n)", "super.f(n, 0);"),
        ("Sub.super.<String>f(n)", "Sub.super.<String>f(n, 0);"),
        ("this.<String>g(n)", "this.<String>g(n);"),
    ] {
        let source = format!(
            "class Base {{ <T> void f(int n) {{}} }}\nclass Sub extends Base {{\n    \
             <T> void f(int n) {{ {call}; }}\n    <T> void g(int n) {{}}\n}}",
        );
        assert_changes("Base.java", &source, "f(int n)", keep, &[expected]);
    }
    let interface = "\
interface Base { default <T> void f(int n) {} }
class Sub implements Base {
    public <T> void f(int n) { Base.super.<String>f(n); }
}";
    let expected = &["Base.super.<String>f(n, 0);"];
    assert_changes("Base.java", interface, "f(int n)", keep, expected);
    // Any other receiver, written before type arguments or not, calls the
    // overload, which calls the overriding method.
    let other = "\
class Base { <T> void f(int n) {} }
class Use { void h(Base b) { b.<String>f(1); b.f(1); } }";
    assert_changes(
        "Base.java",
        other,
        "f(int n)",
        keep,
        &["{ b.<String>f(1); b.f(1); }"],
    );
    let kotlin = "\
package p;
public class Base { public <T> void f(int n) {} }
// file: p/K.kt
package p
class K : Base() {
    override fun <T> f(n: Int) { super.f<String>(n) }
}";
    assert_changes(
        "p/Base.java",
        kotlin,
        "f(int n)",
        keep,
        &["super.f<String>(n, 0)"],
    );
    let reference = "\
class Base { <T> void f(int n) {} }
class Sub extends Base {
    <T> void f(int n) {}
    java.util.function.IntConsumer r() { return super::<String>f; }
}";
    assert_refuses("Base.java", reference, "f(int n)", keep, "reference");
}

#[test]
fn a_constructor_call_of_any_form_takes_the_new_argument() {
    let added = &[("parameters", "int n, int extra = 0")];
    for (source, target, expected) in [
        (
            "class A { <T> A(int n) {} A() { <String>this(1); } }",
            "A(int n)",
            "<String>this(1, 0);",
        ),
        (
            "class A { <T> A(int n) {} }\nclass B extends A { B() { <String>super(1); } }",
            "A(int n)",
            "<String>super(1, 0);",
        ),
        (
            "class Outer { class In { In(int n) {} } }\n\
             class B extends Outer.In { B(Outer outer) { outer.super(1); } }",
            "In(int n)",
            "outer.super(1, 0);",
        ),
        (
            "class Outer { class In { <T> In(int n) {} } }\n\
             class B extends Outer.In { B(Outer outer) { outer.<String>super(1); } }",
            "In(int n)",
            "outer.<String>super(1, 0);",
        ),
    ] {
        assert_changes("A.java", source, target, added, &[expected]);
    }
    // A written call takes the argument, and none is put before it.
    let outer = "\
class Outer { class In { In() {} } }
class B extends Outer.In { B(Outer outer) { outer.super(); } }";
    let expected = &["{ outer.super(0); }"];
    assert_changes(
        "Outer.java",
        outer,
        "In()",
        &[("parameters", "int extra = 0")],
        expected,
    );
}

#[test]
fn a_receiver_before_type_arguments_decides_the_access() {
    let source = |caller: &str| {
        format!(
            "package p;\npublic class Base {{ public <T> void f(int n) {{}} }}\n\
             // file: q/Sub.java\npackage q;\nclass Box {{ Sub sub; p.Base base; }}\n\
             class Sub extends p.Base {{ void h(Box box) {{ {caller} }} }}",
        )
    };
    let narrowed = &[("access", "protected")];
    let expected = &["protected <T> void f(int n)"];
    let own = source("box.sub.<String>f(1);");
    assert_changes("p/Base.java", &own, "f(int n)", narrowed, expected);
    for caller in ["box.base.<String>f(1);", "box.base.f(1);"] {
        assert_refuses(
            "p/Base.java",
            &source(caller),
            "f(int n)",
            narrowed,
            "access",
        );
    }
}
