// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `signature/rules.rs`: functional-interface
//! protection, record accessors and canonical constructors, enum/class/interface
//! access rules across Java versions, delegating-overload return and parameter
//! assignability, Java 8 interface-delegate gating, multi-interface diamond
//! refusal, and delegating self-call detection.

use vlie_ide_change_signature::refactor_signature::ChangeSignatureOptions;
use vlie_ide_change_signature::refactor_signature::options::{AccessModifier, ParameterChange};
use vlie_ide_edit::code_action_api::Refusal;
use vlie_ide_edit::transaction::TransactionError;

use super::{
    added, apply_options, apply_with_java_version, assert_changes, assert_refuses_reason, existing,
};

#[test]
fn functional_interface_refuses_shape_and_removed_exception_changes() {
    let sam = "\
class MyErr extends Exception {}
@FunctionalInterface
interface Fn {
    int apply(int a) throws MyErr;
}";
    let add_param = ChangeSignatureOptions {
        parameters: Some(vec![existing(0), added("int", "b", "0")]),
        ..Default::default()
    };
    let drop_param = ChangeSignatureOptions {
        parameters: Some(vec![]),
        ..Default::default()
    };
    let retype_param = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: Some("long".into()),
            new_name: None,
            is_vararg: None,
        }]),
        ..Default::default()
    };
    let change_ret = ChangeSignatureOptions {
        return_type: Some("long".into()),
        ..Default::default()
    };
    let drop_throws = ChangeSignatureOptions {
        throws: Some(vec![]),
        ..Default::default()
    };
    for opts in [
        &add_param,
        &drop_param,
        &retype_param,
        &change_ret,
        &drop_throws,
    ] {
        assert_eq!(
            apply_options("Fn.java", sam, "apply(int a)", opts),
            Err(TransactionError::Refused(Refusal::Lambda))
        );
    }

    // A non-functional parent interface with a functional sub-interface in the
    // workspace is also protected with `Refusal::Lambda`.
    let sub_functional = "\
interface TwoAbstract {
    void first(int a);
    void second();
}
interface OneAbstract extends TwoAbstract {
    @Override
    default void second() {}
}";
    assert_eq!(
        apply_options(
            "TwoAbstract.java",
            sub_functional,
            "first(int a)",
            &add_param
        ),
        Err(TransactionError::Refused(Refusal::Lambda))
    );
}

#[test]
fn functional_interface_allows_non_shape_changes_and_non_abstract_members() {
    let sam = "\
@FunctionalInterface
interface Fn {
    int apply(int a);
    default int helper(int x) { return apply(x); }
    static int zero(int x) { return x; }
}";
    assert_changes(
        "Fn.java",
        sam,
        "apply(int a)",
        &[("name", "invoke")],
        &["int invoke(int a);", "return invoke(x);"],
    );
    assert_changes(
        "Fn.java",
        sam,
        "apply(int a)",
        &[("parameters", "#0 int input")],
        &["int apply(int input);"],
    );
    assert_changes(
        "Fn.java",
        sam,
        "helper(int x)",
        &[("parameters", "#0, int delta = 1")],
        &["default int helper(int x, int delta)"],
    );
    assert_changes(
        "Fn.java",
        sam,
        "zero(int x)",
        &[("parameters", "#0, int y = 0")],
        &["static int zero(int x, int y)"],
    );

    let non_sam = "interface PairOps {\n    int first(int a);\n    int second(int b);\n}";
    assert_changes(
        "PairOps.java",
        non_sam,
        "first(int a)",
        &[("parameters", "#0, int extra = 0")],
        &["int first(int a, int extra);"],
    );
}

#[test]
fn record_accessor_refuses_every_mutation_but_allows_non_accessors() {
    let src = "\
class MyErr extends Exception {}
public record Point(int x, int y) {
    public int x() { return x; }
    int x(int scale) { return x * scale; }
    int sum() { return x + y; }
}";
    let reason = "a record's accessor follows its component; change the component instead";
    for answers in [
        &[("name", "getX")][..],
        &[("parameters", "int extra = 0")][..],
        &[("return_type", "long")][..],
        &[("throws", "MyErr")][..],
        &[("access", "protected")][..],
    ] {
        assert_refuses_reason("Point.java", src, "x()", answers, reason);
    }

    assert_changes(
        "Point.java",
        src,
        "x(int scale)",
        &[("name", "scaledX"), ("parameters", "#0, int offset = 0")],
        &["int scaledX(int scale, int offset)"],
    );
    assert_changes(
        "Point.java",
        src,
        "sum()",
        &[("name", "total"), ("return_type", "long")],
        &["long total()"],
    );
}

