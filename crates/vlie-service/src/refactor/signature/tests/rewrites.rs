// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Multi-file rewrite fixtures for Java change signature: override families,
//! side-effect locals, Kotlin callers, callable references, delegating
//! overloads, constructors, and nested calls.

use super::*;

#[test]
fn adding_parameter_with_default_updates_declaration_two_overriders_and_every_call() {
    let src = "\
package p;
// untouched header comment
public class Base {
    public int work(int a) {
        // body comment stays identical
        return a + 1;
    }
}
// file: p/Tag.java
package p;
public class Tag {
    public static Tag empty() { return new Tag(); }
}
// file: p/SubA.java
package p;
public class SubA extends Base {
    @Override
    public int work(int a) {
        return a * 2;
    }
}
// file: q/SubB.java
package q;
import p.Base;
public class SubB extends Base {
    @Override
    public int work(int a) {
        return a * 3;
    }
}
// file: q/Caller.java
package q;
import p.Base;
import p.SubA;
class Caller {
    int use(Base b, SubA a, SubB sb) {
        return b.work(1) + a.work(2) + sb.work(3);
    }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Added {
                ty: "Tag".into(),
                name: "tag".into(),
                default_value: "Tag.empty()".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    let result = apply_and_verify("p/Base.java", src, "work(int a)", &opts).unwrap();
    assert_eq!(
        result.matches("public int work(int a, Tag tag)").count(),
        3,
        "{result}"
    );
    assert_eq!(result.matches("import p.Tag;").count(), 2, "{result}");
    assert!(
        result.contains(
            "return b.work(1, Tag.empty()) + a.work(2, Tag.empty()) + sb.work(3, Tag.empty());"
        ),
        "{result}"
    );
    // Untouched comments remain byte-identical (REQ-1442).
    assert!(result.contains("// untouched header comment"), "{result}");
    assert!(
        result.contains("// body comment stays identical"),
        "{result}"
    );
}

#[test]
fn retyping_and_renaming_update_family_imports_and_body_uses() {
    let src = "\
package p;
public class Base {
    /**
     * Computes a value.
     * @param a the input
     */
    protected int compute(int a) {
        return a + 1;
    }
}
// file: p/MyErr.java
package p;
public class MyErr extends Throwable {}
// file: q/Sub.java
package q;
import p.Base;
public class Sub extends Base {
    @Override
    protected int compute(int a) {
        return a + 2;
    }
}
// file: q/Use.java
package q;
import p.Base;
import p.MyErr;
class Use {
    long run(Base b) throws MyErr {
        return b.compute(1);
    }
}";
    let opts = ChangeSignatureOptions {
        name: Some("calc".into()),
        return_type: Some("long".into()),
        access: Some(AccessModifier::Public),
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: Some("long".into()),
            new_name: Some("count".into()),
            is_vararg: None,
        }]),
        throws: Some(vec!["MyErr".into()]),
        ..Default::default()
    };
    let result = apply_and_verify("p/Base.java", src, "compute(int a)", &opts).unwrap();
    assert_eq!(
        result
            .matches("public long calc(long count) throws MyErr")
            .count(),
        2,
        "{result}"
    );
    assert!(result.contains("import p.MyErr;"), "{result}");
    assert!(result.contains("return count + 1;"), "{result}");
    assert!(result.contains("return count + 2;"), "{result}");
    assert!(result.contains("@param count the input"), "{result}");
    assert!(result.contains("return b.calc(1);"), "{result}");
    // `@Override\n    ` stays byte-identical above the rewritten header.
    assert!(
        result.contains("@Override\n    public long calc(long count) throws MyErr"),
        "{result}"
    );
}

#[test]
fn reordering_side_effecting_arguments_introduces_locals_in_original_order() {
    let src = "\
class Label {
    int len() { return 2; }
}
class Box {
    static int combine(int a, Label b) { return a + b.len(); }
    static int first() { return 1; }
    static Label second() { return new Label(); }
    int run() {
        return combine(first(), second());
    }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 1,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
        ]),
        ..Default::default()
    };
    let result = apply_and_verify("Box.java", src, "combine(int a", &opts).unwrap();
    let expected = "\
class Label {
    int len() { return 2; }
}
class Box {
    static int combine(Label b, int a) { return a + b.len(); }
    static int first() { return 1; }
    static Label second() { return new Label(); }
    int run() {
        int a = first();
        Label b = second();
        return combine(b, a);
    }
}";
    assert_eq!(result, expected);
}

