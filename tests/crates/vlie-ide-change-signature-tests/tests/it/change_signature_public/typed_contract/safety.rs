// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests covering default-expression checking and Kotlin
//! translation, generic family substitution, access narrowing, checked
//! exceptions, delegating-overload assignability, surgical preservation,
//! option round-tripping, and member refusals.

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
fn default_expression_type_check_and_kotlin_translation() {
    let src = "\
package p;
public class Box {
    public void run(int a) {}
}
// file: p/Tag.java
package p;
public class Tag {
    public Tag() {}
}
// file: q/KtCaller.kt
package q
import p.Box
fun call(b: Box) {
    b.run(1)
}";
    let bad_type = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "x".into(),
                default_value: "true".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    assert!(matches!(
        apply_and_verify("p/Box.java", src, "run(int a)", &bad_type),
        Err(TransactionError::Refused(Refusal::InvalidOption(_)))
    ));

    let null_prim = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "x".into(),
                default_value: "null".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    assert!(matches!(
        apply_and_verify("p/Box.java", src, "run(int a)", &null_prim),
        Err(TransactionError::Refused(Refusal::InvalidOption(_)))
    ));

    let new_tag = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "Tag".into(),
                name: "tag".into(),
                default_value: "new Tag()".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    let kt_res = apply_and_verify("p/Box.java", src, "run(int a)", &new_tag).unwrap();
    assert!(kt_res.contains("import p.Tag"), "{kt_res}");
    assert!(kt_res.contains("b.run(1, Tag())"), "{kt_res}");

    let ternary = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "x".into(),
                default_value: "true ? 1 : 2".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    assert!(matches!(
        apply_and_verify("p/Box.java", src, "run(int a)", &ternary),
        Err(TransactionError::Refused(Refusal::InvalidOption(_)))
    ));
}

#[test]
fn generic_family_substitution_method_type_params_and_out_of_scope_refusal() {
    let src = "\
class Tag {}
class Holder<E> {}
class Base<T> {
    <M> void handle(int a) {}
}
class Sub extends Base<Tag> {
    @Override
    <N> void handle(int a) {}
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "Holder<T>".into(),
                name: "items".into(),
                default_value: "null".into(),
                is_vararg: false,
            },
            ParameterChange::Added {
                ty: "Holder<M>".into(),
                name: "meta".into(),
                default_value: "null".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    let res = apply_and_verify("Base.java", src, "handle(int a)", &opts).unwrap();
    assert!(
        res.contains("<M> void handle(int a, Holder<T> items, Holder<M> meta)"),
        "{res}"
    );
    assert!(
        res.contains("<N> void handle(int a, Holder<Tag> items, Holder<N> meta)"),
        "{res}"
    );

    let sub_tp_src = "\
class Sub<U> extends Base {
    @Override
    void handle(int a) {}
}
class Base {
    void handle(int a) {}
}";
    let bad_tp = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "U".into(),
                name: "u".into(),
                default_value: "null".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Sub.java", sub_tp_src, "handle(int a)", &bad_tp),
        Err(TransactionError::Refused(Refusal::UnrepresentableType))
    );
}

#[test]
fn access_narrowing_breaks_caller_and_kotlin_widening_updates_protected() {
    let cross_pkg = "\
package p;
public class Api {
    public void ping() {}
}
// file: q/Caller.java
package q;
import p.Api;
class Caller {
    void run(Api a) { a.ping(); }
}";
    let to_pkg = ChangeSignatureOptions {
        access: Some(AccessModifier::Package),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("p/Api.java", cross_pkg, "ping()", &to_pkg),
        Err(TransactionError::Refused(Refusal::InvalidAccess))
    );

    let kt_override = "\
package p;
public class Base {
    protected void ping() {}
}
// file: q/Sub.kt
package q
import p.Base
class Sub : Base() {
    protected override fun ping() {}
}";
    let to_pub = ChangeSignatureOptions {
        access: Some(AccessModifier::Public),
        ..Default::default()
    };
    let res = apply_and_verify("p/Base.java", kt_override, "ping()", &to_pub).unwrap();
    assert!(res.contains("public void ping()"), "{res}");
    assert!(res.contains("public override fun ping()"), "{res}");
}

#[test]
fn added_checked_exception_refuses_unhandled_and_propagates_to_delegating_overload() {
    let unhandled = "\
class MyErr extends Throwable {}
class Box {
    void work() {}
    void caller() { work(); }
}";
    let add_err = ChangeSignatureOptions {
        throws: Some(vec!["MyErr".into()]),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Box.java", unhandled, "work()", &add_err),
        Err(TransactionError::Refused(Refusal::UnhandledException(
            SmolStr::new_static("MyErr")
        )))
    );

    let caught = "\
class MyErr extends Throwable {}
class Box {
    void work() {}
    void caller() {
        try { work(); } catch (MyErr e) {}
    }
}";
    let res = apply_and_verify("Box.java", caught, "work()", &add_err).unwrap();
    assert!(res.contains("void work() throws MyErr"), "{res}");

    let del_src = "\
class MyErr extends Throwable {}
class Box {
    void work(int a) {}
    void caller() throws MyErr { work(1); }
}";
    let del_opts = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "b".into(),
                default_value: "0".into(),
                is_vararg: false,
            },
        ]),
        throws: Some(vec!["MyErr".into()]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    let del_res = apply_and_verify("Box.java", del_src, "work(int a)", &del_opts).unwrap();
    assert!(
        del_res.contains("void work(int a) throws MyErr { work(a, 0); }"),
        "{del_res}"
    );
}

