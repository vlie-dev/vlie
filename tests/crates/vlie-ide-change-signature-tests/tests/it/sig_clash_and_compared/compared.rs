// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API tests for body/expression comparison (`signature/compared.rs`)
//! and override signature compatibility.

use vlie_ide_change_signature::refactor_signature::ChangeSignatureOptions;
use vlie_ide_change_signature::refactor_signature::options::{AccessModifier, ParameterChange};
use vlie_ide_edit::code_action_api::Refusal;

use super::{apply_options, assert_changes, assert_refuses_msg, assert_refuses_variant, existing};

#[test]
fn new_compile_error_in_body_or_caller_is_refused() {
    // Narrowing `Object` to `String` breaks reassignment to `var y = x`.
    assert_refuses_msg(
        "B.java",
        "class B {
    void f(Object x) { var y = x; y = new Object(); }
}",
        "f(Object x)",
        &[("parameters", "#0 String x")],
        "would not compile",
    );

    // Narrowing return type from `Object` to `String` breaks caller `var` reassignment.
    assert_refuses_msg(
        "B.java",
        "class B {
    Object f() { return \"ok\"; }
    void use() { var v = f(); v = new Object(); }
}",
        "f()",
        &[("return_type", "String")],
        "would not compile",
    );

    // Changing parameter type causes callee return type mismatch in body.
    assert_refuses_msg(
        "B.java",
        "class B {
    static int parse(Object o) { return 1; }
    static String parse(String s) { return s; }
    int f(Object x) { return parse(x); }
}",
        "f(Object x)",
        &[("parameters", "#0 String x")],
        "would not compile",
    );
}

