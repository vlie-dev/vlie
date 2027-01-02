// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `functional_shape`, `lambda_compat_shapes`, `lambda_shapes_match`,
//! `potentially_applicable`, `FunctionArity::admits`, and `CallSelectionOps`
//! with lambdas, method references, conditionals, switches, and nested calls.

use vlie_hir_queries::Expr;
use vlie_inference_context::state::{CallSelection, NestedCall, Phase};
use vlie_inference_overload_applicability::overload_selection::{
    CallSelectionOps as _, FunctionArity, functional_shape, is_applicable, lambda_compat_shapes,
    lambda_shapes_match, more_specific, potentially_applicable,
};
use vlie_type_model::{InferTy, PrimitiveType, Type, TypeArg};

use super::{
    call_args, class_ty, fn_ty, generic_candidate, generic_class_ty, java_setup, kotlin_setup,
    synthetic_member, synthetic_owner, type_param_ty, varargs_candidate,
};
use crate::common::{
    array_ty, context_for, find_all_exprs_sorted, find_expr, make_candidate, prim_ty,
    resolve_class, unit_ty,
};

const SAM_DEFS: &str = "\
package p;
import java.lang.*;
import java.util.List;
import java.util.Set;
import java.util.Collection;

public interface Marker {}
public interface TwoAbs { void a(); void b(); }
public interface Supplier<R> { R get(); }
public interface Producer<R> { R produce(); }
public interface IntSupplier { int get(); }
public interface Consumer<T> { void accept(T t); }
public interface BiConsumer<A, B> { void accept(A a, B b); }
public interface Function<T, R> { R apply(T t); }
public interface ToIntFunction<T> { int applyAsInt(T t); }
public interface SubRunnable extends Runnable {}

public class Ops {
    public static void staticVoid() {}
    public static int staticInt() { return 0; }
    public static Integer staticBoxedInt() { return null; }
    public static String staticStr() { return null; }
    public static void takeInt(int x) {}
    public static void takeTwo(String a, int b) {}
    public static void varargs(String first, int... rest) {}
    public void instZero() {}
    public void instOne(String s) {}
    public static void over() {}
    public static void over(int a, int b) {}
}
public class DefaultCtor {}
";

#[test]
fn function_arity_admits_exact_and_method_reference_arities() {
    let body = "\
package p;
public class T {
    void m(Ops recv) {
        Object a = Ops::staticVoid;
        Object b = Ops::takeInt;
        Object c = Ops::instZero;
        Object d = Ops::instOne;
        Object e = recv::instOne;
        Object f = Ops::varargs;
        Object g = Ops::over;
        Object h = DefaultCtor::new;
    }
}
";
    let (db, sf) = java_setup(&[SAM_DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(mrefs.len(), 8);

    // Bind type qualifiers for unbound `Ops::...` / `DefaultCtor::new` and receiver for `recv::instOne`.
    let ops_tid = resolve_class(d, "p", "Ops");
    let ops_ty = class_ty(d, "p", "Ops");
    let ctor_tid = resolve_class(d, "p", "DefaultCtor");
    let ctor_ty = class_ty(d, "p", "DefaultCtor");
    for &idx in &[0, 1, 2, 3, 5, 6] {
        if let Expr::MethodRef {
            receiver: Some(r), ..
        } = ctx.bwsm.body.exprs[mrefs[idx]]
        {
            ctx.in_progress.record_expr(r, InferTy::Resolved(ops_ty));
            ctx.in_progress.record_type_name(r, ops_tid);
        }
    }
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[7]]
    {
        ctx.in_progress.record_expr(r, InferTy::Resolved(ctor_ty));
        ctx.in_progress.record_type_name(r, ctor_tid);
    }
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[4]]
    {
        ctx.in_progress
            .expr_tys
            .insert(r, InferTy::Resolved(ops_ty));
    }

    assert!(FunctionArity::Exactly(0).admits(&ctx, 0));
    assert!(!FunctionArity::Exactly(0).admits(&ctx, 1));
    assert!(FunctionArity::Exactly(2).admits(&ctx, 2));
    assert!(!FunctionArity::Exactly(2).admits(&ctx, 1));

    // Ops::staticVoid -> 0
    assert!(FunctionArity::OfMethodRef(mrefs[0]).admits(&ctx, 0));
    assert!(!FunctionArity::OfMethodRef(mrefs[0]).admits(&ctx, 1));

    // Ops::takeInt -> 1
    assert!(!FunctionArity::OfMethodRef(mrefs[1]).admits(&ctx, 0));
    assert!(FunctionArity::OfMethodRef(mrefs[1]).admits(&ctx, 1));
    assert!(!FunctionArity::OfMethodRef(mrefs[1]).admits(&ctx, 2));

    // Unbound Ops::instZero -> 1 (receiver)
    assert!(!FunctionArity::OfMethodRef(mrefs[2]).admits(&ctx, 0));
    assert!(FunctionArity::OfMethodRef(mrefs[2]).admits(&ctx, 1));
    assert!(!FunctionArity::OfMethodRef(mrefs[2]).admits(&ctx, 2));

    // Unbound Ops::instOne -> 2 (receiver + String)
    assert!(!FunctionArity::OfMethodRef(mrefs[3]).admits(&ctx, 1));
    assert!(FunctionArity::OfMethodRef(mrefs[3]).admits(&ctx, 2));
    assert!(!FunctionArity::OfMethodRef(mrefs[3]).admits(&ctx, 3));

    // Bound recv::instOne -> 1
    assert!(FunctionArity::OfMethodRef(mrefs[4]).admits(&ctx, 1));
    assert!(!FunctionArity::OfMethodRef(mrefs[4]).admits(&ctx, 2));

    // Varargs Ops::varargs(String, int...) -> 1, 2, 3, ...
    assert!(!FunctionArity::OfMethodRef(mrefs[5]).admits(&ctx, 0));
    assert!(FunctionArity::OfMethodRef(mrefs[5]).admits(&ctx, 1));
    assert!(FunctionArity::OfMethodRef(mrefs[5]).admits(&ctx, 2));
    assert!(FunctionArity::OfMethodRef(mrefs[5]).admits(&ctx, 4));

    // Overloaded Ops::over (0 or 2) -> admits 0 and 2, rejects 1 and 3.
    assert!(FunctionArity::OfMethodRef(mrefs[6]).admits(&ctx, 0));
    assert!(!FunctionArity::OfMethodRef(mrefs[6]).admits(&ctx, 1));
    assert!(FunctionArity::OfMethodRef(mrefs[6]).admits(&ctx, 2));
    assert!(!FunctionArity::OfMethodRef(mrefs[6]).admits(&ctx, 3));

    // Default constructor DefaultCtor::new -> admits 0, rejects 1.
    assert!(FunctionArity::OfMethodRef(mrefs[7]).admits(&ctx, 0));
    assert!(!FunctionArity::OfMethodRef(mrefs[7]).admits(&ctx, 1));
}

