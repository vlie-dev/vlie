// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `bind_lambda_implicit_scope`.

use vlie_hir_queries::{Expr, ParameterlessLambda};
use vlie_inference_callback_attribution::method_reference_attribution::bind_lambda_implicit_scope;
use vlie_inference_context::context::Expected;
use vlie_inference_context::pcla;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    find_expr, fn_ty, resolve_class, top_level_context,
};
use crate::method_reference_attribution::{first_lambda_scope, lambda_body_of};

#[test]
fn bind_lambda_implicit_scope_binds_kotlin_it_and_receiver_together() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Receiver\n\
         fun demo() {\n\
             val f = { it }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = top_level_context(db.db(), sf, 1);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let body = lambda_body_of(&ctx, lambda);
    let recv_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Receiver"),
        &[],
        Nullability::NotNull,
    );
    let string_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let implicit =
        bind_lambda_implicit_scope(&mut ctx, lambda, body, Some(recv_ty), Some(&[string_ty]));
    assert_eq!(implicit, Some(string_ty));

    let recorded_it = ctx
        .implicit_its
        .get(&lambda)
        .expect("implicit_its entry must be recorded")
        .expect("expected Some(ImplicitIt)");
    assert_eq!(recorded_it.lambda, ParameterlessLambda::Own(lambda));
    assert_eq!(recorded_it.ty, Some(string_ty));

    let scope = first_lambda_scope(&ctx, body);
    let bound_recv = ctx
        .lambda_receiver_scopes
        .get(&scope)
        .expect("lambda receiver scope must be bound");
    assert_eq!(bound_recv.lambda, lambda);
    assert_eq!(bound_recv.ty, recv_ty);
}

#[test]
fn bind_lambda_implicit_scope_without_receiver_leaves_receiver_scopes_empty() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun demo() {\n\
             val f = { it }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = top_level_context(db.db(), sf, 0);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let body = lambda_body_of(&ctx, lambda);
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    let implicit = bind_lambda_implicit_scope(&mut ctx, lambda, body, None, Some(&[int_ty]));
    assert_eq!(implicit, Some(int_ty));
    assert!(ctx.lambda_receiver_scopes.is_empty());
}

#[test]
fn bind_lambda_implicit_scope_handles_absent_zero_and_multi_param_taken_lists() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun demo() {\n\
             val a = { 1 }\n\
             val b = { 2 }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = top_level_context(db.db(), sf, 0);

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 2);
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

    // Zero-parameter target: `it` is absent.
    let body_a = lambda_body_of(&ctx, lambdas[0]);
    let res_a = bind_lambda_implicit_scope(&mut ctx, lambdas[0], body_a, None, Some(&[]));
    assert!(res_a.is_none());
    assert!(
        ctx.implicit_its
            .get(&lambdas[0])
            .expect("zero-param entry recorded")
            .is_none()
    );

    // Two-parameter target: `it` is also absent.
    let body_b = lambda_body_of(&ctx, lambdas[1]);
    let res_b =
        bind_lambda_implicit_scope(&mut ctx, lambdas[1], body_b, None, Some(&[int_ty, str_ty]));
    assert!(res_b.is_none());
    assert!(
        ctx.implicit_its
            .get(&lambdas[1])
            .expect("two-param entry recorded")
            .is_none()
    );
}

