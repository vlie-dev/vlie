// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `check_java_functional_exprs` on Java method references.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_overload_applicability::functional_descriptors::check_java_functional_exprs;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg};

use super::{
    class_ty, diag_args, diag_kinds, first_mref, generic_class_ty, java_setup,
    set_assignment_target, set_assignment_targets,
};
use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for,
    find_all_exprs_sorted, member_index_named, prim_ty, resolve_class,
};

const TARGETS: &str = "\
package p;
import java.lang.Object;
import java.lang.String;
import java.lang.Number;
import java.lang.Integer;
import java.lang.Long;
import java.lang.Float;
import java.lang.Double;
import java.lang.Byte;
import java.lang.Short;
import java.lang.Character;
import java.lang.Boolean;
import java.lang.CharSequence;

public interface IntFn<R> { R apply(int n); }
public interface ByteFn<R> { R apply(byte n); }
public interface ShortFn<R> { R apply(short n); }
public interface CharFn<R> { R apply(char n); }
public interface LongFn<R> { R apply(long n); }
public interface FloatFn<R> { R apply(float n); }
public interface DoubleFn<R> { R apply(double n); }
public interface BoolFn<R> { R apply(boolean b); }
public interface Fn<T, R> { R apply(T t); }
public interface BiFn<A, B, R> { R apply(A a, B b); }
public interface Supplier<R> { R get(); }
public interface Consumer<T> { void accept(T t); }
public interface IntSupplier { int get(); }
public interface LongSupplier { long get(); }
public interface DoubleSupplier { double get(); }
public interface Marker {}
public interface TwoAbstracts { void a(); void b(); }

public class Plain {
    public Plain() {}
    public <T> Plain(T x) {}
    public static void staticVoid() {}
    public static String staticStr() { return null; }
    public static int staticInt() { return 0; }
    public static long staticLong() { return 0L; }
    public static double staticDouble() { return 0.0; }
    public static Object staticObj() { return null; }
    public static void takeInt(int x) {}
    public static void takePair(String a, int b) {}
    public static <T> void takeGeneric(T x) {}
    public void instVoid() {}
    public String instStr() { return null; }
    public void overloaded(int x) {}
    public void overloaded(String s) {}
    private static void secret() {}
}
public class GenericBox<T> {
    public GenericBox() {}
    public <U> GenericBox(U u) {}
    public static void helper() {}
    public void put(T x) {}
}
public class Ambig {
    public static void clash(Ambig a) {}
    public void clash() {}
}
public interface Left {}
public interface Right {}
public class Both implements Left, Right {}
public class OverloadedAmbig {
    public static void pick(Left l) {}
    public static void pick(Right r) {}
}
";