#[test]
fn target_resolution_change_in_body_constructor_and_field_is_refused() {
    // Method overload changes from `g(Object)` to `g(String)`.
    assert_refuses_msg(
        "B.java",
        "class B {
    static int g(Object o) { return 1; }
    static int g(String s) { return 2; }
    int f(Object x) { return g(x); }
}",
        "f(Object x)",
        &[("parameters", "#0 String x")],
        "another method",
    );

    // Caller method overload changes from `g(Object)` to `g(String)` via return type.
    assert_refuses_msg(
        "B.java",
        "class B {
    Object make() { return \"a\"; }
    static int g(Object o) { return 1; }
    static int g(String s) { return 2; }
    int use() { return g(make()); }
}",
        "make()",
        &[("return_type", "String")],
        "another method",
    );

    // Constructor overload changes from `Wrap(Object)` to `Wrap(String)`.
    assert_refuses_msg(
        "B.java",
        "class Wrap {
    Wrap(Object o) {}
    Wrap(String s) {}
}
class B {
    Wrap f(Object x) { return new Wrap(x); }
}",
        "f(Object x)",
        &[("parameters", "#0 String x")],
        "another method",
    );

    // Workspace numeric overload is not a library method, so `int -> long` refuses.
    assert_refuses_msg(
        "B.java",
        "class B {
    static void log(int v) {}
    static void log(long v) {}
    void f(int x) { log(x); }
}",
        "f(int x)",
        &[("parameters", "#0 long x")],
        "another method",
    );

    // Subtype adds a more specific overload `m(String)` over `Base.m(Object)`.
    assert_refuses_msg(
        "B.java",
        "class Base { int m(Object o) { return 1; } }
class Sub extends Base { int m(String s) { return 2; } }
class Use {
    int f(Base b) { return b.m(\"hi\"); }
}",
        "f(Base b)",
        &[("parameters", "#0 Sub b")],
        "another method",
    );

    // Field hiding: `Sub` hides `Base.tag`, so changing `Base -> Sub` changes field target.
    assert_refuses_msg(
        "B.java",
        "class Base { int tag = 1; }
class Sub extends Base { int tag = 2; }
class Use {
    int f(Base b) { return b.tag; }
}",
        "f(Base b)",
        &[("parameters", "#0 Sub b")],
        "another method",
    );
}

#[test]
fn same_target_allows_overriding_methods_and_library_integer_widening() {
    // Changing receiver param `Base -> Sub` when `Sub` overrides `Base.m(Object)` is safe.
    assert_changes(
        "B.java",
        "class Base { int m(Object o) { return 1; } }
class Sub extends Base {
    @Override
    int m(Object o) { return 2; }
}
class Use {
    int f(Base b) { return b.m(\"hi\"); }
}",
        "f(Base b)",
        &[("parameters", "#0 Sub b")],
        &["int f(Sub b)"],
    );

    // Library methods that overload on integer widths allow widening (`byte -> int -> long`).
    for (src, param_change, expected) in [
        (
            "class B { void f(int x) { System.out.println(x); } }",
            "#0 long x",
            "void f(long x)",
        ),
        (
            "class B { String f(int x) { return String.valueOf(x); } }",
            "#0 long x",
            "String f(long x)",
        ),
        (
            "class B { long f(int x) { return Math.abs(x); } }",
            "#0 long x",
            "long f(long x)",
        ),
    ] {
        assert_changes(
            "B.java",
            src,
            "f(int x)",
            &[("parameters", param_change)],
            &[expected],
        );
    }

    // Narrowing `long -> int` on a library overload is not treated as widening.
    assert_refuses_msg(
        "B.java",
        "class B { void f(long x) { System.out.println(x); } }",
        "f(long x)",
        &[("parameters", "#0 int x")],
        "another method",
    );
}

#[test]
fn operator_string_concat_and_division_semantic_changes() {
    // String concatenation: `int -> double`, `Integer -> Double`, `int -> char` alter text.
    for (src, param_change) in [
        (
            "class B { String f(int x) { return \"v=\" + x; } }",
            "#0 double x",
        ),
        (
            "class B { String f(Integer x) { return \"v=\" + x; } }",
            "#0 Double x",
        ),
        (
            "class B { String f(int x) { return \"v=\" + x; } }",
            "#0 char x",
        ),
    ] {
        assert_refuses_msg(
            "B.java",
            src,
            "f(",
            &[("parameters", param_change)],
            "another result",
        );
    }

    // Integer-to-integer string concatenation prints identical digits.
    assert_changes(
        "B.java",
        "class B { String f(int x) { return \"v=\" + x; } }",
        "f(int x)",
        &[("parameters", "#0 long x")],
        &["String f(long x)"],
    );
    assert_changes(
        "B.java",
        "class B { String f(Integer x) { return \"v=\" + x; } }",
        "f(Integer x)",
        &[("parameters", "#0 Long x")],
        &["String f(Long x)"],
    );

    // Division: integer division vs floating-point division.
    assert_refuses_msg(
        "B.java",
        "class B { double f(int x) { return x / 2; } }",
        "f(int x)",
        &[("parameters", "#0 double x")],
        "another result",
    );
    assert_refuses_msg(
        "B.java",
        "class B { double f(Integer x) { return x / 2; } }",
        "f(Integer x)",
        &[("parameters", "#0 Double x")],
        "doesn't fit the new type",
    );
    assert_refuses_msg(
        "B.java",
        "class B { double f(int x) { x /= 2; return x; } }",
        "f(int x)",
        &[("parameters", "#0 double x")],
        "another result",
    );

    // Integer-to-integer division and already-floating division keep semantics.
    assert_changes(
        "B.java",
        "class B { long f(int x) { return x / 2; } }",
        "f(int x)",
        &[("parameters", "#0 long x")],
        &["long f(long x)"],
    );
    assert_changes(
        "B.java",
        "class B { double f(int x) { return x / 2.0; } }",
        "f(int x)",
        &[("parameters", "#0 double x")],
        &["double f(double x)"],
    );

    // Kotlin string template `"val=${b.f()}"` detects integer -> double text change.
    let kt_template = "\
public class B {
    public int f() { return 1; }
}
// file: K.kt
fun render(b: B): String = \"val=${b.f()}\"";
    assert_refuses_msg(
        "B.java",
        kt_template,
        "f()",
        &[("return_type", "double")],
        "another result",
    );
    assert_changes(
        "B.java",
        kt_template,
        "f()",
        &[("return_type", "long")],
        &["public long f()"],
    );
}

#[test]
fn equality_operator_value_vs_reference_identity_in_java_and_kotlin() {
    // Java `int == Integer` compares by value; changing `int -> Integer` switches to identity.
    assert_refuses_msg(
        "B.java",
        "class B { boolean eq(int x, Integer y) { return x == y; } }",
        "eq(int x",
        &[("parameters", "#0 Integer x, #1")],
        "another result",
    );

    // Same for `!=`.
    assert_refuses_msg(
        "B.java",
        "class B { boolean ne(int x, Integer y) { return x != y; } }",
        "ne(int x",
        &[("parameters", "#0 Integer x, #1")],
        "another result",
    );

    // Java `Integer == Integer` compares identity; changing `Integer -> int` switches to value.
    assert_refuses_msg(
        "B.java",
        "class B { boolean same(Integer x, Integer y) { return x == y; } }",
        "same(Integer x",
        &[("parameters", "#0 int x, #1")],
        "another result",
    );

    // Java primitive-to-primitive widening `int -> long` keeps value comparison.
    assert_changes(
        "B.java",
        "class B { boolean eq(int x, int y) { return x == y; } }",
        "eq(int x",
        &[("parameters", "#0 long x, #1")],
        &["boolean eq(long x, int y)"],
    );

    // Kotlin `==` is structural equality, not reference identity, so `Integer -> int` is safe.
    let kt_eq = "\
public class B {
    public Integer value() { return 1; }
}
// file: K.kt
fun check(b: B, y: Int): Boolean = b.value() == y";
    assert_changes(
        "B.java",
        kt_eq,
        "value()",
        &[("return_type", "int")],
        &["public int value()"],
    );
}

#[test]
fn kotlin_unannotated_declaration_type_change_is_refused() {
    // Unannotated Kotlin expression-body function changes inferred public signature.
    let kt_fun = "\
public class B {
    public Object fetch() { return \"x\"; }
}
// file: K.kt
fun get(b: B) = b.fetch()";
    assert_refuses_msg(
        "B.java",
        kt_fun,
        "fetch()",
        &[("return_type", "String")],
        "without a written type would have another one",
    );

    // Explicit return type on the Kotlin function keeps its declared type stable.
    let kt_fun_typed = "\
public class B {
    public Object fetch() { return \"x\"; }
}
// file: K.kt
fun get(b: B): Any = b.fetch()";
    assert_changes(
        "B.java",
        kt_fun_typed,
        "fetch()",
        &[("return_type", "String")],
        &["public String fetch()"],
    );

    // Unannotated Kotlin top-level property initialized from the changed Java method.
    let kt_prop = "\
public class B {
    public Object label() { return \"x\"; }
}
// file: K.kt
val total = B().label()";
    assert_refuses_msg(
        "B.java",
        kt_prop,
        "label()",
        &[("return_type", "String")],
        "without a written type would have another one",
    );
}

#[test]
fn covariant_return_types_and_override_annotations_are_preserved() {
    let src = "\
class Base {
    Object produce(int a) { return \"base\"; }
}
class Sub extends Base {
    @Override
    String produce(int a) { return \"sub\"; }
}
class Use {
    String run(Sub s) { return s.produce(1); }
}";

    // Renaming and adding a parameter leaves `Sub`'s covariant `String` return type
    // and `@Override` annotation intact.
    let res = apply_options(
        "Base.java",
        src,
        "produce(int a)",
        &ChangeSignatureOptions {
            name: Some("build".into()),
            parameters: Some(vec![
                existing(0),
                ParameterChange::Added {
                    ty: "boolean".into(),
                    name: "fast".into(),
                    default_value: "true".into(),
                    is_vararg: false,
                },
            ]),
            ..Default::default()
        },
    )
    .expect("covariant return override should update cleanly");

    assert!(res.contains("Object build(int a, boolean fast)"), "{res}");
    assert!(
        res.contains("@Override\n    String build(int a, boolean fast)"),
        "{res}"
    );
    assert!(res.contains("return s.build(1, true);"), "{res}");

    // Changing return type on base updates both declarations while preserving `@Override`.
    let ret_src = "\
class Base {
    CharSequence label(int a) { return \"a\"; }
}
class Sub extends Base {
    @Override
    CharSequence label(int a) { return \"b\"; }
}";
    let ret_res = apply_options(
        "Base.java",
        ret_src,
        "label(int a)",
        &ChangeSignatureOptions {
            return_type: Some("String".into()),
            ..Default::default()
        },
    )
    .expect("return type change across override family");
    assert_eq!(
        ret_res.matches("String label(int a)").count(),
        2,
        "{ret_res}"
    );
    assert!(ret_res.contains("@Override"), "{ret_res}");
}

#[test]
fn narrowing_visibility_in_subclasses_and_across_packages() {
    // Same-package override family can narrow `public` to `protected` or package-private.
    let same_pkg = "\
package p;
public class Base {
    public void work(int a) {}
}
// file: p/Sub.java
package p;
public class Sub extends Base {
    @Override
    public void work(int a) {}
}";
    let to_protected = apply_options(
        "p/Base.java",
        same_pkg,
        "work(int a)",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Protected),
            ..Default::default()
        },
    )
    .expect("same-package narrowing to protected");
    assert!(
        to_protected.contains("protected void work(int a)"),
        "{to_protected}"
    );
    assert!(
        to_protected.contains("@Override\n    public void work(int a)"),
        "{to_protected}"
    );

    // Cross-package override family cannot narrow to package-private.
    let cross_pkg = "\
package p;
public class Base {
    public void work(int a) {}
}
// file: q/Sub.java
package q;
import p.Base;
public class Sub extends Base {
    @Override
    public void work(int a) {}
}";
    assert_refuses_variant(
        "p/Base.java",
        cross_pkg,
        "work(int a)",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Package),
            ..Default::default()
        },
        Refusal::InvalidAccess,
    );

    // Overridden method (`family.len() > 1`) cannot be narrowed to `private`.
    assert_refuses_variant(
        "p/Base.java",
        same_pkg,
        "work(int a)",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Private),
            ..Default::default()
        },
        Refusal::InvalidAccess,
    );

    // Interface method cannot be narrowed to `protected` or package-private.
    let iface = "\
interface Api {
    void work(int a);
}
class Impl implements Api {
    @Override
    public void work(int a) {}
}";
    assert_refuses_variant(
        "Api.java",
        iface,
        "work(int a)",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Protected),
            ..Default::default()
        },
        Refusal::InvalidAccess,
    );
}