#[test]
fn reordering_side_effecting_kotlin_positional_call_introduces_vals_in_original_order() {
    let src = "\
package p;
public class Box {
    public static int combine(int a, long b) { return a + (int) b; }
}
// file: q/Use.kt
package q
import p.Box
fun first(): Int = 1
fun second(): Long = 2L
fun run(): Int {
    return Box.combine(first(), second())
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 1,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
        ]),
        ..Default::default()
    };
    let result = apply_and_verify("p/Box.java", src, "combine(int a", &opts).unwrap();
    assert!(
        result.contains("val a = first()\n    val b = second()\n    return Box.combine(b, a)"),
        "{result}"
    );
}

#[test]
fn removing_parameter_hoists_or_drops_side_effecting_argument_per_policy() {
    let src = "\
class Box {
    static int take(int kept, int dropped) { return kept; }
    static int side() { return 7; }
    int run() {
        return take(1, side());
    }
}";
    let keep = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 0,
            new_type: None,
            new_name: None,
            is_vararg: None,
        }]),
        side_effect_policy: SideEffectPolicy::KeepAsStatement,
        ..Default::default()
    };
    let res_keep = apply_and_verify("Box.java", src, "take(int kept", &keep).unwrap();
    assert!(
        res_keep.contains("side();\n        return take(1);"),
        "{res_keep}"
    );

    let drop_opts = ChangeSignatureOptions {
        side_effect_policy: SideEffectPolicy::Drop,
        ..keep.clone()
    };
    let res_drop = apply_and_verify("Box.java", src, "take(int kept", &drop_opts).unwrap();
    assert!(!res_drop.contains("side();"), "{res_drop}");
    assert!(res_drop.contains("return take(1);"), "{res_drop}");

    let refuse_opts = ChangeSignatureOptions {
        side_effect_policy: SideEffectPolicy::Refuse,
        ..keep
    };
    assert_eq!(
        apply_and_verify("Box.java", src, "take(int kept", &refuse_opts),
        Err(TransactionError::Refused(Refusal::EvaluationOrder))
    );
}

#[test]
fn kotlin_caller_with_positional_and_named_arguments_updated_in_same_transaction() {
    let src = "\
package p;
public class Api {
    public int format(int a, long b) { return a + (int) b; }
}
// file: q/KtApi.kt
package q
import p.Api
class KtApi : Api() {
    override fun format(a: Int, b: Long): Int = a + b.toInt()
}
// file: q/Caller.kt
package q
import p.Api
fun callBoth(api: Api, kt: KtApi): Int {
    val x = api.format(1, 2L)
    val y = kt.format(b = 3L, a = 4)
    return x + y
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 1,
                new_type: None,
                new_name: Some("label".into()),
                is_vararg: None,
            },
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: Some("count".into()),
                is_vararg: None,
            },
            ParameterChange::Added {
                ty: "boolean".into(),
                name: "flag".into(),
                default_value: "true".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    let result = apply_and_verify("p/Api.java", src, "format(int a", &opts).unwrap();
    assert!(
        result.contains("public int format(long label, int count, boolean flag)"),
        "{result}"
    );
    assert!(
        result.contains(
            "override fun format(label: Long, count: Int, flag: Boolean): Int = count + label.toInt()"
        ),
        "{result}"
    );
    assert!(
        result.contains("val x = api.format(2L, 1, true)"),
        "{result}"
    );
    assert!(
        result.contains("val y = kt.format(label = 3L, count = 4, flag = true)"),
        "{result}"
    );
}