#[test]
fn record_canonical_constructor_enforces_params_throws_and_access_rules() {
    let pub_record = "\
class MyErr extends Exception {}
public record Point(int x, int y) {
    public Point(int x, int y) { this.x = x; this.y = y; }
}";
    let reason =
        "a record's canonical constructor follows its components; change the components instead";
    assert_refuses_reason(
        "Point.java",
        pub_record,
        "Point(int x, int y) { this",
        &[("parameters", "#0, #1, int z = 0")],
        reason,
    );
    assert_refuses_reason(
        "Point.java",
        pub_record,
        "Point(int x, int y) { this",
        &[("throws", "MyErr")],
        reason,
    );

    for access in [
        AccessModifier::Protected,
        AccessModifier::Package,
        AccessModifier::Private,
    ] {
        assert_eq!(
            apply_options(
                "Point.java",
                pub_record,
                "Point(int x, int y) { this",
                &ChangeSignatureOptions {
                    access: Some(access),
                    ..Default::default()
                },
            ),
            Err(TransactionError::Refused(Refusal::InvalidAccess)),
            "expected InvalidAccess for {access:?}"
        );
    }

    let pkg_record = "record LocalPoint(int x) {\n    LocalPoint(int x) { this.x = x; }\n}";
    assert_eq!(
        apply_options(
            "LocalPoint.java",
            pkg_record,
            "LocalPoint(int x) { this",
            &ChangeSignatureOptions {
                access: Some(AccessModifier::Private),
                ..Default::default()
            },
        ),
        Err(TransactionError::Refused(Refusal::InvalidAccess))
    );
    let widened = apply_options(
        "LocalPoint.java",
        pkg_record,
        "LocalPoint(int x) { this",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Public),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(widened.contains("public LocalPoint(int x)"), "{widened}");
}

#[test]
fn enum_constructor_access_rules_forbid_public_and_protected() {
    let src = "enum Color {\n    RED(1);\n    Color(int code) {}\n}";
    for forbidden in [AccessModifier::Public, AccessModifier::Protected] {
        assert_eq!(
            apply_options(
                "Color.java",
                src,
                "Color(int code)",
                &ChangeSignatureOptions {
                    access: Some(forbidden),
                    ..Default::default()
                },
            ),
            Err(TransactionError::Refused(Refusal::InvalidAccess))
        );
    }

    let to_private = apply_options(
        "Color.java",
        src,
        "Color(int code)",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Private),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        to_private.contains("private Color(int code)"),
        "{to_private}"
    );

    let priv_src = "enum Color {\n    RED(1);\n    private Color(int code) {}\n}";
    let to_pkg = apply_options(
        "Color.java",
        priv_src,
        "Color(int code)",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Package),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(to_pkg.contains("    Color(int code)"), "{to_pkg}");
}