#[test]
fn functional_shape_classifies_java_lambdas_method_refs_and_non_functional_exprs() {
    let body = "\
package p;
import java.lang.RuntimeException;
public class T {
    void m() {
        int lit = 42;
        Object valExpr = () -> \"hi\";
        Object voidCall = () -> Ops.staticVoid();
        Object strCall = () -> Ops.staticStr();
        Object emptyBlk = () -> {};
        Object retBlk = () -> { return 1; };
        Object throwBlk = () -> { throw new RuntimeException(); };
        Object mVoid = Ops::staticVoid;
        Object mInt = Ops::staticInt;
        Object mStr = Ops::staticStr;
        Object mOver = Ops::over;
    }
}
";
    let (db, sf) = java_setup(&[SAM_DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);

    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert!(functional_shape(&ctx, lit).is_none());

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 6);

    // Populate body expr types for the expression-bodied lambdas.
    let body_of = |l| match ctx.bwsm.body.exprs[l] {
        Expr::Lambda { body, .. } => body,
        _ => panic!("expected lambda"),
    };
    let b_val = body_of(lambdas[0]);
    let b_void = body_of(lambdas[1]);
    let b_str = body_of(lambdas[2]);
    ctx.in_progress
        .expr_tys
        .insert(b_val, InferTy::Resolved(class_ty(d, "java.lang", "String")));
    ctx.in_progress
        .expr_tys
        .insert(b_void, InferTy::Resolved(unit_ty(d)));
    ctx.in_progress
        .expr_tys
        .insert(b_str, InferTy::Resolved(class_ty(d, "java.lang", "String")));

    let s_val = functional_shape(&ctx, lambdas[0]).expect("valExpr");
    assert!(s_val.value_ok && !s_val.void_ok && s_val.literal == Some(lambdas[0]));
    assert!(s_val.arity.admits(&ctx, 0));

    // Explicitly typed zero-arg lambda `() -> Ops.staticVoid()` has void expr body -> value_ok = false!
    let s_void_call = functional_shape(&ctx, lambdas[1]).expect("voidCall");
    assert!(!s_void_call.value_ok && s_void_call.void_ok);

    // `() -> Ops.staticStr()` is a call (statement expression) returning String -> both ok!
    let s_str_call = functional_shape(&ctx, lambdas[2]).expect("strCall");
    assert!(s_str_call.value_ok && s_str_call.void_ok);

    let s_empty = functional_shape(&ctx, lambdas[3]).expect("emptyBlk");
    assert!(!s_empty.value_ok && s_empty.void_ok);

    let s_ret = functional_shape(&ctx, lambdas[4]).expect("retBlk");
    assert!(s_ret.value_ok && !s_ret.void_ok);

    let s_throw = functional_shape(&ctx, lambdas[5]).expect("throwBlk");
    assert!(s_throw.value_ok && s_throw.void_ok);

    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(mrefs.len(), 4);
    let ops_tid = resolve_class(d, "p", "Ops");
    let ops_ty = class_ty(d, "p", "Ops");
    for &mr in &mrefs {
        if let Expr::MethodRef {
            receiver: Some(r), ..
        } = ctx.bwsm.body.exprs[mr]
        {
            ctx.in_progress.record_expr(r, InferTy::Resolved(ops_ty));
            ctx.in_progress.record_type_name(r, ops_tid);
        }
    }

    let sm_void = functional_shape(&ctx, mrefs[0]).expect("Ops::staticVoid");
    assert!(
        !sm_void.value_ok && sm_void.void_ok && sm_void.result.is_none() && sm_void.exact.is_some()
    );

    let sm_int = functional_shape(&ctx, mrefs[1]).expect("Ops::staticInt");
    assert!(sm_int.value_ok && sm_int.void_ok && sm_int.exact.is_some());
    assert_eq!(
        sm_int
            .result
            .expect("boxed Integer")
            .with_nullability_stripped(d),
        class_ty(d, "java.lang", "Integer").with_nullability_stripped(d)
    );

    let sm_str = functional_shape(&ctx, mrefs[2]).expect("Ops::staticStr");
    assert!(sm_str.value_ok && sm_str.void_ok && sm_str.exact.is_some());
    assert_eq!(
        sm_str.result.expect("String").with_nullability_stripped(d),
        class_ty(d, "java.lang", "String").with_nullability_stripped(d)
    );

    let sm_over = functional_shape(&ctx, mrefs[3]).expect("Ops::over");
    assert!(sm_over.value_ok && sm_over.void_ok && sm_over.exact.is_none());
}

