// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `callback_at` and `method_ref_owner_name`.

use vlie_declaration_index::declared_nested_type_id;
use vlie_hir_queries::Expr;
use vlie_inference_callback_attribution::method_reference_attribution::{
    callback_at, method_ref_owner_name,
};
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, InferenceVarId, Nullability, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    find_expr, fn_ty, resolve_class, top_level_context,
};
use crate::method_reference_attribution::{
    bind_error_receiver, bind_type_qualifier, bind_value_receiver,
};

// ── callback_at ────────────────────────────────────────────────────────────

#[test]
fn callback_at_classifies_java_implicit_explicit_and_zero_param_lambdas() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m() {\n\
                 Object a = (java.util.function.Function<String, Integer>) (s -> s.length());\n\
                 Object b = (java.util.function.BiFunction<String, Integer, String>) ((x, y) -> x);\n\
                 Object c = (java.util.function.Function<String, Integer>) ((String s) -> s.length());\n\
                 Object d = (java.util.function.Supplier<Integer>) (() -> 1);\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 4);
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let func_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.util.function", "Function"),
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        Nullability::Unknown,
    );
    let bifunc_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.util.function", "BiFunction"),
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(int_ty),
            TypeArg::Invariant(str_ty),
        ],
        Nullability::Unknown,
    );
    let supplier_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.util.function", "Supplier"),
        &[TypeArg::Invariant(int_ty)],
        Nullability::Unknown,
    );

    // Single-param implicitly typed lambda has inputs.
    let cb0 = callback_at(&ctx, lambdas[0], func_ty).expect("lambda must produce Callback");
    assert_eq!(cb0.arg, lambdas[0]);
    assert_eq!(cb0.param, func_ty);
    assert!(cb0.has_inputs);

    // Multi-param implicitly typed lambda has inputs.
    let cb1 = callback_at(&ctx, lambdas[1], bifunc_ty).expect("lambda must produce Callback");
    assert!(cb1.has_inputs);

    // Explicitly typed lambda has no deferred inputs.
    let cb2 = callback_at(&ctx, lambdas[2], func_ty).expect("lambda must produce Callback");
    assert!(!cb2.has_inputs);

    // Zero-parameter Java lambda has no inputs against Supplier.
    let cb3 = callback_at(&ctx, lambdas[3], supplier_ty).expect("lambda must produce Callback");
    assert!(!cb3.has_inputs);
}

#[test]
fn callback_at_classifies_kotlin_lambdas_implicit_it_and_receiver_function_types() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun demo() {\n\
             val implicit = { x -> x }\n\
             val partial = { x: Int, y -> x }\n\
             val explicit = { x: Int -> x }\n\
             val emptyExplicit = { -> 1 }\n\
             val paramless = { it }\n\
             val anon = fun(x: Int) = x\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = top_level_context(db.db(), sf, 0);

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 6);
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let plain_fn0 = fn_ty(ctx.db, None, &[], int_ty, false);
    let plain_fn1 = fn_ty(ctx.db, None, &[int_ty], int_ty, false);
    let plain_fn2 = fn_ty(ctx.db, None, &[int_ty, str_ty], int_ty, false);
    let recv_fn0 = fn_ty(ctx.db, Some(str_ty), &[], int_ty, false);
    let recv_fn1 = fn_ty(ctx.db, Some(str_ty), &[int_ty], int_ty, false);

    // Implicitly typed `{ x -> x }` -> has_inputs = true.
    assert!(
        callback_at(&ctx, lambdas[0], plain_fn1)
            .expect("cb")
            .has_inputs
    );
    // Partially typed `{ x: Int, y -> x }` -> has_inputs = true.
    assert!(
        callback_at(&ctx, lambdas[1], plain_fn2)
            .expect("cb")
            .has_inputs
    );
    // Explicitly typed `{ x: Int -> x }` -> false for plain fn, true for receiver fn.
    assert!(
        !callback_at(&ctx, lambdas[2], plain_fn1)
            .expect("cb")
            .has_inputs
    );
    assert!(
        callback_at(&ctx, lambdas[2], recv_fn1)
            .expect("cb")
            .has_inputs
    );
    // Explicit empty `{ -> 1 }` -> false for plain fn0, true for receiver fn0.
    assert!(
        !callback_at(&ctx, lambdas[3], plain_fn0)
            .expect("cb")
            .has_inputs
    );
    assert!(
        callback_at(&ctx, lambdas[3], recv_fn0)
            .expect("cb")
            .has_inputs
    );
    // Parameterless `{ it }` takes implicit param -> true even against plain fn0 or fn1.
    assert!(
        callback_at(&ctx, lambdas[4], plain_fn1)
            .expect("cb")
            .has_inputs
    );
    assert!(
        callback_at(&ctx, lambdas[4], plain_fn0)
            .expect("cb")
            .has_inputs
    );
    // Anonymous `fun(x: Int) = x` -> false for plain fn1, true for receiver fn1.
    assert!(
        !callback_at(&ctx, lambdas[5], plain_fn1)
            .expect("cb")
            .has_inputs
    );
    assert!(
        callback_at(&ctx, lambdas[5], recv_fn1)
            .expect("cb")
            .has_inputs
    );
}