fn bind_mref_receiver<'db>(ctx: &mut InferenceContext<'db>, mref: ExprId<'db>, recv_ty: Type<'db>) {
    if let Expr::MethodRef {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[mref]
    {
        ctx.in_progress
            .expr_tys
            .insert(recv, InferTy::Resolved(recv_ty));
    }
}

fn bind_mref_type<'db>(ctx: &mut InferenceContext<'db>, mref: ExprId<'db>, pkg: &str, name: &str) {
    let tid = resolve_class(ctx.db, pkg, name);
    let ty = class_ty(ctx.db, pkg, name);
    if let Expr::MethodRef {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[mref]
    {
        ctx.in_progress.record_expr(recv, InferTy::Resolved(ty));
        ctx.in_progress.record_type_name(recv, tid);
    }
}

#[test]
fn array_constructor_reference_accepts_int_promotable_primitive_and_boxed_params() {
    let body = "\
package p;
import java.lang.String;
public class T {
    void m() {
        Object a = String[]::new;
        Object b = String[]::new;
        Object c = String[]::new;
        Object d = String[]::new;
        Object e = int[]::new;
        Object f = int[]::new;
        Object g = int[]::new;
        Object h = int[]::new;
        Object i = int[][]::new;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let str_arr = array_ty(d, class_ty(d, "java.lang", "String"));
    let int_arr = array_ty(d, prim_ty(d, PrimitiveType::Int));
    let int_2d = array_ty(d, int_arr);
    let fn_to_int_arr = |arg_name: &str| {
        generic_class_ty(
            d,
            "p",
            "Fn",
            &[
                TypeArg::Invariant(class_ty(d, "java.lang", arg_name)),
                TypeArg::Invariant(int_arr),
            ],
        )
    };
    let valid_targets = [
        generic_class_ty(d, "p", "IntFn", &[TypeArg::Invariant(str_arr)]),
        generic_class_ty(d, "p", "ByteFn", &[TypeArg::Invariant(str_arr)]),
        generic_class_ty(d, "p", "ShortFn", &[TypeArg::Invariant(str_arr)]),
        generic_class_ty(d, "p", "CharFn", &[TypeArg::Invariant(str_arr)]),
        fn_to_int_arr("Integer"),
        fn_to_int_arr("Byte"),
        fn_to_int_arr("Short"),
        fn_to_int_arr("Character"),
        generic_class_ty(d, "p", "IntFn", &[TypeArg::Invariant(int_2d)]),
    ];

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    set_assignment_targets(&mut ctx, &mrefs, &valid_targets);

    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert_eq!(ctx.sam_conversions.len(), valid_targets.len());
}

#[test]
fn array_constructor_reference_rejects_non_int_and_wrong_arity_targets() {
    let body = "\
package p;
import java.lang.String;
public class T {
    void m() {
        Object a = String[]::new;
        Object b = String[]::new;
        Object c = String[]::new;
        Object d = String[]::new;
        Object e = String[]::new;
        Object f = String[]::new;
        Object g = String[]::new;
        Object h = String[]::new;
        Object i = String[]::new;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let str_arr = array_ty(d, class_ty(d, "java.lang", "String"));
    let fn_to_str_arr = |arg_name: &str| {
        generic_class_ty(
            d,
            "p",
            "Fn",
            &[
                TypeArg::Invariant(class_ty(d, "java.lang", arg_name)),
                TypeArg::Invariant(str_arr),
            ],
        )
    };
    let bad_targets = [
        generic_class_ty(d, "p", "LongFn", &[TypeArg::Invariant(str_arr)]),
        generic_class_ty(d, "p", "FloatFn", &[TypeArg::Invariant(str_arr)]),
        generic_class_ty(d, "p", "DoubleFn", &[TypeArg::Invariant(str_arr)]),
        generic_class_ty(d, "p", "BoolFn", &[TypeArg::Invariant(str_arr)]),
        fn_to_str_arr("String"),
        fn_to_str_arr("Long"),
        fn_to_str_arr("Boolean"),
        generic_class_ty(d, "p", "Supplier", &[TypeArg::Invariant(str_arr)]),
        generic_class_ty(
            d,
            "p",
            "BiFn",
            &[
                TypeArg::Invariant(class_ty(d, "java.lang", "Integer")),
                TypeArg::Invariant(class_ty(d, "java.lang", "Integer")),
                TypeArg::Invariant(str_arr),
            ],
        ),
    ];

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    set_assignment_targets(&mut ctx, &mrefs, &bad_targets);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::MethodReferenceNotApplicable; bad_targets.len()]
    );
    assert_eq!(diag_args(&ctx, 0)[0], "new");
    assert!(ctx.sam_conversions.is_empty());
    for mref in mrefs {
        assert_eq!(
            ctx.in_progress.method_ref_resolutions.get(mref),
            Some(&None)
        );
    }
}

#[test]
fn raw_constructor_reference_with_explicit_type_args_is_rejected() {
    let body = "\
package p;
import java.lang.String;
import java.lang.Integer;
public class T {
    void m() {
        Object badRaw = GenericBox::<String>new;
        Object okParam = GenericBox<Integer>::<String>new;
        Object okNoMethodArgs = GenericBox::new;
        Object okNonGeneric = Plain::<String>new;
        Object okPlainZero = Plain::new;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let fn_str_obj = generic_class_ty(
        d,
        "p",
        "Fn",
        &[
            TypeArg::Invariant(class_ty(d, "java.lang", "String")),
            TypeArg::Invariant(class_ty(d, "java.lang", "Object")),
        ],
    );
    let sup_obj = generic_class_ty(
        d,
        "p",
        "Supplier",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "Object"))],
    );

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    set_assignment_targets(
        &mut ctx,
        &mrefs,
        &[fn_str_obj, fn_str_obj, sup_obj, fn_str_obj, sup_obj],
    );

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::RawConstructorReferenceWithTypeArguments]
    );
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(mrefs[0]),
        Some(&None)
    );
    assert!(!ctx.sam_conversions.contains_key(&mrefs[0]));
    for mref in &mrefs[1..5] {
        assert!(ctx.sam_conversions.contains_key(mref));
    }
}