#[test]
fn bind_lambda_implicit_scope_distinguishes_absent_vs_unknown_when_taken_is_none() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun demo() {\n\
             val noTarget = { 1 }\n\
             val nonFnTarget = { 2 }\n\
             val unknownTarget = { 3 }\n\
             val fnTarget = { 4 }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = top_level_context(db.db(), sf, 0);

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 4);
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let fn_int_str = fn_ty(ctx.db, None, &[int_ty], str_ty, false);

    // Expected::Nothing -> gives_no_target == true -> Absent (None entry).
    ctx.push_expected(Expected::Nothing);
    let body0 = lambda_body_of(&ctx, lambdas[0]);
    assert!(bind_lambda_implicit_scope(&mut ctx, lambdas[0], body0, None, None).is_none());
    ctx.pop_expected();
    assert!(
        ctx.implicit_its
            .get(&lambdas[0])
            .expect("Expected::Nothing recorded")
            .is_none()
    );

    // Non-functional Expected::Type(String) -> gives_no_target == true -> Absent.
    ctx.push_expected(Expected::Type(InferTy::Resolved(str_ty)));
    let body1 = lambda_body_of(&ctx, lambdas[1]);
    assert!(bind_lambda_implicit_scope(&mut ctx, lambdas[1], body1, None, None).is_none());
    ctx.pop_expected();
    assert!(
        ctx.implicit_its
            .get(&lambdas[1])
            .expect("non-functional target recorded")
            .is_none()
    );

    // Expected::Unknown -> gives_no_target == false -> Unknown (`Own(lambda)` with `ty: None`).
    ctx.push_expected(Expected::Unknown);
    let body2 = lambda_body_of(&ctx, lambdas[2]);
    assert!(bind_lambda_implicit_scope(&mut ctx, lambdas[2], body2, None, None).is_none());
    ctx.pop_expected();
    let unknown_it = ctx
        .implicit_its
        .get(&lambdas[2])
        .expect("Expected::Unknown recorded")
        .expect("Unknown still binds Own(lambda)");
    assert_eq!(unknown_it.lambda, ParameterlessLambda::Own(lambdas[2]));
    assert!(unknown_it.ty.is_none());

    // Functional Expected::Type((Int) -> String) with taken = None -> Unknown (`Own(lambda)`).
    ctx.push_expected(Expected::Type(InferTy::Resolved(fn_int_str)));
    let body3 = lambda_body_of(&ctx, lambdas[3]);
    assert!(bind_lambda_implicit_scope(&mut ctx, lambdas[3], body3, None, None).is_none());
    ctx.pop_expected();
    let fn_it = ctx
        .implicit_its
        .get(&lambdas[3])
        .expect("functional target with None taken recorded")
        .expect("expected Own(lambda) with None ty");
    assert_eq!(fn_it.lambda, ParameterlessLambda::Own(lambdas[3]));
    assert!(fn_it.ty.is_none());
}

#[test]
fn bind_lambda_implicit_scope_nested_lambdas_inherit_shadow_and_isolate_receivers() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class OuterRecv\n\
         class InnerRecv\n\
         fun demo() {\n\
             val f = {\n\
                 val inherit = { it }\n\
                 val shadow = { it }\n\
                 val deep = { { it } }\n\
             }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = top_level_context(db.db(), sf, 2);

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 5);
    let outer = lambdas[0];
    let inherit_inner = lambdas[1];
    let shadow_inner = lambdas[2];
    let deep_mid = lambdas[3];
    let deep_leaf = lambdas[4];

    let outer_recv = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "OuterRecv"),
        &[],
        Nullability::NotNull,
    );
    let inner_recv = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "InnerRecv"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    // Bind outer lambda with `it: String` and `OuterRecv`.
    let outer_body = lambda_body_of(&ctx, outer);
    assert_eq!(
        bind_lambda_implicit_scope(
            &mut ctx,
            outer,
            outer_body,
            Some(outer_recv),
            Some(&[str_ty])
        ),
        Some(str_ty)
    );

    // Inner 0-param lambda inherits outer's `it: String` and binds its own `InnerRecv`.
    let inherit_body = lambda_body_of(&ctx, inherit_inner);
    assert!(
        bind_lambda_implicit_scope(
            &mut ctx,
            inherit_inner,
            inherit_body,
            Some(inner_recv),
            Some(&[]),
        )
        .is_none()
    );
    let inherited = ctx
        .implicit_its
        .get(&inherit_inner)
        .expect("inherited entry recorded")
        .expect("inner 0-param lambda must inherit outer it");
    assert_eq!(inherited.lambda, ParameterlessLambda::Own(outer));
    assert_eq!(inherited.ty, Some(str_ty));

    // Separate lambda receiver scopes for outer and inner.
    let outer_scope = first_lambda_scope(&ctx, outer_body);
    let inner_scope = first_lambda_scope(&ctx, inherit_body);
    assert_ne!(outer_scope, inner_scope);
    assert_eq!(
        ctx.lambda_receiver_scopes
            .get(&outer_scope)
            .expect("outer receiver")
            .ty,
        outer_recv
    );
    assert_eq!(
        ctx.lambda_receiver_scopes
            .get(&inner_scope)
            .expect("inner receiver")
            .ty,
        inner_recv
    );

    // Inner 1-param lambda shadows outer's `it` with `Int`.
    let shadow_body = lambda_body_of(&ctx, shadow_inner);
    assert_eq!(
        bind_lambda_implicit_scope(&mut ctx, shadow_inner, shadow_body, None, Some(&[int_ty])),
        Some(int_ty)
    );
    let shadowed = ctx
        .implicit_its
        .get(&shadow_inner)
        .expect("shadow entry recorded")
        .expect("expected Own(shadow_inner)");
    assert_eq!(shadowed.lambda, ParameterlessLambda::Own(shadow_inner));
    assert_eq!(shadowed.ty, Some(int_ty));

    // 3-level nesting: mid is 0-param (inherits outer), leaf is 0-param (inherits outer through mid).
    let mid_body = lambda_body_of(&ctx, deep_mid);
    let leaf_body = lambda_body_of(&ctx, deep_leaf);
    assert!(bind_lambda_implicit_scope(&mut ctx, deep_mid, mid_body, None, Some(&[])).is_none());
    assert!(bind_lambda_implicit_scope(&mut ctx, deep_leaf, leaf_body, None, Some(&[])).is_none());
    let leaf_it = ctx
        .implicit_its
        .get(&deep_leaf)
        .expect("leaf entry recorded")
        .expect("leaf must inherit outer it transitively");
    assert_eq!(leaf_it.lambda, ParameterlessLambda::Own(outer));
    assert_eq!(leaf_it.ty, Some(str_ty));
}