#[test]
fn callback_at_distinguishes_java_exact_vs_inexact_method_references() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {\n\
             Box(T t) {}\n\
             T get() { return null; }\n\
         }\n\
         class Helper {\n\
             static <T> T id(T x) { return x; }\n\
             static void variadic(String... xs) {}\n\
         }\n\
         class Use {\n\
             void m(String s, Box<String> box) {\n\
                 Object a = String::length;\n\
                 Object b = s::length;\n\
                 Object c = int[]::new;\n\
                 Object d = Box<String>::new;\n\
                 Object e = String::valueOf;\n\
                 Object f = Helper::id;\n\
                 Object g = Box::get;\n\
                 Object h = Helper::variadic;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 8);

    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let box_id = resolve_class(ctx.db, "", "Box");
    let helper_id = resolve_class(ctx.db, "", "Helper");
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let raw_box_ty = applied_ty(ctx.db, box_id, &[], Nullability::Unknown);
    let helper_ty = applied_ty(ctx.db, helper_id, &[], Nullability::Unknown);
    let obj_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    );

    bind_type_qualifier(&mut ctx, refs[0], str_id, str_ty);
    bind_value_receiver(&mut ctx, refs[1], str_ty);
    bind_type_qualifier(&mut ctx, refs[4], str_id, str_ty);
    bind_type_qualifier(&mut ctx, refs[5], helper_id, helper_ty);
    bind_type_qualifier(&mut ctx, refs[6], box_id, raw_box_ty);
    bind_type_qualifier(&mut ctx, refs[7], helper_id, helper_ty);

    // Exact Java method refs -> has_inputs = false.
    assert!(
        !callback_at(&ctx, refs[0], obj_ty)
            .expect("String::length")
            .has_inputs
    );
    assert!(
        !callback_at(&ctx, refs[1], obj_ty)
            .expect("s::length")
            .has_inputs
    );
    assert!(
        !callback_at(&ctx, refs[2], obj_ty)
            .expect("int[]::new")
            .has_inputs
    );
    assert!(
        !callback_at(&ctx, refs[3], obj_ty)
            .expect("Box<String>::new")
            .has_inputs
    );

    // Inexact Java method refs (overloaded, generic without type args, raw generic, varargs) -> true.
    assert!(
        callback_at(&ctx, refs[4], obj_ty)
            .expect("String::valueOf")
            .has_inputs
    );
    assert!(
        callback_at(&ctx, refs[5], obj_ty)
            .expect("Helper::id")
            .has_inputs
    );
    assert!(
        callback_at(&ctx, refs[6], obj_ty)
            .expect("Box::get")
            .has_inputs
    );
    assert!(
        callback_at(&ctx, refs[7], obj_ty)
            .expect("Helper::variadic")
            .has_inputs
    );
}

#[test]
fn callback_at_marks_all_kotlin_callable_refs_as_having_inputs_and_ignores_non_callbacks() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun topFn(x: Int): Int = x\n\
         fun demo(s: String) {\n\
             val a = ::topFn\n\
             val b = String::length\n\
             val c = s::length\n\
             val d = 42\n\
             val e = s\n\
             val f = topFn(1)\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = top_level_context(db.db(), sf, 1);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 3);
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let any_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::NotNull,
    );

    // Every Kotlin callable reference has has_inputs = true regardless of exactness.
    for &r in &refs {
        let cb = callback_at(&ctx, r, any_ty).expect("Kotlin callable ref must be a Callback");
        assert_eq!(cb.arg, r);
        assert_eq!(cb.param, any_ty);
        assert!(cb.has_inputs);
    }

    // Non-callback expressions return None.
    assert!(callback_at(&ctx, lit, any_ty).is_none());
    assert!(callback_at(&ctx, call, any_ty).is_none());
}

