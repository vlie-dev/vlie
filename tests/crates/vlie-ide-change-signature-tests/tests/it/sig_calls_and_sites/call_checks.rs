// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `signature/call_checks.rs` and call-site
//! validation: access narrowing/widening, receiver visibility, simple-name
//! shadowing, method references, vararg/argument arity, type compatibility,
//! and syntax-error call sites for Java and Kotlin.

use vlie_ide_change_signature::refactor_signature::ChangeSignatureOptions;
use vlie_ide_change_signature::refactor_signature::options::AccessModifier;
use vlie_ide_edit::code_action_api::Refusal;
use vlie_ide_edit::transaction::TransactionError;

use super::{apply_options, assert_changes, assert_refuses_kind, assert_refuses_msg};

#[test]
fn access_widening_succeeds_across_all_levels() {
    let source = "\
package p;
public class Base {
    private void priv() {}
    void pkg() {}
    protected void prot() {}
    void use() { priv(); pkg(); prot(); }
}";
    assert_changes(
        "p/Base.java",
        source,
        "priv()",
        &[("access", "package")],
        &["    void priv() {}"],
    );
    assert_changes(
        "p/Base.java",
        source,
        "priv()",
        &[("access", "public")],
        &["    public void priv() {}"],
    );
    assert_changes(
        "p/Base.java",
        source,
        "pkg()",
        &[("access", "protected")],
        &["    protected void pkg() {}"],
    );
    assert_changes(
        "p/Base.java",
        source,
        "prot()",
        &[("access", "public")],
        &["    public void prot() {}"],
    );
}

#[test]
fn narrowing_to_private_allows_same_class_and_inner_class_callers() {
    let source = "\
package p;
public class Host {
    public void work(int x) {}
    void caller() { work(1); }
    class Inner {
        void run() { work(2); Host.this.work(3); }
    }
    static class Nested {
        void run(Host h) { h.work(4); }
    }
}";
    assert_changes(
        "p/Host.java",
        source,
        "work(int",
        &[("access", "private")],
        &["private void work(int x)"],
    );
}