#[test]
fn class_method_access_rules_for_package_and_private() {
    let cross_pkg = "\
package p;
public class Base { public void run() {} }
// file: q/Sub.java
package q;
import p.Base;
public class Sub extends Base { @Override public void run() {} }";
    for bad in [AccessModifier::Package, AccessModifier::Private] {
        assert_eq!(
            apply_options(
                "p/Base.java",
                cross_pkg,
                "run()",
                &ChangeSignatureOptions {
                    access: Some(bad),
                    ..Default::default()
                },
            ),
            Err(TransactionError::Refused(Refusal::InvalidAccess))
        );
    }
    let to_prot = apply_options(
        "p/Base.java",
        cross_pkg,
        "run()",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Protected),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(to_prot.contains("protected void run()"), "{to_prot}");

    let same_pkg = "\
package p;
public class Base { public void run() {} }
// file: p/Sub.java
package p;
public class Sub extends Base { @Override public void run() {} }";
    assert_eq!(
        apply_options(
            "p/Base.java",
            same_pkg,
            "run()",
            &ChangeSignatureOptions {
                access: Some(AccessModifier::Private),
                ..Default::default()
            },
        ),
        Err(TransactionError::Refused(Refusal::InvalidAccess))
    );
    let to_pkg = apply_options(
        "p/Base.java",
        same_pkg,
        "run()",
        &ChangeSignatureOptions {
            access: Some(AccessModifier::Package),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        to_pkg.contains("public class Base { void run() {} }"),
        "{to_pkg}"
    );
    assert!(
        to_pkg.contains("@Override public void run() {}"),
        "{to_pkg}"
    );

    let abstract_only = "abstract class Base { protected abstract void run(); }";
    assert_eq!(
        apply_options(
            "Base.java",
            abstract_only,
            "run()",
            &ChangeSignatureOptions {
                access: Some(AccessModifier::Private),
                ..Default::default()
            },
        ),
        Err(TransactionError::Refused(Refusal::InvalidAccess))
    );
}

#[test]
fn interface_method_access_rules_across_java_versions() {
    let iface_abstract = "interface Api { void a(); void b(); }";
    for forbidden in [
        AccessModifier::Protected,
        AccessModifier::Package,
        AccessModifier::Private,
    ] {
        assert_eq!(
            apply_options(
                "Api.java",
                iface_abstract,
                "a()",
                &ChangeSignatureOptions {
                    access: Some(forbidden),
                    ..Default::default()
                },
            ),
            Err(TransactionError::Refused(Refusal::InvalidAccess))
        );
    }

    let iface_overridden = "\
interface Api { default void run() {} }
class Impl implements Api { @Override public void run() {} }";
    assert_eq!(
        apply_options(
            "Api.java",
            iface_overridden,
            "run()",
            &ChangeSignatureOptions {
                access: Some(AccessModifier::Private),
                ..Default::default()
            },
        ),
        Err(TransactionError::Refused(Refusal::InvalidAccess))
    );

    let iface_body = "interface Api {\n    default void helper() {}\n    static void util() {}\n}";
    let to_private = ChangeSignatureOptions {
        access: Some(AccessModifier::Private),
        ..Default::default()
    };
    for needle in ["helper()", "util()"] {
        assert_eq!(
            apply_with_java_version(8, &[("Api.java", iface_body)], needle, &to_private),
            Err(TransactionError::Refused(Refusal::InvalidAccess))
        );
    }
    let j9_default =
        apply_with_java_version(9, &[("Api.java", iface_body)], "helper()", &to_private).unwrap();
    assert!(j9_default.contains("private void helper()"), "{j9_default}");
    let j9_static =
        apply_with_java_version(9, &[("Api.java", iface_body)], "util()", &to_private).unwrap();
    assert!(
        j9_static.contains("private static void util()"),
        "{j9_static}"
    );
}

#[test]
fn delegating_return_type_assignability_rules() {
    let val_src = "\
class Box {
    int getInt(int a) { return a; }
    String getStr(int a) { return \"s\"; }
    Object getObj(int a) { return \"s\"; }
    long getLong(int a) { return a; }
}";
    assert_refuses_reason(
        "Box.java",
        val_src,
        "getInt(int a)",
        &[
            ("name", "runInt"),
            ("return_type", "void"),
            ("keep_delegating_overload", "true"),
        ],
        "a delegating overload cannot return a value from a void method",
    );
    let ret_mismatch = "new return type is not assignable to the delegating overload's return type";
    assert_refuses_reason(
        "Box.java",
        val_src,
        "getInt(int a)",
        &[
            ("name", "getWide"),
            ("return_type", "long"),
            ("keep_delegating_overload", "true"),
        ],
        ret_mismatch,
    );
    assert_refuses_reason(
        "Box.java",
        val_src,
        "getStr(int a)",
        &[
            ("name", "getAny"),
            ("return_type", "Object"),
            ("keep_delegating_overload", "true"),
        ],
        ret_mismatch,
    );
    assert_changes(
        "Box.java",
        val_src,
        "getObj(int a)",
        &[
            ("name", "getText"),
            ("return_type", "String"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "String getText(int a)",
            "Object getObj(int a) { return getText(a); }",
        ],
    );
    assert_changes(
        "Box.java",
        val_src,
        "getLong(int a)",
        &[
            ("name", "getSmall"),
            ("return_type", "int"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "int getSmall(int a)",
            "long getLong(int a) { return getSmall(a); }",
        ],
    );
}

#[test]
fn delegating_parameter_forwarding_and_vararg_assignability_rules() {
    let src = "\
class Box {
    void takeLong(long x) {}
    void takeObj(Object x) {}
    void takeInt(int x) {}
    void takeStr(String x) {}
    void takeVararg(String... xs) {}
    void takeArr(String[] xs) {}
}";
    let not_assignable =
        "old parameter type is not assignable to the new parameter type in the delegating overload";
    for (needle, name, params) in [
        ("takeLong(long x)", "takeLong2", "#0 int x"),
        ("takeObj(Object x)", "takeObj2", "#0 String x"),
        ("takeVararg(String... xs)", "takeSingle", "#0 String xs"),
    ] {
        assert_refuses_reason(
            "Box.java",
            src,
            needle,
            &[
                ("name", name),
                ("parameters", params),
                ("keep_delegating_overload", "true"),
            ],
            not_assignable,
        );
    }

    for (needle, name, params, expected) in [
        (
            "takeInt(int x)",
            "takeIntWide",
            "#0 long x",
            "void takeInt(int x) { takeIntWide(x); }",
        ),
        (
            "takeStr(String x)",
            "takeStrVar",
            "#0 Object... x",
            "void takeStr(String x) { takeStrVar(x); }",
        ),
        (
            "takeVararg(String... xs)",
            "takeVarArr",
            "#0 Object[] xs",
            "void takeVararg(String... xs) { takeVarArr(xs); }",
        ),
        (
            "takeArr(String[] xs)",
            "takeArrVar",
            "#0 Object... xs",
            "void takeArr(String[] xs) { takeArrVar(xs); }",
        ),
    ] {
        assert_changes(
            "Box.java",
            src,
            needle,
            &[
                ("name", name),
                ("parameters", params),
                ("keep_delegating_overload", "true"),
            ],
            &[expected],
        );
    }
}

#[test]
fn delegating_interface_java_version_and_multi_interface_diamond_rules() {
    let iface = "interface Api { void f(int a); void g(); }";
    let delegate_add = ChangeSignatureOptions {
        parameters: Some(vec![existing(0), added("int", "b", "0")]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    let err_j7 =
        apply_with_java_version(7, &[("Api.java", iface)], "f(int a)", &delegate_add).unwrap_err();
    assert!(
        matches!(err_j7, TransactionError::Refused(Refusal::InvalidOption(_)))
            && err_j7
                .to_string()
                .contains("interface delegating overloads require Java 8 or later"),
        "{err_j7}"
    );
    let ok_j8 =
        apply_with_java_version(8, &[("Api.java", iface)], "f(int a)", &delegate_add).unwrap();
    assert!(
        ok_j8.contains("default void f(int a) { f(a, 0); }"),
        "{ok_j8}"
    );

    let diamond = "\
interface A { void f(int a); void aOnly(); }
interface B { void f(int a); void bOnly(); }
class C implements A, B {
    @Override public void f(int a) {}
    @Override public void aOnly() {}
    @Override public void bOnly() {}
}";
    assert_refuses_reason(
        "A.java",
        diamond,
        "f(int a)",
        &[
            ("parameters", "#0, int b = 0"),
            ("keep_delegating_overload", "true"),
        ],
        "a class would inherit a delegating overload from each of its interfaces",
    );
}

#[test]
fn delegating_self_call_detection_same_arity_varargs_and_allowed_cases() {
    let self_call = "the delegating overload would call itself";
    for (src, needle, params) in [
        ("class B { void f(int a) {} }", "f(int a)", "#0 long a"),
        (
            "class B { void f(String s) {} }",
            "f(String s)",
            "#0 Object s",
        ),
        (
            "class B { void f(Object... xs) {} }",
            "f(Object... xs)",
            "int a = 1, #0",
        ),
        (
            "class B { void f(int... xs) {} }",
            "f(int... xs)",
            "int a = 1, int b = 2",
        ),
    ] {
        assert_refuses_reason(
            "B.java",
            src,
            needle,
            &[("parameters", params), ("keep_delegating_overload", "true")],
            self_call,
        );
    }

    let reorder_distinct = "\
class B {
    void f(String a, Object b) {}
    void use(Object o) { f(\"s\", o); }
}";
    assert_changes(
        "B.java",
        reorder_distinct,
        "f(String a",
        &[
            ("parameters", "#1, #0"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "void f(Object b, String a)",
            "void f(String a, Object b) { f(b, a); }",
            "f(\"s\", o);",
        ],
    );

    assert_changes(
        "B.java",
        "class B { void f(int a) {} }",
        "f(int a)",
        &[
            ("name", "g"),
            ("parameters", "#0 long a"),
            ("keep_delegating_overload", "true"),
        ],
        &["void g(long a)", "void f(int a) { g(a); }"],
    );
}