#[test]
fn callback_at_returns_none_for_non_callback_java_expressions() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             int helper(int x) { return x; }\n\
             void m(String s) {\n\
                 int a = 1 + 2;\n\
                 int b = helper(3);\n\
                 String c = new String();\n\
                 String d = s;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 1);

    let bin = find_expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let new_expr = find_expr(&ctx, |e| matches!(e, Expr::New { .. }));
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let obj_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    );

    assert!(callback_at(&ctx, bin, obj_ty).is_none());
    assert!(callback_at(&ctx, call, obj_ty).is_none());
    assert!(callback_at(&ctx, new_expr, obj_ty).is_none());
    assert!(callback_at(&ctx, lit, obj_ty).is_none());
}

// ── method_ref_owner_name ──────────────────────────────────────────────────

#[test]
fn method_ref_owner_name_resolves_class_nested_parameterized_receiver_and_rejects_array_or_unknown()
{
    let (mut db, sf) = TestDb::single_java(
        "class Outer {\n\
             static class Inner {\n\
                 static class Deep { static void go() {} }\n\
                 static void run() {}\n\
             }\n\
         }\n\
         class Box<T> { T get() { return null; } }\n\
         class Bounded<T extends CharSequence> {\n\
             void m(String s, Outer.Inner inner, Box<String> box) {\n\
                 Object a = String::length;\n\
                 Object b = Outer.Inner::run;\n\
                 Object c = Outer.Inner.Deep::go;\n\
                 Object d = Box<String>::get;\n\
                 Object e = s::length;\n\
                 Object f = inner::run;\n\
                 Object g = box::get;\n\
                 Object h = String[]::new;\n\
                 Object i = int[][]::new;\n\
                 Object j = UnknownClass::foo;\n\
                 Object k = T::toString;\n\
                 int lit = 0;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 11);
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let outer_id = resolve_class(ctx.db, "", "Outer");
    let inner_id = declared_nested_type_id(ctx.db, outer_id, "Inner").expect("Outer.Inner");
    let deep_id = declared_nested_type_id(ctx.db, inner_id, "Deep").expect("Outer.Inner.Deep");
    let box_id = resolve_class(ctx.db, "", "Box");

    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let inner_ty = applied_ty(ctx.db, inner_id, &[], Nullability::Unknown);
    let deep_ty = applied_ty(ctx.db, deep_id, &[], Nullability::Unknown);
    let box_str_ty = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );

    bind_type_qualifier(&mut ctx, refs[0], str_id, str_ty);
    bind_type_qualifier(&mut ctx, refs[1], inner_id, inner_ty);
    bind_type_qualifier(&mut ctx, refs[2], deep_id, deep_ty);
    bind_value_receiver(&mut ctx, refs[4], str_ty);
    bind_value_receiver(&mut ctx, refs[5], inner_ty);
    bind_value_receiver(&mut ctx, refs[6], box_str_ty);
    bind_error_receiver(&mut ctx, refs[9]);
    bind_error_receiver(&mut ctx, refs[10]);

    assert_eq!(
        method_ref_owner_name(&ctx, refs[0]).as_deref(),
        Some("String")
    );
    assert_eq!(
        method_ref_owner_name(&ctx, refs[1]).as_deref(),
        Some("Outer.Inner")
    );
    assert_eq!(
        method_ref_owner_name(&ctx, refs[2]).as_deref(),
        Some("Outer.Inner.Deep")
    );
    assert_eq!(method_ref_owner_name(&ctx, refs[3]).as_deref(), Some("Box"));
    assert_eq!(
        method_ref_owner_name(&ctx, refs[4]).as_deref(),
        Some("String")
    );
    assert_eq!(
        method_ref_owner_name(&ctx, refs[5]).as_deref(),
        Some("Outer.Inner")
    );
    assert_eq!(method_ref_owner_name(&ctx, refs[6]).as_deref(), Some("Box"));

    // Array qualifiers, unresolved qualifiers, and non-MethodRef expressions return None.
    assert!(method_ref_owner_name(&ctx, refs[7]).is_none());
    assert!(method_ref_owner_name(&ctx, refs[8]).is_none());
    assert!(method_ref_owner_name(&ctx, refs[9]).is_none());
    assert!(method_ref_owner_name(&ctx, lit).is_none());

    // Bounded type parameter `T extends CharSequence` resolves its bound owner name.
    assert_eq!(
        method_ref_owner_name(&ctx, refs[10]).as_deref(),
        Some("CharSequence")
    );

    // Unsolved inference variable on a value receiver returns None.
    let Expr::MethodRef {
        receiver: Some(recv_s),
        ..
    } = ctx.bwsm.body.exprs[refs[4]]
    else {
        panic!("expected receiver");
    };
    ctx.in_progress
        .record_expr(recv_s, InferTy::Var(InferenceVarId::new(0)));
    assert!(method_ref_owner_name(&ctx, refs[4]).is_none());
}