#[test]
fn kotlin_value_class_constructor_reference_reports_no_such_method() {
    let kt_val = "package k\nvalue class Token(val raw: String)\n";
    let java_body = "\
package p;
import k.Token;
import java.lang.String;
public class T { void m() { Object x = Token::new; } }
";
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(TARGETS);
    db.add_kotlin(kt_val);
    let (sf, _) = db.add_java(java_body);
    db.seal_workspace();

    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let mref = first_mref(&ctx);
    let target = generic_class_ty(
        d,
        "p",
        "Fn",
        &[
            TypeArg::Invariant(class_ty(d, "java.lang", "String")),
            TypeArg::Invariant(class_ty(d, "k", "Token")),
        ],
    );
    set_assignment_target(&mut ctx, mref, target);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::MethodReferenceNoSuchMethod]
    );
    assert_eq!(diag_args(&ctx, 0)[1], "new");
    assert!(ctx.sam_conversions.is_empty());
}

#[test]
fn missing_method_reference_reports_no_such_method() {
    let body = "\
package p;
public class T {
    void m(Plain recv) {
        Object a = Plain::doesNotExist;
        Object b = recv::alsoMissing;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let runnable = class_ty(d, "java.lang", "Runnable");
    bind_mref_type(&mut ctx, mrefs[0], "p", "Plain");
    bind_mref_receiver(&mut ctx, mrefs[1], class_ty(d, "p", "Plain"));
    set_assignment_targets(&mut ctx, &mrefs, &[runnable, runnable]);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::MethodReferenceNoSuchMethod; 2]
    );
    assert_eq!(diag_args(&ctx, 0)[1], "doesNotExist");
    assert_eq!(diag_args(&ctx, 1)[1], "alsoMissing");
    assert!(ctx.sam_conversions.is_empty());
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(mrefs[0]),
        Some(&None)
    );
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(mrefs[1]),
        Some(&None)
    );
}

#[test]
fn ambiguous_method_reference_reports_ambiguous_for_static_vs_instance_and_overloads() {
    let body = "\
package p;
public class T {
    void m() {
        Object a = Ambig::clash;
        Object b = OverloadedAmbig::pick;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let ambig_c = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(class_ty(d, "p", "Ambig"))],
    );
    let both_c = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(class_ty(d, "p", "Both"))],
    );
    bind_mref_type(&mut ctx, mrefs[0], "p", "Ambig");
    bind_mref_type(&mut ctx, mrefs[1], "p", "OverloadedAmbig");
    set_assignment_targets(&mut ctx, &mrefs, &[ambig_c, both_c]);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::MethodReferenceAmbiguous; 2]
    );
    assert_eq!(diag_args(&ctx, 0)[0], "clash");
    assert_eq!(diag_args(&ctx, 1)[0], "pick");
    assert!(ctx.sam_conversions.is_empty());
}