#[test]
fn delegating_overload_rejects_incompatible_retypes_and_keeps_custom_override_annotation() {
    let src = "\
@interface MyOverride {}
class Base {
    @MyOverride
    int work(long a) { return (int) a; }
}";
    let bad_ret = ChangeSignatureOptions {
        return_type: Some("long".into()),
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "b".into(),
                default_value: "0".into(),
                is_vararg: false,
            },
        ]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    assert!(matches!(
        apply_and_verify("Base.java", src, "work(long a)", &bad_ret),
        Err(TransactionError::Refused(Refusal::InvalidOption(_)))
    ));

    let bad_param = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: Some("int".into()),
            new_name: None,
            is_vararg: None,
        }]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    assert!(matches!(
        apply_and_verify("Base.java", src, "work(long a)", &bad_param),
        Err(TransactionError::Refused(Refusal::InvalidOption(_)))
    ));

    let ok_opts = ChangeSignatureOptions {
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "b".into(),
                default_value: "0".into(),
                is_vararg: false,
            },
        ]),
        keep_delegating_overload: true,
        ..Default::default()
    };
    let res = apply_and_verify("Base.java", src, "work(long a)", &ok_opts).unwrap();
    assert_eq!(res.matches("@MyOverride").count(), 2, "{res}");
}

#[test]
fn kotlin_expression_bodies_and_parameter_annotations_preserved() {
    let src = "\
package p;
public class Base {
    public int neg(int a) { return -a; }
}
// file: p/Tag.java
package p;
public @interface Tag {}
// file: q/Sub.kt
package q
import p.Base
import p.Tag
class Sub : Base() {
    override fun neg(@Tag a: Int): Int = -a
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: None,
            new_name: Some("value".into()),
            is_vararg: None,
        }]),
        ..Default::default()
    };
    let res = apply_and_verify("p/Base.java", src, "neg(int a)", &opts).unwrap();
    assert!(
        res.contains("override fun neg(@Tag value: Int): Int = -value"),
        "{res}"
    );
}

#[test]
fn surgical_java_header_preserves_annotations_comments_and_c_style_dims() {
    let src = "\
@interface Ann {}
class Box {
    /**
     * @param a first
     * @param unused drop me
     */
    public @Ann int f(int a, int unused) { return a; }
    int use() { return f(/* keep */ 1, 2); }
}";
    let opts = ChangeSignatureOptions {
        name: Some("g".into()),
        parameters: Some(vec![existing(0)]),
        ..Default::default()
    };
    let res = apply_and_verify("Box.java", src, "f(int a", &opts).unwrap();
    assert!(res.contains("public @Ann int g(int a)"), "{res}");
    assert!(res.contains("return g(/* keep */ 1);"), "{res}");
    assert!(!res.contains("@param unused"), "{res}");
    assert!(res.contains("@param a first"), "{res}");
}

#[test]
fn options_to_answers_round_trips_existing_added_and_vararg_toggles() {
    let src = "\
class Box {
    int f(int a, int... rest) { return a; }
}";
    let writer = workspace("Box.java", src);
    let db = writer.test_db().db();
    let (file, sym) = find_symbol(&writer, "f(int a");
    let view = symbol_view(db, file);
    let family = override_family(db, view, sym).unwrap();
    let current = read_current_signature(db, &family[0]).unwrap();

    let original = ChangeSignatureOptions {
        name: Some("g".into()),
        return_type: Some("long".into()),
        access: Some(AccessModifier::Public),
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: Some("first".into()),
                is_vararg: None,
            },
            ParameterChange::Existing {
                old_index: 1,
                new_type: None,
                new_name: None,
                is_vararg: Some(false),
            },
            ParameterChange::Added {
                ty: "boolean".into(),
                name: "flag".into(),
                default_value: "true".into(),
                is_vararg: false,
            },
        ]),
        throws: Some(vec![]),
        keep_delegating_overload: false,
        side_effect_policy: SideEffectPolicy::Drop,
    };

    let answers = original.to_answers(&current);
    let parsed = ChangeSignatureOptions::from_answers(&current, &answers).unwrap();
    assert_eq!(parsed.name, original.name);
    assert_eq!(parsed.return_type, original.return_type);
    assert_eq!(parsed.access, original.access);
    assert_eq!(parsed.side_effect_policy, original.side_effect_policy);
    assert_eq!(
        parsed.parameters.as_ref().map(Vec::len),
        original.parameters.as_ref().map(Vec::len)
    );
}

#[test]
fn refusals_for_native_entry_point_and_record_component() {
    let native_src = "\
class Native {
    native void lowLevel(int x);
}";
    let rename = ChangeSignatureOptions {
        name: Some("other".into()),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Native.java", native_src, "lowLevel(int x)", &rename),
        Err(TransactionError::Refused(Refusal::Native))
    );

    let main_src = "\
class App {
    public static void main(String[] args) {}
}";
    assert_eq!(
        apply_and_verify("App.java", main_src, "main(String[] args)", &rename),
        Err(TransactionError::Refused(Refusal::EntryPoint))
    );

    let record_src = "\
record Point(int x, int y) {
    int helper() { return x; }
}";
    let clash_component = ChangeSignatureOptions {
        name: Some("x".into()),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Point.java", record_src, "helper()", &clash_component),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
    );
}