#[test]
fn bind_lambda_implicit_scope_explicit_params_and_anonymous_fun_skip_it_but_bind_receiver() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Scope\n\
         fun demo() {\n\
             val named = { x: Int -> x }\n\
             val empty = { -> 1 }\n\
             val anon = fun(x: Int) = x\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = top_level_context(db.db(), sf, 1);

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 3);
    let scope_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Scope"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    for &lambda in &lambdas {
        let body = lambda_body_of(&ctx, lambda);
        let implicit =
            bind_lambda_implicit_scope(&mut ctx, lambda, body, Some(scope_ty), Some(&[int_ty]));
        assert!(implicit.is_none());
        assert!(!ctx.implicit_its.contains_key(&lambda));
        let scope = first_lambda_scope(&ctx, body);
        let bound = ctx
            .lambda_receiver_scopes
            .get(&scope)
            .expect("receiver still bound for explicit-param lambda/anon fun");
        assert_eq!(bound.lambda, lambda);
        assert_eq!(bound.ty, scope_ty);
    }
}

#[test]
fn bind_lambda_implicit_scope_is_noop_for_java_lambdas() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m() {\n\
                 Object a = (java.util.function.Function<String, Integer>) (s -> s.length());\n\
                 Object b = (Runnable) (() -> {});\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 2);
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );

    for &lambda in &lambdas {
        let body = lambda_body_of(&ctx, lambda);
        let implicit = bind_lambda_implicit_scope(&mut ctx, lambda, body, None, Some(&[str_ty]));
        assert!(implicit.is_none());
    }
    assert!(ctx.implicit_its.is_empty());
    assert!(ctx.lambda_receiver_scopes.is_empty());
}

#[test]
fn bind_lambda_implicit_scope_receiver_respects_pcla_trial_rollback() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class BuilderA\n\
         class BuilderB\n\
         fun demo() {\n\
             val f = { 1 }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = top_level_context(db.db(), sf, 2);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let body = lambda_body_of(&ctx, lambda);
    let scope = first_lambda_scope(&ctx, body);
    let recv_a = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "BuilderA"),
        &[],
        Nullability::NotNull,
    );
    let recv_b = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "BuilderB"),
        &[],
        Nullability::NotNull,
    );

    // Bind initial receiver A, then speculatively rebind to B inside a rejected trial.
    bind_lambda_implicit_scope(&mut ctx, lambda, body, Some(recv_a), Some(&[]));
    assert_eq!(
        ctx.lambda_receiver_scopes
            .get(&scope)
            .expect("initial receiver")
            .ty,
        recv_a
    );

    ctx.pcla.begin_trial();
    bind_lambda_implicit_scope(&mut ctx, lambda, body, Some(recv_b), Some(&[]));
    assert_eq!(
        ctx.lambda_receiver_scopes
            .get(&scope)
            .expect("trial receiver")
            .ty,
        recv_b
    );
    pcla::finish_trial(&mut ctx, false);

    assert_eq!(
        ctx.lambda_receiver_scopes
            .get(&scope)
            .expect("restored receiver after rejected trial")
            .ty,
        recv_a
    );
}