#[test]
fn inapplicable_plain_method_reference_reports_not_applicable_while_generic_candidate_skips() {
    let body = "\
package p;
public class T {
    void m() {
        Object badPlainType = Plain::takeInt;
        Object badPlainArity = Plain::takePair;
        Object skipGenericMethod = Plain::takeGeneric;
        Object skipGenericClass = GenericBox::put;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let str_c = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
    );
    let runnable = class_ty(d, "java.lang", "Runnable");
    bind_mref_type(&mut ctx, mrefs[0], "p", "Plain");
    bind_mref_type(&mut ctx, mrefs[1], "p", "Plain");
    bind_mref_type(&mut ctx, mrefs[2], "p", "Plain");
    bind_mref_type(&mut ctx, mrefs[3], "p", "GenericBox");
    set_assignment_targets(&mut ctx, &mrefs, &[str_c, str_c, runnable, runnable]);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::MethodReferenceNotApplicable; 2]
    );
    assert_eq!(diag_args(&ctx, 0)[0], "takeInt");
    assert_eq!(diag_args(&ctx, 1)[0], "takePair");
}

#[test]
fn bound_reference_to_static_method_and_static_through_parameterized_qualifier() {
    let body = "\
package p;
import java.lang.String;
public class T {
    void m(Plain recv) {
        Object badBound = recv::staticVoid;
        Object badParam = GenericBox<String>::helper;
        Object okRaw = GenericBox::helper;
        Object okInst = recv::instVoid;
        Object okUnboundInst = Plain::instVoid;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let runnable = class_ty(d, "java.lang", "Runnable");
    let plain = class_ty(d, "p", "Plain");
    let plain_c = generic_class_ty(d, "p", "Consumer", &[TypeArg::Invariant(plain)]);
    bind_mref_receiver(&mut ctx, mrefs[0], plain);
    bind_mref_receiver(&mut ctx, mrefs[3], plain);
    set_assignment_targets(
        &mut ctx,
        &mrefs,
        &[runnable, runnable, runnable, runnable, plain_c],
    );

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::BoundMethodReferenceToStatic,
            DiagnosticKind::StaticMethodReferenceThroughParameterizedType,
        ]
    );
    assert!(!ctx.sam_conversions.contains_key(&mrefs[0]));
    assert!(!ctx.sam_conversions.contains_key(&mrefs[1]));
    for ok in [2, 3, 4] {
        assert!(ctx.sam_conversions.contains_key(&mrefs[ok]));
    }
}

#[test]
fn inaccessible_private_package_private_and_cross_package_protected_method_references() {
    let other_pkg = "\
package q;
public class Foreign {
    private static void priv() {}
    static void pkgPriv() {}
    protected static void protStatic() {}
    protected void protInst() {}
    public static void pubStatic() {}
}
";
    let body = "\
package p;
import q.Foreign;
public class Sub extends Foreign {
    private static void ownPriv() {}
    void m(Foreign foreignBase, Sub ownSub) {
        Object a = Foreign::priv;
        Object b = Foreign::pkgPriv;
        Object c = foreignBase::protInst;
        Object d = ownSub::protInst;
        Object e = Foreign::protStatic;
        Object f = Sub::ownPriv;
        Object g = Foreign::pubStatic;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS, other_pkg], body);
    let d = db.db();
    let sub_tid = resolve_class(d, "p", "Sub");
    let mut ctx = context_for(d, sf, 0, member_index_named(d, sub_tid, "m"));
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let runnable = class_ty(d, "java.lang", "Runnable");
    bind_mref_type(&mut ctx, mrefs[0], "q", "Foreign");
    bind_mref_type(&mut ctx, mrefs[1], "q", "Foreign");
    bind_mref_receiver(&mut ctx, mrefs[2], class_ty(d, "q", "Foreign"));
    bind_mref_receiver(&mut ctx, mrefs[3], class_ty(d, "p", "Sub"));
    bind_mref_type(&mut ctx, mrefs[4], "q", "Foreign");
    bind_mref_type(&mut ctx, mrefs[5], "p", "Sub");
    bind_mref_type(&mut ctx, mrefs[6], "q", "Foreign");
    set_assignment_targets(&mut ctx, &mrefs, &[runnable; 7]);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::MethodReferenceInaccessible; 3]
    );
    assert_eq!(diag_args(&ctx, 0)[0], "priv");
    assert_eq!(diag_args(&ctx, 1)[0], "pkgPriv");
    assert_eq!(diag_args(&ctx, 2)[0], "protInst");

    for bad in [0, 1, 2] {
        assert!(!ctx.sam_conversions.contains_key(&mrefs[bad]));
    }
    for ok in [3, 4, 5, 6] {
        assert!(ctx.sam_conversions.contains_key(&mrefs[ok]));
    }
}