#[test]
fn method_reference_and_kotlin_callable_reference_refuse_when_shape_changes() {
    let java_src = "\
interface IntFn { int apply(int x); }
class Box {
    static int size(int x) { return x; }
    IntFn f = Box::size;
}";
    let add_param = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Added {
                ty: "int".into(),
                name: "extra".into(),
                default_value: "0".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    assert_eq!(
        apply_and_verify("Box.java", java_src, "size(int x)", &add_param),
        Err(TransactionError::Refused(Refusal::MethodReference))
    );

    let rename_only = ChangeSignatureOptions {
        name: Some("measure".into()),
        ..Default::default()
    };
    let renamed = apply_and_verify("Box.java", java_src, "size(int x)", &rename_only).unwrap();
    assert!(renamed.contains("IntFn f = Box::measure;"), "{renamed}");

    let kotlin_src = "\
package p;
public class Box {
    public static int size(int x) { return x; }
}
// file: q/Ref.kt
package q
import p.Box
val fn: (Int) -> Int = Box::size";
    assert_eq!(
        apply_and_verify("p/Box.java", kotlin_src, "size(int x)", &add_param),
        Err(TransactionError::Refused(Refusal::MethodReference))
    );
}

#[test]
fn keep_delegating_overload_works_for_method_and_interface_family() {
    let src = "\
interface IntFn { int apply(int x); }
class Box {
    public static int size(int x) { return x + 1; }
    int use() {
        IntFn f = Box::size;
        return size(10) + f.apply(20);
    }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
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
    let result = apply_and_verify("Box.java", src, "size(int x)", &opts).unwrap();
    assert!(
        result.contains("public static int size(int x, int scale)"),
        "{result}"
    );
    assert!(
        result.contains("public static int size(int x) { return size(x, 1); }"),
        "{result}"
    );
    assert!(result.contains("IntFn f = Box::size;"), "{result}");
    assert!(
        result.contains("return size(10) + f.apply(20);"),
        "{result}"
    );

    // Non-functional interface with two overriders adds `default` delegating
    // overload on root and leaves callers untouched.
    let iface_src = "\
interface Worker {
    int work(int a);
    void reset();
}
class A implements Worker {
    @Override
    public int work(int a) { return a + 1; }
    @Override
    public void reset() {}
}
class B implements Worker {
    @Override
    public int work(int a) { return a + 2; }
    @Override
    public void reset() {}
}
class Use {
    int run(Worker w, A a) { return w.work(1) + a.work(2); }
}";
    let iface_res = apply_and_verify("Worker.java", iface_src, "work(int a)", &opts).unwrap();
    assert!(
        iface_res.contains(
            "int work(int a, int scale);\n    default int work(int a) { return work(a, 1); }"
        ),
        "{iface_res}"
    );
    assert!(
        iface_res.contains("return w.work(1) + a.work(2);"),
        "{iface_res}"
    );
}

#[test]
fn constructor_change_signature_updates_new_this_and_super_calls() {
    let src = "\
package p;
public class Base {
    public Base(int a) {}
    public Base() { this(0); }
}
// file: p/Sub.java
package p;
public class Sub extends Base {
    public Sub() { super(1); }
    Base make() { return new Base(2); }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Added {
                ty: "boolean".into(),
                name: "flag".into(),
                default_value: "true".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    let result = apply_and_verify("p/Base.java", src, "Base(int a)", &opts).unwrap();
    assert!(
        result.contains("public Base(int a, boolean flag) {}"),
        "{result}"
    );
    assert!(result.contains("this(0, true);"), "{result}");
    assert!(result.contains("super(1, true);"), "{result}");
    assert!(result.contains("return new Base(2, true);"), "{result}");

    let delegating = ChangeSignatureOptions {
        keep_delegating_overload: true,
        ..opts
    };
    let res_del = apply_and_verify("p/Base.java", src, "Base(int a)", &delegating).unwrap();
    assert!(
        res_del.contains("public Base(int a) { this(a, true); }"),
        "{res_del}"
    );
    assert!(res_del.contains("return new Base(2);"), "{res_del}");
}

#[test]
fn nested_calls_and_anonymous_subclass_override_are_rewritten_together() {
    let src = "\
class Base {
    int step(int a) { return a + 1; }
    int use() {
        Base b = new Base() {
            @Override
            int step(int a) { return a + 2; }
        };
        return b.step(step(3));
    }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Existing {
                old_index: 0,
                new_type: None,
                new_name: None,
                is_vararg: None,
            },
            ParameterChange::Added {
                ty: "int".into(),
                name: "delta".into(),
                default_value: "0".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    let result = apply_and_verify("Base.java", src, "step(int a)", &opts).unwrap();
    assert_eq!(
        result.matches("int step(int a, int delta)").count(),
        2,
        "{result}"
    );
    assert!(result.contains("return b.step(step(3, 0), 0);"), "{result}");
}