#[test]
fn lambda_shapes_match_filters_void_value_non_functional_and_kotlin_plain_interfaces() {
    let body = "\
package p;
public class T<E> {
    void m() {
        Object a = () -> \"hi\";
        Object b = () -> {};
        Object c = Ops::takeInt;
    }
}
";
    let (db, sf) = java_setup(&[SAM_DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mref]
    {
        ctx.in_progress
            .record_expr(r, InferTy::Resolved(class_ty(d, "p", "Ops")));
        ctx.in_progress
            .record_type_name(r, resolve_class(d, "p", "Ops"));
    }

    if let Expr::Lambda { body: b0, .. } = ctx.bwsm.body.exprs[lambdas[0]] {
        ctx.in_progress
            .expr_tys
            .insert(b0, InferTy::Resolved(class_ty(d, "java.lang", "String")));
    }

    let runnable = class_ty(d, "java.lang", "Runnable");
    let sup_str = generic_class_ty(
        d,
        "p",
        "Supplier",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
    );
    let sup_int = generic_class_ty(
        d,
        "p",
        "Supplier",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "Integer"))],
    );
    let cons_int = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "Integer"))],
    );
    let cons_str = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
    );

    let shapes_val = lambda_compat_shapes(&ctx, &[lambdas[0]]);
    assert!(!lambda_shapes_match(&ctx, &shapes_val, &[runnable], None));
    assert!(lambda_shapes_match(&ctx, &shapes_val, &[sup_str], None));
    assert!(!lambda_shapes_match(&ctx, &shapes_val, &[sup_int], None));

    // Non-functional types (primitives, classes, arrays, markers, multi-abstract, rigid E) rejected!
    let t_owner = resolve_class(d, "p", "T");
    let rigid_e = type_param_ty(d, t_owner, 0);
    let own_owner = synthetic_owner(d, "Own");
    let own_t = type_param_ty(d, own_owner, 0);
    for never_fn in [
        prim_ty(d, PrimitiveType::Int),
        class_ty(d, "java.lang", "String"),
        array_ty(d, runnable),
        class_ty(d, "p", "Marker"),
        class_ty(d, "p", "TwoAbs"),
        rigid_e,
    ] {
        assert!(
            !lambda_shapes_match(&ctx, &shapes_val, &[never_fn], None),
            "reject {never_fn:?}"
        );
    }
    // Candidate's own type parameter T is NOT rejected.
    assert!(lambda_shapes_match(
        &ctx,
        &shapes_val,
        &[own_t],
        Some(own_owner)
    ));

    let shapes_void = lambda_compat_shapes(&ctx, &[lambdas[1]]);
    assert!(lambda_shapes_match(&ctx, &shapes_void, &[runnable], None));
    assert!(!lambda_shapes_match(&ctx, &shapes_void, &[sup_str], None));

    // Exact method reference Ops::takeInt matches Consumer<Integer>, rejects Consumer<String>.
    let shapes_mref = lambda_compat_shapes(&ctx, &[mref]);
    assert!(lambda_shapes_match(&ctx, &shapes_mref, &[cons_int], None));
    assert!(!lambda_shapes_match(&ctx, &shapes_mref, &[cons_str], None));

    // Kotlin context: plain Kotlin interface without `fun` is rejected while `fun interface` and function type pass.
    let kt_defs = "\
package k
interface PlainHandler { fun handle(s: String): Int }
fun interface FunHandler { fun handle(s: String): Int }
";
    let kt_body = "\
package k
class Host {
    fun m() {
        val f = { s: String -> 1 }
    }
}
";
    let (kdb, ksf) = kotlin_setup(&[], &[kt_defs], kt_body);
    let kd = kdb.db();
    let kctx = context_for(kd, ksf, 0, 0);
    let klambda = find_expr(&kctx, |e| matches!(e, Expr::Lambda { .. }));
    let kshapes = lambda_compat_shapes(&kctx, &[klambda]);
    assert!(kshapes[0].is_some());
    assert!(!lambda_shapes_match(
        &kctx,
        &kshapes,
        &[class_ty(kd, "k", "PlainHandler")],
        None
    ));
    assert!(lambda_shapes_match(
        &kctx,
        &kshapes,
        &[class_ty(kd, "k", "FunHandler")],
        None
    ));
    assert!(lambda_shapes_match(
        &kctx,
        &kshapes,
        &[fn_ty(
            kd,
            &[class_ty(kd, "kotlin", "String")],
            class_ty(kd, "kotlin", "Int")
        )],
        None
    ));
}