#[test]
fn protected_instance_method_in_same_package_and_sub_subclass_is_accessible() {
    let same_pkg = "package p; public class Base { protected void protInst() {} }";
    let cross_pkg = "package q; public class RemoteBase { protected void remoteProt() {} }";
    let body = "\
package p;
import q.RemoteBase;
public class Caller extends RemoteBase {
    public static class Child extends Caller {}
    void m(Base samePkgBase, Child childSub) {
        Object okSamePkg = samePkgBase::protInst;
        Object okChildSub = childSub::remoteProt;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS, same_pkg, cross_pkg], body);
    let d = db.db();
    let caller_tid = resolve_class(d, "p", "Caller");
    let mut ctx = context_for(d, sf, 0, member_index_named(d, caller_tid, "m"));
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    bind_mref_receiver(&mut ctx, mrefs[0], class_ty(d, "p", "Base"));
    let child_tid = vlie_declaration_index::declared_nested_type_id(d, caller_tid, "Child")
        .expect("Caller.Child nested class");
    bind_mref_receiver(
        &mut ctx,
        mrefs[1],
        applied_ty(d, child_tid, &[], Nullability::Unknown),
    );
    let runnable = class_ty(d, "java.lang", "Runnable");
    set_assignment_targets(&mut ctx, &mrefs, &[runnable, runnable]);

    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert_eq!(ctx.sam_conversions.len(), 2);
}

#[test]
fn method_reference_return_type_compatibility_and_void_target_acceptance() {
    let body = "\
package p;
public class T {
    void m() {
        Object strToInt = Plain::staticStr;
        Object voidToStr = Plain::staticVoid;
        Object strToVoid = Plain::staticStr;
        Object strToCharSeq = Plain::staticStr;
        Object intToBoxed = Plain::staticInt;
        Object intToLong = Plain::staticInt;
        Object longToInt = Plain::staticLong;
        Object doubleToInt = Plain::staticDouble;
        Object objToStr = Plain::staticObj;
        Object intToDouble = Plain::staticInt;
    }
}
";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let plain_tid = resolve_class(d, "p", "Plain");
    let res_for = |name: &str| (plain_tid, member_index_named(d, plain_tid, name));
    let sup = |name: &str| {
        generic_class_ty(
            d,
            "p",
            "Supplier",
            &[TypeArg::Invariant(class_ty(d, "java.lang", name))],
        )
    };

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let resolutions = [
        res_for("staticStr"),
        res_for("staticVoid"),
        res_for("staticStr"),
        res_for("staticStr"),
        res_for("staticInt"),
        res_for("staticInt"),
        res_for("staticLong"),
        res_for("staticDouble"),
        res_for("staticObj"),
        res_for("staticInt"),
    ];
    let targets = [
        sup("Integer"),
        sup("String"),
        class_ty(d, "java.lang", "Runnable"),
        sup("CharSequence"),
        sup("Integer"),
        class_ty(d, "p", "LongSupplier"),
        class_ty(d, "p", "IntSupplier"),
        class_ty(d, "p", "IntSupplier"),
        sup("String"),
        class_ty(d, "p", "DoubleSupplier"),
    ];
    for (&mref, res) in mrefs.iter().zip(resolutions) {
        bind_mref_type(&mut ctx, mref, "p", "Plain");
        ctx.in_progress
            .method_ref_resolutions
            .insert(mref, Some(res));
    }
    set_assignment_targets(&mut ctx, &mrefs, &targets);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::MethodReferenceReturnIncompatible; 5]
    );
    assert_eq!(diag_args(&ctx, 0).len(), 2);
    for bad in [0, 1, 6, 7, 8] {
        assert!(!ctx.sam_conversions.contains_key(&mrefs[bad]));
    }
    for ok in [2, 3, 4, 5, 9] {
        assert!(ctx.sam_conversions.contains_key(&mrefs[ok]));
    }
}

