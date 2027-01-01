// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests covering review-round edge cases: used removed parameters,
//! body/overrider/field collisions, recursive and `super.` renames, functional
//! interfaces, vararg toggles, overload ambiguity, static imports, enum
//! constants, implicit `super()`, default expression checking and Kotlin
//! translation, generic family substitution, access narrowing, checked
//! exceptions, delegating overload assignability, and surgical preservation.

use super::*;

fn existing(old_index: usize) -> ParameterChange {
    ParameterChange::Existing {
        old_index,
        new_type: None,
        new_name: None,
        is_vararg: None,
    }
}

#[test]
fn removed_parameter_in_use_refuses_with_used() {
    let src = "\
class Box {
    int f(int a, int b) { return a + b; }
    int use() { return f(1, 2); }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![existing(0)]),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Box.java", src, "f(int a", &opts),
        Err(TransactionError::Refused(Refusal::Used))
    );
}

#[test]
fn body_collisions_and_field_capture_are_refused() {
    // Collides with local variable in body.
    let local_src = "\
class Box {
    int f(int a) {
        int extra = 1;
        return a + extra;
    }
}";
    let add_extra = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "extra".into(),
                default_value: "0".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    assert!(matches!(
        apply_and_verify("Box.java", local_src, "f(int a)", &add_extra),
        Err(TransactionError::Refused(Refusal::InvalidOption(_)))
    ));

    // Collides with pattern variable (`instanceof Tag s`).
    let pattern_src = "\
class Tag {}
class Box {
    boolean f(Object x) {
        if (x instanceof Tag s) { return s != null; }
        return false;
    }
}";
    let add_s = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "s".into(),
                default_value: "0".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    assert!(matches!(
        apply_and_verify("Box.java", pattern_src, "f(Object x)", &add_s),
        Err(TransactionError::Refused(Refusal::InvalidOption(_)))
    ));

    // Collides with an overrider's differently named existing parameter.
    let overrider_src = "\
class Base {
    int f(int a, int b) { return a + b; }
}
class Sub extends Base {
    @Override
    int f(int x, int other) { return x + other; }
}";
    let rename_to_other = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: Some("other".into()),
                is_vararg: None,
            },
            existing(1),
        ]),
        ..Default::default()
    };
    assert!(matches!(
        apply_and_verify("Base.java", overrider_src, "f(int a", &rename_to_other),
        Err(TransactionError::Refused(Refusal::InvalidOption(_)))
    ));

    // Renaming a parameter to a field name used unqualified would silently capture it.
    let field_src = "\
class Box {
    int count;
    void set(int v) { count = v; }
}";
    let capture = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: None,
            new_name: Some("count".into()),
            is_vararg: None,
        }]),
        ..Default::default()
    };
    assert!(matches!(
        apply_and_verify("Box.java", field_src, "set(int v)", &capture),
        Err(TransactionError::Refused(Refusal::InvalidOption(_)))
    ));
}

#[test]
fn recursive_and_super_calls_with_parameter_rename_succeed_without_overlap() {
    let src = "\
class Base {
    int fact(int a) {
        return a <= 1 ? 1 : a * fact(a - 1);
    }
}
class Sub extends Base {
    @Override
    int fact(int a) {
        return super.fact(a);
    }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: Some("n".into()),
                is_vararg: None,
            },
            ParameterChange::Added {
                ty: "int".into(),
                name: "acc".into(),
                default_value: "1".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    let result = apply_and_verify("Base.java", src, "fact(int a)", &opts).unwrap();
    assert!(
        result.contains("return n <= 1 ? 1 : n * fact(n - 1, 1);"),
        "{result}"
    );
    assert!(result.contains("return super.fact(n, 1);"), "{result}");
}

#[test]
fn functional_interface_shape_change_refuses_even_with_delegating_overload() {
    let src = "\
interface Worker {
    int work(int a);
}
class Use {
    Worker w = x -> x + 1;
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "scale".into(),
                default_value: "1".into(),
                is_vararg: false,
            },
        ]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Worker.java", src, "work(int a)", &opts),
        Err(TransactionError::Refused(Refusal::Lambda))
    );
}

#[test]
fn vararg_toggle_erasure_and_call_site_safety() {
    // `int...` -> `int` refuses when a call passes 2 args.
    let multi_src = "\
class Box {
    int sum(int... xs) { return 0; }
    int use() { return sum(1, 2); }
}";
    let to_non_vararg = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: None,
            new_name: None,
            is_vararg: Some(false),
        }]),
        ..Default::default()
    };
    let error = apply_and_verify("Box.java", multi_src, "sum(int... xs)", &to_non_vararg)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("passes other than one argument for `xs`"),
        "{error}"
    );

    // So does a body that uses the parameter as an array.
    let array_src = "\
class Box {
    int sum(int... xs) { return xs.length; }
}";
    let error = apply_and_verify("Box.java", array_src, "sum(int... xs)", &to_non_vararg)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("a use of the parameter at Box.java:2"),
        "{error}"
    );

    // `int...` -> `int` succeeds when every call passes 1 non-array arg.
    let single_src = "\
class Box {
    int id(int... xs) { return 0; }
    int use() { return id(42); }
}";
    let res = apply_and_verify("Box.java", single_src, "id(int... xs)", &to_non_vararg).unwrap();
    assert!(res.contains("int id(int xs)"), "{res}");
    assert!(res.contains("return id(42);"), "{res}");

    // `int[]...` erases to `int[][]` and clashes with existing `f(int[][])`.
    let arr_vararg_src = "\
class Box {
    void f(int[] a) {}
    void f(int[][] b) {}
}";
    let to_vararg = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: None,
            new_name: None,
            is_vararg: Some(true),
        }]),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Box.java", arr_vararg_src, "f(int[] a)", &to_vararg),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
    );
}