#[test]
fn potentially_applicable_handles_varargs_fixed_vs_expanded_conditionals_and_switches() {
    let body = "\
package p;
public class T {
    void m(boolean flag, int k) {
        callPlain(1);
        callFn(x -> x);
        callCond(flag ? (() -> {}) : (() -> {}));
        callMixed(flag ? (() -> {}) : (() -> \"hi\"));
        callSwitch(switch (k) { case 1 -> () -> {}; default -> () -> {}; });
    }
}
";
    let (db, sf) = java_setup(&[SAM_DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);

    let str_ty = class_ty(d, "java.lang", "String");
    let fn_ss = generic_class_ty(
        d,
        "p",
        "Function",
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(str_ty)],
    );
    let runnable = class_ty(d, "java.lang", "Runnable");
    let sup_str = generic_class_ty(d, "p", "Supplier", &[TypeArg::Invariant(str_ty)]);

    // Non-functional args produce empty potential mask.
    let (_, plain_args) = call_args(&ctx, "callPlain");
    let c_int = make_candidate(
        synthetic_member(d, "PA", 0),
        "callPlain",
        vec![prim_ty(d, PrimitiveType::Int)],
        unit_ty(d),
    );
    assert!(potentially_applicable(&ctx, &[c_int], &plain_args).is_empty());

    // Fixed Function vs varargs Function... for `callFn(x -> x)`:
    // Function... is NOT potentially applicable in fixed phases (param is Function[]), IS in Variable phase!
    let (_, fn_args) = call_args(&ctx, "callFn");
    let c_fixed = make_candidate(
        synthetic_member(d, "PA", 1),
        "callFn",
        vec![fn_ss],
        unit_ty(d),
    );
    let c_var = varargs_candidate(
        synthetic_member(d, "PA", 2),
        "callFn",
        vec![array_ty(d, fn_ss)],
        unit_ty(d),
    );
    let mask = potentially_applicable(&ctx, &[c_fixed, c_var], &fn_args);
    assert_eq!(mask.len(), 2);
    assert!(mask[0].fixed && mask[0].variable);
    assert!(!mask[1].fixed && mask[1].variable);

    // When NO candidate passes, potentially_applicable falls back to empty Vec (admits all).
    let c_bad = make_candidate(
        synthetic_member(d, "PA", 3),
        "callFn",
        vec![prim_ty(d, PrimitiveType::Int)],
        unit_ty(d),
    );
    assert!(potentially_applicable(&ctx, &[c_bad], &fn_args).is_empty());

    // Conditional with two void lambdas matches Runnable, excludes Supplier<String>.
    let (_, cond_args) = call_args(&ctx, "callCond");
    let c_run = make_candidate(
        synthetic_member(d, "PA", 4),
        "callCond",
        vec![runnable],
        unit_ty(d),
    );
    let c_sup = make_candidate(
        synthetic_member(d, "PA", 5),
        "callCond",
        vec![sup_str],
        unit_ty(d),
    );
    let cond_mask = potentially_applicable(&ctx, &[c_run.clone(), c_sup.clone()], &cond_args);
    assert_eq!(cond_mask.len(), 2);
    assert!(cond_mask[0].fixed && !cond_mask[1].fixed);

    // Mixed conditional (void + value): neither Runnable nor Supplier fits both -> fallback to empty.
    let (_, mixed_args) = call_args(&ctx, "callMixed");
    for (id, e) in ctx.bwsm.body.exprs.iter() {
        if matches!(e, Expr::Literal(_)) {
            ctx.in_progress
                .expr_tys
                .insert(id, InferTy::Resolved(str_ty));
        }
    }
    assert!(potentially_applicable(&ctx, &[c_run.clone(), c_sup.clone()], &mixed_args).is_empty());

    // Switch expression with two void lambdas matches Runnable, excludes Supplier<String>.
    let (_, sw_args) = call_args(&ctx, "callSwitch");
    let sw_mask = potentially_applicable(&ctx, &[c_run, c_sup], &sw_args);
    assert_eq!(sw_mask.len(), 2);
    assert!(sw_mask[0].fixed && !sw_mask[1].fixed);
}

#[test]
fn call_selection_disambiguates_overloads_with_explicit_lambdas_and_wildcards() {
    let body = "\
package p;
import java.lang.String;
import java.lang.CharSequence;
public class T {
    void m() {
        take((String s) -> {});
        takeWild((CharSequence cs) -> {});
        takeGen((String s) -> 1);
    }
}
";
    let (db, sf) = java_setup(&[SAM_DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);

    let str_ty = class_ty(d, "java.lang", "String");
    let cs_ty = class_ty(d, "java.lang", "CharSequence");
    let int_obj = class_ty(d, "java.lang", "Integer");

    // Attribute explicit lambdas with their function types as the walk does.
    let (_, args_take) = call_args(&ctx, "take");
    ctx.in_progress.expr_tys.insert(
        args_take[0],
        InferTy::Resolved(fn_ty(d, &[str_ty], unit_ty(d))),
    );

    let c_str = make_candidate(
        synthetic_member(d, "EL", 0),
        "take",
        vec![generic_class_ty(
            d,
            "p",
            "Consumer",
            &[TypeArg::Invariant(str_ty)],
        )],
        str_ty,
    );
    let c_int = make_candidate(
        synthetic_member(d, "EL", 1),
        "take",
        vec![generic_class_ty(
            d,
            "p",
            "Consumer",
            &[TypeArg::Invariant(int_obj)],
        )],
        int_obj,
    );
    let sel = CallSelection::among(
        &ctx,
        vec![c_int, c_str.clone()],
        &[Type::new_error(d)],
        &args_take,
    );
    assert!(sel.has_unique_most_specific());
    assert_eq!(sel.best().expect("Consumer<String> wins").name, c_str.name);

    // Wildcard-parameterized formal: Consumer<? super String> accepts (CharSequence cs) -> {},
    // Consumer<? super Integer> does NOT (CharSequence is not a supertype of Integer).
    let (_, args_wild) = call_args(&ctx, "takeWild");
    ctx.in_progress.expr_tys.insert(
        args_wild[0],
        InferTy::Resolved(fn_ty(d, &[cs_ty], unit_ty(d))),
    );
    let c_sup_str = make_candidate(
        synthetic_member(d, "EL", 2),
        "takeWild",
        vec![generic_class_ty(
            d,
            "p",
            "Consumer",
            &[TypeArg::Contravariant(str_ty)],
        )],
        str_ty,
    );
    let c_sup_int = make_candidate(
        synthetic_member(d, "EL", 3),
        "takeWild",
        vec![generic_class_ty(
            d,
            "p",
            "Consumer",
            &[TypeArg::Contravariant(int_obj)],
        )],
        int_obj,
    );
    let sel_wild = CallSelection::among(
        &ctx,
        vec![c_sup_int, c_sup_str.clone()],
        &[Type::new_error(d)],
        &args_wild,
    );
    assert!(sel_wild.has_unique_most_specific());
    assert_eq!(
        sel_wild.best().expect("Consumer<? super String> wins").name,
        c_sup_str.name
    );

    // Explicit lambda against generic candidate formal `<T> void takeGen(Function<T, Integer>)`.
    let (_, args_gen) = call_args(&ctx, "takeGen");
    let lam_gen = args_gen[0];
    if let Expr::Lambda { body: b, .. } = ctx.bwsm.body.exprs[lam_gen] {
        ctx.in_progress.expr_tys.insert(b, InferTy::IntLiteral);
    }
    ctx.in_progress.expr_tys.insert(
        lam_gen,
        InferTy::Resolved(fn_ty(d, &[str_ty], prim_ty(d, PrimitiveType::Int))),
    );
    let o_g = synthetic_owner(d, "TakeGen");
    let t_g = type_param_ty(d, o_g, 0);
    let c_gen_int = generic_candidate(
        synthetic_member(d, "EL", 4),
        "takeGen",
        o_g,
        &["T"],
        vec![vec![]],
        vec![generic_class_ty(
            d,
            "p",
            "Function",
            &[TypeArg::Invariant(t_g), TypeArg::Invariant(int_obj)],
        )],
        int_obj,
    );
    let c_gen_str = generic_candidate(
        synthetic_member(d, "EL", 5),
        "takeGen",
        synthetic_owner(d, "TakeGenStr"),
        &["T"],
        vec![vec![]],
        vec![generic_class_ty(
            d,
            "p",
            "Function",
            &[
                TypeArg::Invariant(type_param_ty(d, synthetic_owner(d, "TakeGenStr"), 0)),
                TypeArg::Invariant(str_ty),
            ],
        )],
        str_ty,
    );
    assert!(is_applicable(
        &ctx,
        &c_gen_int,
        &[Type::new_error(d)],
        &args_gen,
        Phase::Loose
    ));
    assert!(!is_applicable(
        &ctx,
        &c_gen_str,
        &[Type::new_error(d)],
        &args_gen,
        Phase::Loose
    ));
}

#[test]
fn functional_specificity_prefers_value_over_void_subtype_return_and_primitive_vs_reference_match()
{
    let body = "\
package p;
import java.lang.String;
import java.lang.Integer;
public class T {
    void m(boolean flag, Integer boxed) {
        pickVal(() -> Ops.staticStr());
        pickSub(() -> Ops.staticStr());
        pickRel(() -> {});
        pickPrim((String s) -> 1);
        pickRef((String s) -> boxed);
        pickMixed((String s) -> { if (flag) return 1; else return boxed; });
        pickRefMref(Ops::staticInt);
        pickBoxMref(Ops::staticBoxedInt);
        pickGenPrim((String s) -> 1);
    }
}
";
    let (db, sf) = java_setup(&[SAM_DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);

    let str_ty = class_ty(d, "java.lang", "String");
    let cs_ty = class_ty(d, "java.lang", "CharSequence");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let int_t = prim_ty(d, PrimitiveType::Int);
    let runnable = class_ty(d, "java.lang", "Runnable");
    let sub_runnable = class_ty(d, "p", "SubRunnable");
    let sup_str = generic_class_ty(d, "p", "Supplier", &[TypeArg::Invariant(str_ty)]);
    let sup_cs = generic_class_ty(d, "p", "Supplier", &[TypeArg::Invariant(cs_ty)]);
    let sup_int = generic_class_ty(d, "p", "Supplier", &[TypeArg::Invariant(int_obj)]);
    let int_sup = class_ty(d, "p", "IntSupplier");
    let to_int_str = generic_class_ty(d, "p", "ToIntFunction", &[TypeArg::Invariant(str_ty)]);
    let fn_str_int = generic_class_ty(
        d,
        "p",
        "Function",
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_obj)],
    );

    // Populate body expr types for lambdas.
    let (_, a_val) = call_args(&ctx, "pickVal");
    if let Expr::Lambda { body: b, .. } = ctx.bwsm.body.exprs[a_val[0]] {
        ctx.in_progress
            .expr_tys
            .insert(b, InferTy::Resolved(str_ty));
    }
    ctx.in_progress
        .expr_tys
        .insert(a_val[0], InferTy::Resolved(fn_ty(d, &[], str_ty)));

    let (_, a_sub) = call_args(&ctx, "pickSub");
    if let Expr::Lambda { body: b, .. } = ctx.bwsm.body.exprs[a_sub[0]] {
        ctx.in_progress
            .expr_tys
            .insert(b, InferTy::Resolved(str_ty));
    }
    ctx.in_progress
        .expr_tys
        .insert(a_sub[0], InferTy::Resolved(fn_ty(d, &[], str_ty)));

    let (_, a_rel) = call_args(&ctx, "pickRel");
    ctx.in_progress
        .expr_tys
        .insert(a_rel[0], InferTy::Resolved(fn_ty(d, &[], unit_ty(d))));

    let (_, a_prim) = call_args(&ctx, "pickPrim");
    if let Expr::Lambda { body: b, .. } = ctx.bwsm.body.exprs[a_prim[0]] {
        ctx.in_progress.expr_tys.insert(b, InferTy::Resolved(int_t));
    }
    ctx.in_progress
        .expr_tys
        .insert(a_prim[0], InferTy::Resolved(fn_ty(d, &[str_ty], int_t)));

    let (_, a_ref) = call_args(&ctx, "pickRef");
    if let Expr::Lambda { body: b, .. } = ctx.bwsm.body.exprs[a_ref[0]] {
        ctx.in_progress
            .expr_tys
            .insert(b, InferTy::Resolved(int_obj));
    }
    ctx.in_progress
        .expr_tys
        .insert(a_ref[0], InferTy::Resolved(fn_ty(d, &[str_ty], int_obj)));

    let (_, a_mixed) = call_args(&ctx, "pickMixed");
    ctx.in_progress
        .expr_tys
        .insert(a_mixed[0], InferTy::Resolved(fn_ty(d, &[str_ty], int_obj)));
    for (id, e) in ctx.bwsm.body.exprs.iter() {
        match e {
            Expr::Literal(_) => {
                ctx.in_progress
                    .expr_tys
                    .insert(id, InferTy::Resolved(int_t));
            }
            Expr::LocalRef(_) => {
                ctx.in_progress
                    .expr_tys
                    .insert(id, InferTy::Resolved(int_obj));
            }
            _ => {}
        }
    }

    let (_, a_gen_prim) = call_args(&ctx, "pickGenPrim");
    if let Expr::Lambda { body: b, .. } = ctx.bwsm.body.exprs[a_gen_prim[0]] {
        ctx.in_progress.expr_tys.insert(b, InferTy::Resolved(int_t));
    }
    ctx.in_progress
        .expr_tys
        .insert(a_gen_prim[0], InferTy::Resolved(fn_ty(d, &[str_ty], int_t)));

    // 1. Value-returning Supplier<String> beats void-returning Runnable.
    let c_run = make_candidate(
        synthetic_member(d, "FS", 0),
        "pickVal",
        vec![runnable],
        unit_ty(d),
    );
    let c_sup_s = make_candidate(
        synthetic_member(d, "FS", 1),
        "pickVal",
        vec![sup_str],
        str_ty,
    );
    assert!(more_specific(&ctx, &c_sup_s, &c_run, Phase::Strict, &a_val));
    assert!(!more_specific(
        &ctx,
        &c_run,
        &c_sup_s,
        Phase::Strict,
        &a_val
    ));

    // 2. Related functional interfaces (`Supplier<String>` vs `Supplier<CharSequence>`) do NOT trigger
    // JLS 15.12.2.5 functional specificity, while unrelated `Supplier<String>` beats `Producer<CharSequence>`.
    let c_sup_cs = make_candidate(synthetic_member(d, "FS", 2), "pickSub", vec![sup_cs], cs_ty);
    assert!(!more_specific(
        &ctx,
        &c_sup_s,
        &c_sup_cs,
        Phase::Strict,
        &a_sub
    ));
    assert!(!more_specific(
        &ctx,
        &c_sup_cs,
        &c_sup_s,
        Phase::Strict,
        &a_sub
    ));
    let prod_cs = generic_class_ty(d, "p", "Producer", &[TypeArg::Invariant(cs_ty)]);
    let c_prod_cs = make_candidate(
        synthetic_member(d, "FS", 12),
        "pickSub",
        vec![prod_cs],
        cs_ty,
    );
    assert!(more_specific(
        &ctx,
        &c_sup_s,
        &c_prod_cs,
        Phase::Strict,
        &a_sub
    ));
    assert!(!more_specific(
        &ctx,
        &c_prod_cs,
        &c_sup_s,
        Phase::Strict,
        &a_sub
    ));

    // 3. Related functional interfaces: SubRunnable beats Runnable via subtyping alone.
    let c_sub_run = make_candidate(
        synthetic_member(d, "FS", 3),
        "pickRel",
        vec![sub_runnable],
        unit_ty(d),
    );
    assert!(more_specific(
        &ctx,
        &c_sub_run,
        &c_run,
        Phase::Strict,
        &a_rel
    ));
    assert!(!more_specific(
        &ctx,
        &c_run,
        &c_sub_run,
        Phase::Strict,
        &a_rel
    ));

    // 4. Primitive vs reference lambda results: ToIntFunction wins for `1`, Function wins for `boxed`.
    let c_to_int = make_candidate(
        synthetic_member(d, "FS", 4),
        "pickPrim",
        vec![to_int_str],
        int_t,
    );
    let c_fn_int = make_candidate(
        synthetic_member(d, "FS", 5),
        "pickPrim",
        vec![fn_str_int],
        int_obj,
    );
    assert!(more_specific(
        &ctx,
        &c_to_int,
        &c_fn_int,
        Phase::Strict,
        &a_prim
    ));
    assert!(!more_specific(
        &ctx,
        &c_fn_int,
        &c_to_int,
        Phase::Strict,
        &a_prim
    ));

    assert!(more_specific(
        &ctx,
        &c_fn_int,
        &c_to_int,
        Phase::Strict,
        &a_ref
    ));
    assert!(!more_specific(
        &ctx,
        &c_to_int,
        &c_fn_int,
        Phase::Strict,
        &a_ref
    ));

    // 5. Mixed primitive and reference returns in block lambda -> neither wins!
    assert!(!more_specific(
        &ctx,
        &c_to_int,
        &c_fn_int,
        Phase::Strict,
        &a_mixed
    ));
    assert!(!more_specific(
        &ctx,
        &c_fn_int,
        &c_to_int,
        Phase::Strict,
        &a_mixed
    ));

    // 6. Exact method references: primitive Ops::staticInt prefers IntSupplier; boxed prefers Supplier<Integer>.
    let (_, a_mprim) = call_args(&ctx, "pickRefMref");
    let (_, a_mbox) = call_args(&ctx, "pickBoxMref");
    let ops_tid = resolve_class(d, "p", "Ops");
    let ops_ty = class_ty(d, "p", "Ops");
    for &mr in &[a_mprim[0], a_mbox[0]] {
        if let Expr::MethodRef {
            receiver: Some(r), ..
        } = ctx.bwsm.body.exprs[mr]
        {
            ctx.in_progress.record_expr(r, InferTy::Resolved(ops_ty));
            ctx.in_progress.record_type_name(r, ops_tid);
        }
    }
    let c_int_sup = make_candidate(synthetic_member(d, "FS", 6), "m", vec![int_sup], int_t);
    let c_sup_int = make_candidate(synthetic_member(d, "FS", 7), "m", vec![sup_int], int_obj);
    assert!(more_specific(
        &ctx,
        &c_int_sup,
        &c_sup_int,
        Phase::Strict,
        &a_mprim
    ));
    assert!(!more_specific(
        &ctx,
        &c_sup_int,
        &c_int_sup,
        Phase::Strict,
        &a_mprim
    ));
    assert!(more_specific(
        &ctx,
        &c_sup_int,
        &c_int_sup,
        Phase::Strict,
        &a_mbox
    ));
    assert!(!more_specific(
        &ctx,
        &c_int_sup,
        &c_sup_int,
        Phase::Strict,
        &a_mbox
    ));

    // 7. Generic functional specificity (JLS 18.5.4): <T> ToIntFunction<T> vs <T, R> Function<T, R> for `(String s) -> 1`.
    let o_a = synthetic_owner(d, "GenToInt");
    let ta = type_param_ty(d, o_a, 0);
    let c_gen_to_int = generic_candidate(
        synthetic_member(d, "FS", 8),
        "pickGenPrim",
        o_a,
        &["T"],
        vec![vec![]],
        vec![generic_class_ty(
            d,
            "p",
            "ToIntFunction",
            &[TypeArg::Invariant(ta)],
        )],
        int_t,
    );
    let o_b = synthetic_owner(d, "GenFn");
    let tb0 = type_param_ty(d, o_b, 0);
    let tb1 = type_param_ty(d, o_b, 1);
    let c_gen_fn = generic_candidate(
        synthetic_member(d, "FS", 9),
        "pickGenPrim",
        o_b,
        &["T", "R"],
        vec![vec![], vec![]],
        vec![generic_class_ty(
            d,
            "p",
            "Function",
            &[TypeArg::Invariant(tb0), TypeArg::Invariant(tb1)],
        )],
        tb1,
    );
    assert!(more_specific(
        &ctx,
        &c_gen_to_int,
        &c_gen_fn,
        Phase::Strict,
        &a_gen_prim
    ));
    assert!(!more_specific(
        &ctx,
        &c_gen_fn,
        &c_gen_to_int,
        Phase::Strict,
        &a_gen_prim
    ));
}

#[test]
fn nested_generic_call_applicability_checks_return_fit_boxing_and_memoizes_formal_fits() {
    let body = "\
package p;
public class T {
    void m() {
        outer(inner());
        outerNum(innerBox());
    }
    static Object inner() { return null; }
    static Object innerBox() { return null; }
}
";
    let (db, sf) = java_setup(&[SAM_DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);

    let (_, outer_args) = call_args(&ctx, "outer");
    let inner_call = outer_args[0];
    let inner_owner = synthetic_owner(d, "InnerList");
    let inner_t = type_param_ty(d, inner_owner, 0);
    let inner_ret = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(inner_t)]);
    ctx.nested_calls.insert(
        inner_call,
        NestedCall {
            call: inner_call,
            owner: inner_owner,
            declared_bounds: vec![vec![]],
            pairs: vec![],
            joined: vec![],
            ret: inner_ret,
            throws: vec![],
            exact: vec![],
            recorded: vec![],
            pending: vec![],
        },
    );

    let str_ty = class_ty(d, "java.lang", "String");
    let list_str = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(str_ty)]);
    let col_str = generic_class_ty(d, "java.util", "Collection", &[TypeArg::Invariant(str_ty)]);
    let set_str = generic_class_ty(d, "java.util", "Set", &[TypeArg::Invariant(str_ty)]);

    let c_list = make_candidate(
        synthetic_member(d, "NC", 0),
        "outer",
        vec![list_str],
        unit_ty(d),
    );
    let c_col = make_candidate(
        synthetic_member(d, "NC", 1),
        "outer",
        vec![col_str],
        unit_ty(d),
    );
    let c_set = make_candidate(
        synthetic_member(d, "NC", 2),
        "outer",
        vec![set_str],
        unit_ty(d),
    );
    let c_err = make_candidate(
        synthetic_member(d, "NC", 3),
        "outer",
        vec![Type::new_error(d)],
        unit_ty(d),
    );

    assert!(is_applicable(
        &ctx,
        &c_list,
        &[Type::new_error(d)],
        &outer_args,
        Phase::Strict
    ));
    assert!(is_applicable(
        &ctx,
        &c_col,
        &[Type::new_error(d)],
        &outer_args,
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &c_set,
        &[Type::new_error(d)],
        &outer_args,
        Phase::Strict
    ));
    assert!(is_applicable(
        &ctx,
        &c_err,
        &[Type::new_error(d)],
        &outer_args,
        Phase::Strict
    ));

    // Memoization table caches (arg, formal, phase).
    assert_eq!(
        ctx.formal_fits
            .borrow()
            .get(&(inner_call, list_str, Phase::Strict as u8)),
        Some(&true)
    );
    assert_eq!(
        ctx.formal_fits
            .borrow()
            .get(&(inner_call, set_str, Phase::Strict as u8)),
        Some(&false)
    );

    // Nested generic call meeting generic candidate formal joins constraint systems.
    let o_outer = synthetic_owner(d, "OuterGen");
    let t_outer = type_param_ty(d, o_outer, 0);
    let c_gen_col = generic_candidate(
        synthetic_member(d, "NC", 4),
        "outer",
        o_outer,
        &["U"],
        vec![vec![]],
        vec![generic_class_ty(
            d,
            "java.util",
            "Collection",
            &[TypeArg::Invariant(t_outer)],
        )],
        unit_ty(d),
    );
    assert!(is_applicable(
        &ctx,
        &c_gen_col,
        &[Type::new_error(d)],
        &outer_args,
        Phase::Strict
    ));

    // Strict phase forbids unboxing of a nested generic call whose return is a reference type.
    let (_, num_args) = call_args(&ctx, "outerNum");
    let box_call = num_args[0];
    let box_owner = synthetic_owner(d, "InnerBox");
    let box_t = type_param_ty(d, box_owner, 0);
    ctx.nested_calls.insert(
        box_call,
        NestedCall {
            call: box_call,
            owner: box_owner,
            declared_bounds: vec![vec![class_ty(d, "java.lang", "Integer")]],
            pairs: vec![],
            joined: vec![],
            ret: box_t,
            throws: vec![],
            exact: vec![],
            recorded: vec![],
            pending: vec![],
        },
    );
    ctx.in_progress.expr_tys.insert(
        box_call,
        InferTy::Resolved(class_ty(d, "java.lang", "Integer")),
    );
    let c_prim_int = make_candidate(
        synthetic_member(d, "NC", 5),
        "outerNum",
        vec![prim_ty(d, PrimitiveType::Int)],
        unit_ty(d),
    );
    assert!(!is_applicable(
        &ctx,
        &c_prim_int,
        &[class_ty(d, "java.lang", "Integer")],
        &num_args,
        Phase::Strict
    ));
    assert!(is_applicable(
        &ctx,
        &c_prim_int,
        &[class_ty(d, "java.lang", "Integer")],
        &num_args,
        Phase::Loose
    ));
}