#[test]
fn narrowing_to_private_refuses_same_package_java_and_kotlin_callers() {
    let java_caller = "\
package p;
public class Host {
    public void work(int x) {}
}
// file: p/Peer.java
package p;
class Peer {
    void run(Host h) { h.work(1); }
}";
    assert_refuses_kind(
        "p/Host.java",
        java_caller,
        "work(int",
        &[("access", "private")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );

    let kotlin_caller = "\
package p;
public class Host {
    public void work(int x) {}
}
// file: p/Peer.kt
package p
fun run(h: Host) { h.work(1) }";
    assert_refuses_kind(
        "p/Host.java",
        kotlin_caller,
        "work(int",
        &[("access", "private")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );
}

#[test]
fn narrowing_to_package_allows_same_package_and_refuses_other_package() {
    let same_pkg = "\
package p;
public class Api {
    public void ping() {}
}
// file: p/JavaCaller.java
package p;
class JavaCaller { void go(Api a) { a.ping(); } }
// file: p/KotlinCaller.kt
package p
fun go(a: Api) { a.ping() }";
    assert_changes(
        "p/Api.java",
        same_pkg,
        "ping()",
        &[("access", "package")],
        &["    void ping() {}"],
    );

    let other_pkg_unrelated = "\
package p;
public class Api {
    public void ping() {}
}
// file: q/Other.java
package q;
class Other { void go(p.Api a) { a.ping(); } }";
    assert_refuses_kind(
        "p/Api.java",
        other_pkg_unrelated,
        "ping()",
        &[("access", "package")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );

    let other_pkg_subclass = "\
package p;
public class Api {
    public void ping() {}
}
// file: q/Sub.java
package q;
class Sub extends p.Api { void go() { ping(); } }";
    assert_refuses_kind(
        "p/Api.java",
        other_pkg_subclass,
        "ping()",
        &[("access", "package")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );

    let other_pkg_kotlin = "\
package p;
public class Api {
    public void ping() {}
}
// file: q/K.kt
package q
fun go(a: p.Api) { a.ping() }";
    assert_refuses_kind(
        "p/Api.java",
        other_pkg_kotlin,
        "ping()",
        &[("access", "package")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );
}

#[test]
fn narrowing_instance_method_to_protected_checks_receiver_type_in_java() {
    let valid_sub = "\
package p;
public class Base {
    public <T> void run(int x) {}
}
// file: q/Sub.java
package q;
class Sub extends p.Base {
    void go(Sub s) {
        run(1);
        this.run(2);
        super.run(3);
        s.run(4);
        s.<String>run(5);
        super.<String>run(6);
    }
}";
    assert_changes(
        "p/Base.java",
        valid_sub,
        "run(int",
        &[("access", "protected")],
        &["protected <T> void run(int x)"],
    );

    // Calling on a `p.Base` receiver from a subclass in another package violates JLS 6.6.2.
    for call in ["b.run(1);", "b.<String>run(1);"] {
        let invalid_sub = format!(
            "package p;
public class Base {{
    public <T> void run(int x) {{}}
}}
// file: q/Sub.java
package q;
class Sub extends p.Base {{
    void go(p.Base b) {{ {call} }}
}}"
        );
        assert_refuses_kind(
            "p/Base.java",
            &invalid_sub,
            "run(int",
            &[("access", "protected")],
            |r| matches!(r, Refusal::InvalidAccess),
            "Refusal::InvalidAccess",
        );
    }

    // Unrelated class in another package calling on `Sub` is also forbidden.
    let unrelated = "\
package p;
public class Base {
    public void run(int x) {}
}
// file: q/Sub.java
package q;
public class Sub extends p.Base {}
class Unrelated {
    void go(Sub s) { s.run(1); }
}";
    assert_refuses_kind(
        "p/Base.java",
        unrelated,
        "run(int",
        &[("access", "protected")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );
}

#[test]
fn narrowing_instance_method_to_protected_checks_receiver_type_in_kotlin() {
    let valid_kt = "\
package p;
public class Base {
    public <T> void run(int x) {}
}
// file: q/Sub.kt
package q
class Sub : p.Base() {
    fun go(s: Sub, nullable: Sub?) {
        run<String>(1)
        super.run<String>(2)
        s.run<String>(3)
        nullable?.run<String>(4)
    }
}";
    assert_changes(
        "p/Base.java",
        valid_kt,
        "run(int",
        &[("access", "protected")],
        &["protected <T> void run(int x)"],
    );

    for call in ["b.run<String>(1)", "nb?.run<String>(1)"] {
        let invalid_kt = format!(
            "package p;
public class Base {{
    public <T> void run(int x) {{}}
}}
// file: q/Sub.kt
package q
class Sub : p.Base() {{
    fun go(b: p.Base, nb: p.Base?) {{ {call} }}
}}"
        );
        assert_refuses_kind(
            "p/Base.java",
            &invalid_kt,
            "run(int",
            &[("access", "protected")],
            |r| matches!(r, Refusal::InvalidAccess),
            "Refusal::InvalidAccess",
        );
    }
}

#[test]
fn narrowing_static_method_to_protected_allows_subclasses_and_refuses_unrelated() {
    let sub_callers = "\
package p;
public class Base {
    public static int calc(int x) { return x; }
}
// file: q/Sub.java
package q;
class Sub extends p.Base {
    int a() { return p.Base.calc(1) + calc(2); }
}
// file: q/KtSub.kt
package q
class KtSub : p.Base() {
    fun b(): Int = p.Base.calc(3)
}";
    assert_changes(
        "p/Base.java",
        sub_callers,
        "calc(int",
        &[("access", "protected")],
        &["protected static int calc(int x)"],
    );

    let unrelated_java = "\
package p;
public class Base {
    public static int calc(int x) { return x; }
}
// file: q/Other.java
package q;
class Other { int a() { return p.Base.calc(1); } }";
    assert_refuses_kind(
        "p/Base.java",
        unrelated_java,
        "calc(int",
        &[("access", "protected")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );

    let unrelated_kt = "\
package p;
public class Base {
    public static int calc(int x) { return x; }
}
// file: q/Other.kt
package q
fun a(): Int = p.Base.calc(1)";
    assert_refuses_kind(
        "p/Base.java",
        unrelated_kt,
        "calc(int",
        &[("access", "protected")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );
}

#[test]
fn narrowing_constructor_to_protected_enforces_jls_6_6_2_2_in_java_and_kotlin() {
    // Same package creation, cross-package subclass super, and anonymous subclass all pass.
    let allowed = "\
package p;
public class Base {
    public Base(int x) {}
    static Base make() { return new Base(1); }
}
// file: p/SamePkg.kt
package p
fun makeSame() = Base(2)
// file: q/Sub.java
package q;
class Sub extends p.Base {
    Sub() { super(3); }
    Object anon() { return new p.Base(4) {}; }
}
// file: q/KtSub.kt
package q
class KtSub : p.Base(5)
class KtSub2 : p.Base { constructor() : super(6) }
fun anonKt() = object : p.Base(7) {}";
    assert_changes(
        "p/Base.java",
        allowed,
        "Base(int",
        &[("access", "protected")],
        &["protected Base(int x)"],
    );

    // Direct instantiation from another package is forbidden in both Java and Kotlin.
    let direct_java = "\
package p;
public class Base { public Base(int x) {} }
// file: q/Sub.java
package q;
class Sub extends p.Base {
    Sub() { super(1); }
    p.Base bad() { return new p.Base(2); }
}";
    assert_refuses_kind(
        "p/Base.java",
        direct_java,
        "Base(int",
        &[("access", "protected")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );

    let direct_kt = "\
package p;
public class Base { public Base(int x) {} }
// file: q/Sub.kt
package q
class Sub : p.Base(1) {
    fun bad() = p.Base(2)
}";
    assert_refuses_kind(
        "p/Base.java",
        direct_kt,
        "Base(int",
        &[("access", "protected")],
        |r| matches!(r, Refusal::InvalidAccess),
        "Refusal::InvalidAccess",
    );
}

#[test]
fn simple_name_shadowing_refuses_nearer_class_and_supertype_methods() {
    // Inner class directly declares the new name.
    let direct_inner = "\
class Outer {
    void f() {}
    class Inner {
        void g() {}
        void call() { f(); }
    }
}";
    assert_refuses_msg(
        "Outer.java",
        direct_inner,
        "f()",
        &[("name", "g")],
        "of a nearer class",
    );

    // Inner class inherits the new name from a superclass.
    let inherited_inner = "\
class Sup { void g() {} }
class Outer {
    void f() {}
    class Inner extends Sup {
        void call() { f(); }
    }
}";
    assert_refuses_msg(
        "Outer.java",
        inherited_inner,
        "f()",
        &[("name", "g")],
        "of a nearer class",
    );

    // Doubly nested inner class: middle class declares `g()`.
    let doubly_nested = "\
class Outer {
    void f() {}
    class Mid {
        void g() {}
        class Deep {
            void call() { f(); }
        }
    }
}";
    assert_refuses_msg(
        "Outer.java",
        doubly_nested,
        "f()",
        &[("name", "g")],
        "of a nearer class",
    );

    // Static import call shadowed by a method in the calling class or its supertype.
    let static_import_shadowed = "\
package p;
public class Util { public static void f() {} }
// file: q/Client.java
package q;
import static p.Util.f;
class Parent { void g() {} }
class Client extends Parent {
    void run() { f(); }
}";
    assert_refuses_msg(
        "p/Util.java",
        static_import_shadowed,
        "f()",
        &[("name", "g")],
        "of a nearer class",
    );
}

#[test]
fn qualified_receiver_and_outer_self_calls_are_not_shadowed() {
    // `Outer.this.f()` has an explicit receiver, so inner `g()` cannot shadow it.
    let qualified = "\
class Outer {
    void f() {}
    void own() { f(); }
    class Inner {
        void g() {}
        void call() { Outer.this.f(); }
    }
}";
    assert_changes(
        "Outer.java",
        qualified,
        "f()",
        &[("name", "g")],
        &["void g() {}", "void own() { g(); }", "Outer.this.g();"],
    );
}

#[test]
fn method_and_callable_references_handle_rename_shape_delegation_and_access() {
    // Rename-only updates Java and Kotlin method/callable references.
    let rename_only = "\
package p;
import java.util.function.IntUnaryOperator;
public class Ops {
    public int inc(int x) { return x + 1; }
    IntUnaryOperator ref() { return this::inc; }
}
// file: q/K.kt
package q
fun makeRef(o: p.Ops): (Int) -> Int = o::inc";
    assert_changes(
        "p/Ops.java",
        rename_only,
        "inc(int",
        &[("name", "bump")],
        &["return this::bump;", "o::bump"],
    );

    // Shape changes on method or callable references are refused without delegation.
    assert_refuses_kind(
        "p/Ops.java",
        rename_only,
        "inc(int",
        &[("parameters", "#0, int step = 1")],
        |r| matches!(r, Refusal::MethodReference),
        "Refusal::MethodReference",
    );

    let ctor_ref = "\
import java.util.function.Function;
class Box {
    Box(String s) {}
    Function<String, Box> mk() { return Box::new; }
}";
    assert_refuses_kind(
        "Box.java",
        ctor_ref,
        "Box(String",
        &[("parameters", "#0, int tag = 0")],
        |r| matches!(r, Refusal::MethodReference),
        "Refusal::MethodReference",
    );

    // `keep_delegating_overload` keeps `this::inc` and `o::inc` valid.
    assert_changes(
        "p/Ops.java",
        rename_only,
        "inc(int",
        &[
            ("parameters", "#0, int step = 1"),
            ("keep_delegating_overload", "true"),
        ],
        &["return this::inc;", "o::inc"],
    );

    // Narrowing access making a method reference inaccessible is refused.
    let narrow_ref = "\
package p;
public class Ops {
    public int inc(int x) { return x + 1; }
}
// file: q/Use.java
package q;
import java.util.function.IntUnaryOperator;
class Use {
    IntUnaryOperator ref(p.Ops o) { return o::inc; }
}";
    let opts = ChangeSignatureOptions {
        access: Some(AccessModifier::Package),
        ..Default::default()
    };
    assert_eq!(
        apply_options("p/Ops.java", narrow_ref, "inc(int", &opts),
        Err(TransactionError::Refused(Refusal::InvalidAccess))
    );
}

#[test]
fn vararg_calls_with_zero_one_many_and_spread_arguments_succeed() {
    let source = "\
package p;
public class Log {
    public void log(String tag, int... nums) {}
    void caller() {
        log(\"a\");
        log(\"b\", 1);
        log(\"c\", 1, 2, 3);
    }
}
// file: q/KtLog.kt
package q
fun use(l: p.Log, arr: IntArray) {
    l.log(\"d\")
    l.log(\"e\", 1)
    l.log(\"f\", 1, 2, 3)
    l.log(\"g\", *arr)
}";
    assert_changes(
        "p/Log.java",
        source,
        "log(String",
        &[("name", "emit"), ("parameters", "int level = 0, #0, #1")],
        &[
            "emit(0, \"a\");",
            "emit(0, \"b\", 1);",
            "emit(0, \"c\", 1, 2, 3);",
            "l.emit(0, \"d\")",
            "l.emit(0, \"e\", 1)",
            "l.emit(0, \"f\", 1, 2, 3)",
            "l.emit(0, \"g\", *arr)",
        ],
    );
}

#[test]
fn mismatched_arity_incompatible_types_and_syntax_error_calls_are_refused() {
    // Too few arguments at a Java call site.
    let too_few_java = "\
class A {
    void f(int a, int b) {}
    void g() { f(1); }
}";
    assert_refuses_kind(
        "A.java",
        too_few_java,
        "f(int",
        &[("parameters", "#1, #0")],
        |r| matches!(r, Refusal::ArgumentMismatch),
        "Refusal::ArgumentMismatch",
    );

    // Too many arguments at a Java call site.
    let too_many_java = "\
class A {
    void f(int a) {}
    void g() { f(1, 2); }
}";
    assert_refuses_kind(
        "A.java",
        too_many_java,
        "f(int",
        &[("parameters", "#0, int b = 0")],
        |r| matches!(r, Refusal::ArgumentMismatch),
        "Refusal::ArgumentMismatch",
    );

    // Unknown named argument at a Kotlin call site.
    let bad_named_kt = "\
package p;
public class A { public void f(int a, int b) {} }
// file: q/K.kt
package q
class K : p.A() { override fun f(a: Int, b: Int) {} }
fun u(k: K) { k.f(unknown = 1, b = 2) }";
    assert_refuses_kind(
        "p/A.java",
        bad_named_kt,
        "f(int",
        &[("parameters", "#1, #0")],
        |r| matches!(r, Refusal::ArgumentMismatch),
        "Refusal::ArgumentMismatch",
    );

    // Narrowing a parameter type so an existing argument is incompatible.
    let incompat_java = "\
class A {
    void f(Object o) {}
    void g() { f(123); }
}";
    assert_refuses_kind(
        "A.java",
        incompat_java,
        "f(Object",
        &[("parameters", "#0 String o")],
        |r| matches!(r, Refusal::InvalidOption(_)),
        "Refusal::InvalidOption",
    );

    let incompat_kt = "\
package p;
public class A { public void f(Object o) {} }
// file: q/K.kt
package q
fun u(a: p.A) { a.f(123) }";
    assert_refuses_kind(
        "p/A.java",
        incompat_kt,
        "f(Object",
        &[("parameters", "#0 String o")],
        |r| matches!(r, Refusal::InvalidOption(_)),
        "Refusal::InvalidOption",
    );

    // Syntax error intersecting a call site refuses cleanly.
    let broken_call = "\
class A {
    void f(int a, int b) {}
    void g() { f(1, ); }
}";
    assert_refuses_kind(
        "A.java",
        broken_call,
        "f(int",
        &[("parameters", "#1, #0")],
        |r| matches!(r, Refusal::SyntaxError | Refusal::ArgumentMismatch),
        "Refusal::SyntaxError or Refusal::ArgumentMismatch",
    );
}