#[test]
fn final_static_and_private_non_overriding_methods() {
    // `final` method with no overriders can be narrowed to `private` and renamed.
    let final_src = "\
class Box {
    public final int compute(int a) { return a; }
    int use() { return compute(3); }
}";
    let final_res = apply_options(
        "Box.java",
        final_src,
        "compute(int a)",
        &ChangeSignatureOptions {
            name: Some("calc".into()),
            access: Some(AccessModifier::Private),
            ..Default::default()
        },
    )
    .expect("final method change");
    assert!(
        final_res.contains("private final int calc(int a)"),
        "{final_res}"
    );
    assert!(final_res.contains("return calc(3);"), "{final_res}");

    // `static` method in base is independent of hiding `static` method in subclass.
    let static_src = "\
class Base {
    static int tag(int a) { return a; }
}
class Sub extends Base {
    static int tag(int a) { return a + 1; }
    int use() { return Base.tag(1) + Sub.tag(2); }
}";
    let static_res = apply_options(
        "Base.java",
        static_src,
        "tag(int a)",
        &ChangeSignatureOptions {
            name: Some("baseTag".into()),
            ..Default::default()
        },
    )
    .expect("static method rename only affects Base");
    assert!(
        static_res.contains("static int baseTag(int a) { return a; }"),
        "{static_res}"
    );
    assert!(
        static_res.contains("static int tag(int a) { return a + 1; }"),
        "{static_res}"
    );
    assert!(
        static_res.contains("return Base.baseTag(1) + Sub.tag(2);"),
        "{static_res}"
    );

    // `private` method in base is independent of same-named method in subclass.
    let priv_src = "\
class Base {
    private int helper(int a) { return a; }
    int run() { return helper(5); }
}
class Sub extends Base {
    int helper(int a) { return a * 2; }
}";
    let priv_res = apply_options(
        "Base.java",
        priv_src,
        "helper(int a)",
        &ChangeSignatureOptions {
            name: Some("internalHelper".into()),
            ..Default::default()
        },
    )
    .expect("private method rename only affects Base");
    assert!(
        priv_res.contains("private int internalHelper(int a)"),
        "{priv_res}"
    );
    assert!(priv_res.contains("return internalHelper(5);"), "{priv_res}");
    assert!(
        priv_res.contains("int helper(int a) { return a * 2; }"),
        "{priv_res}"
    );
}