#[test]
fn inexact_overloaded_method_reference_skips_exact_return_check() {
    let body = "package p; public class T { void m(Plain recv) { Object x = recv::overloaded; } }";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let plain_tid = resolve_class(d, "p", "Plain");
    let idx = member_index_named(d, plain_tid, "overloaded");

    let mut ctx = context_for(d, sf, 0, 0);
    let mref = first_mref(&ctx);
    bind_mref_receiver(&mut ctx, mref, class_ty(d, "p", "Plain"));
    ctx.in_progress
        .method_ref_resolutions
        .insert(mref, Some((plain_tid, idx)));
    let target = generic_class_ty(
        d,
        "p",
        "Fn",
        &[
            TypeArg::Invariant(class_ty(d, "java.lang", "String")),
            TypeArg::Invariant(class_ty(d, "java.lang", "Integer")),
        ],
    );
    set_assignment_target(&mut ctx, mref, target);

    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn already_diagnosed_invalid_method_reference_is_not_rediagnosed_or_recorded() {
    let body = "package p; public class T { void m() { Object x = Plain::doesNotExist; } }";
    let (db, sf) = java_setup(&[TARGETS], body);
    let d = db.db();
    let runnable = class_ty(d, "java.lang", "Runnable");

    for pre_kind in [
        DiagnosticKind::MethodReferenceNotApplicable,
        DiagnosticKind::MethodReferenceAmbiguous,
        DiagnosticKind::BoundMethodReferenceToStatic,
        DiagnosticKind::MethodReferenceInaccessible,
    ] {
        let mut ctx = context_for(d, sf, 0, 0);
        ctx.record_lowering_facts = true;
        let mref = first_mref(&ctx);
        let range = ctx.expr_diagnostic_range(mref);
        ctx.in_progress
            .diagnostics
            .push(Diagnostic::new(pre_kind, range));
        set_assignment_target(&mut ctx, mref, runnable);

        check_java_functional_exprs(&mut ctx);
        assert_eq!(diag_kinds(&ctx), vec![pre_kind]);
        assert!(ctx.sam_conversions.is_empty());
    }

    let mut ctx_other = context_for(d, sf, 0, 0);
    let mref = first_mref(&ctx_other);
    bind_mref_type(&mut ctx_other, mref, "p", "Plain");
    let range = ctx_other.expr_diagnostic_range(mref);
    ctx_other
        .in_progress
        .diagnostics
        .push(Diagnostic::new(DiagnosticKind::TypeMismatch, range));
    set_assignment_target(&mut ctx_other, mref, runnable);
    check_java_functional_exprs(&mut ctx_other);
    assert_eq!(
        diag_kinds(&ctx_other),
        vec![
            DiagnosticKind::TypeMismatch,
            DiagnosticKind::MethodReferenceNoSuchMethod,
        ]
    );
}