#[test]
fn rewritten_call_overload_ambiguity_refuses_with_other_overload() {
    let src = "\
class A {}
class D extends A {}
class Box {
    void f(D d) {}
    void f(A a, int unused) {}
    void use(D d) { f(d, 1); }
}";
    let remove_second = ChangeSignatureOptions {
        parameters: Some(vec![existing(0)]),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Box.java", src, "f(A a", &remove_second),
        Err(TransactionError::Refused(Refusal::OtherOverload(
            SmolStr::new_static("f")
        )))
    );
}

#[test]
fn static_and_kotlin_imports_updated_on_rename() {
    // Sole static method: import renamed in place.
    let sole_src = "\
package p;
public class Util {
    public static int compute(int x) { return x + 1; }
}
// file: q/JavaCaller.java
package q;
import static p.Util.compute;
class JavaCaller {
    int run() { return compute(5); }
}
// file: q/KtCaller.kt
package q
import p.Util.compute
fun runKt(): Int = compute(6)";
    let rename = ChangeSignatureOptions {
        name: Some("calc".into()),
        ..Default::default()
    };
    let sole_res = apply_and_verify("p/Util.java", sole_src, "compute(int x)", &rename).unwrap();
    assert!(
        sole_res.contains("import static p.Util.calc;"),
        "{sole_res}"
    );
    assert!(sole_res.contains("return calc(5);"), "{sole_res}");
    assert!(sole_res.contains("import p.Util.calc"), "{sole_res}");
    assert!(
        sole_res.contains("fun runKt(): Int = calc(6)"),
        "{sole_res}"
    );

    // Overloaded static method: keeps old import AND inserts new import.
    let overloaded_src = "\
package p;
public class Util {
    public static int compute(int x) { return x + 1; }
    public static int compute(int x, int y) { return x + y; }
}
// file: q/JavaCaller.java
package q;
import static p.Util.compute;
class JavaCaller {
    int run() { return compute(5) + compute(1, 2); }
}";
    let over_res =
        apply_and_verify("p/Util.java", overloaded_src, "compute(int x)", &rename).unwrap();
    assert!(
        over_res.contains("import static p.Util.compute;\nimport static p.Util.calc;"),
        "{over_res}"
    );
    assert!(
        over_res.contains("return calc(5) + compute(1, 2);"),
        "{over_res}"
    );
}

#[test]
fn enum_constant_constructor_calls_and_enum_access_rules() {
    let src = "\
enum Color {
    RED(1),
    BLUE(2);
    Color(int code) {}
}";
    let add_flag = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "boolean".into(),
                name: "bright".into(),
                default_value: "true".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    let res = apply_and_verify("Color.java", src, "Color(int code)", &add_flag).unwrap();
    assert!(res.contains("RED(1, true)"), "{res}");
    assert!(res.contains("BLUE(2, true)"), "{res}");

    // Zero-arg enum constants (`A, B`) gain `(default)`.
    let zero_src = "\
enum Kind {
    A, B;
    Kind() {}
}";
    let add_code = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Added {
            ty: "int".into(),
            name: "code".into(),
            default_value: "0".into(),
            is_vararg: false,
        }]),
        ..Default::default()
    };
    let zero_res = apply_and_verify("Kind.java", zero_src, "Kind()", &add_code).unwrap();
    assert!(zero_res.contains("A(0), B(0);"), "{zero_res}");

    // Enum constructor cannot become `public` (JLS 8.9.2).
    let bad_access = ChangeSignatureOptions {
        access: Some(AccessModifier::Public),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Color.java", src, "Color(int code)", &bad_access),
        Err(TransactionError::Refused(Refusal::InvalidAccess))
    );
}

#[test]
fn implicit_super_constructor_calls_insert_super_or_refuse_default_ctor() {
    let explicit_sub = "\
class Base {
    Base() {}
}
class Sub extends Base {
    Sub(int x) {
        int y = x + 1;
    }
}";
    let add_param = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Added {
            ty: "int".into(),
            name: "seed".into(),
            default_value: "7".into(),
            is_vararg: false,
        }]),
        ..Default::default()
    };
    let res = apply_and_verify("Base.java", explicit_sub, "Base()", &add_param).unwrap();
    assert!(res.contains("super(7);"), "{res}");

    let implicit_sub = "\
class Base {
    Base() {}
}
class Sub extends Base {}";
    let error = apply_and_verify("Base.java", implicit_sub, "Base()", &add_param)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("`Sub` calls the constructor without naming it"),
        "{error}"
    );
}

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