#[test]
fn kotlin_override_compatibility_visibility_return_type_and_vararg() {
    let src = "\
package p;
public class Base {
    protected int handle(int a, String tag) { return a; }
}
// file: p/JavaSub.java
package p;
public class JavaSub extends Base {
    @Override
    protected int handle(int a, String tag) { return a; }
}
// file: q/KtSub.kt
package q
import p.Base
class KtSub : Base() {
    protected override fun handle(a: Int, tag: String): Int = a
}";

    let res = apply_options(
        "p/Base.java",
        src,
        "handle(int a",
        &ChangeSignatureOptions {
            name: Some("process".into()),
            return_type: Some("long".into()),
            access: Some(AccessModifier::Public),
            parameters: Some(vec![
                ParameterChange::Existing {
                    old_index: 0,
                    new_type: Some("long".into()),
                    new_name: Some("id".into()),
                    is_vararg: None,
                },
                ParameterChange::Existing {
                    old_index: 1,
                    new_type: None,
                    new_name: Some("tags".into()),
                    is_vararg: Some(true),
                },
            ]),
            ..Default::default()
        },
    )
    .expect("cross-language override update");

    assert!(
        res.contains("public long process(long id, String... tags)"),
        "{res}"
    );
    assert!(
        res.contains("@Override\n    public long process(long id, String... tags)"),
        "{res}"
    );
    assert!(
        res.contains("public override fun process(id: Long, vararg tags: String): Long"),
        "{res}"
    );
}
