// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`formal_at`], [`Arguments::of`], [`Arguments::argument_of_pair`],
//! and [`Arguments::standalone_known`].

use vlie_hir_queries::Expr;
use vlie_inference_candidate_mapping::java_argument_mapping::{Arguments, formal_at};
use vlie_inference_context::state::JoinedKind;
use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

use super::{applied1, java_db, make_nested_call};
use crate::common::{
    applied_ty, array_ty, context_for, find_all_exprs_sorted, find_expr, prim_ty, resolve_class,
};

#[test]
fn formal_at_fixed_arity_in_bounds_out_of_bounds_and_empty() {
    let (db, sf) = java_db("package p; class C { void m() {} }");
    let ctx = context_for(db.db(), sf, 0, 0);
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);

    assert_eq!(formal_at(&ctx, &[], false, 0, 0, str_ty), None);
    assert_eq!(
        formal_at(&ctx, &[str_ty, int_ty], false, 2, 0, str_ty),
        Some(str_ty)
    );
    assert_eq!(
        formal_at(&ctx, &[str_ty, int_ty], false, 2, 1, int_ty),
        Some(int_ty)
    );
    assert_eq!(
        formal_at(&ctx, &[str_ty, int_ty], false, 3, 2, str_ty),
        None
    );
}

#[test]
fn formal_at_varargs_handles_empty_fixed_element_whole_array_and_non_array_last() {
    let (db, sf) = java_db("package p; class C { void m() {} }");
    let ctx = context_for(db.db(), sf, 0, 0);
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let obj_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let str_arr = array_ty(db.db(), str_ty);
    let obj_arr = array_ty(db.db(), obj_ty);
    let int_arr = array_ty(db.db(), int_ty);
    let str_arr_2d = array_ty(db.db(), str_arr);

    // Empty parameter list under varargs yields None.
    assert_eq!(formal_at(&ctx, &[], true, 1, 0, str_ty), None);

    // Fixed parameter before varargs.
    assert_eq!(
        formal_at(&ctx, &[int_ty, str_arr], true, 3, 0, int_ty),
        Some(int_ty)
    );
    // Single matching array in the sole vararg slot binds whole array (JLS 15.12.4.2).
    assert_eq!(
        formal_at(&ctx, &[int_ty, str_arr], true, 2, 1, str_arr),
        Some(str_arr)
    );
    assert_eq!(
        formal_at(&ctx, &[obj_arr], true, 1, 0, str_arr),
        Some(obj_arr)
    );
    // Single primitive array matching primitive vararg binds whole array.
    assert_eq!(
        formal_at(&ctx, &[int_arr], true, 1, 0, int_arr),
        Some(int_arr)
    );
    // Single primitive array passed to Object... cannot bind Object[], so binds element Object.
    assert_eq!(
        formal_at(&ctx, &[obj_arr], true, 1, 0, int_arr),
        Some(obj_ty)
    );
    // Single non-array passed to String... binds element String.
    assert_eq!(
        formal_at(&ctx, &[str_arr], true, 1, 0, str_ty),
        Some(str_ty)
    );
    // Multiple vararg arguments bind element type even if an individual arg is an array.
    assert_eq!(
        formal_at(&ctx, &[str_arr], true, 2, 0, str_arr),
        Some(str_ty)
    );
    assert_eq!(
        formal_at(&ctx, &[str_arr], true, 2, 1, str_arr),
        Some(str_ty)
    );
    // 1D array passed to 2D vararg String[]... lacks dimension, binds element String[].
    assert_eq!(
        formal_at(&ctx, &[str_arr_2d], true, 1, 0, str_arr),
        Some(str_arr)
    );
    // 2D array passed to 2D vararg String[]... binds whole 2D array.
    assert_eq!(
        formal_at(&ctx, &[str_arr_2d], true, 1, 0, str_arr_2d),
        Some(str_arr_2d)
    );
    // Non-array last parameter with varargs=true falls back to returning `last`.
    assert_eq!(formal_at(&ctx, &[str_ty], true, 2, 1, str_ty), Some(str_ty));
}

#[test]
fn arguments_of_positional_extra_and_varargs() {
    let (db, sf) = java_db(
        "package p;\n\
         class C {\n\
             void m(String a, int b, String[] arr) {\n\
                 target(a, b, arr);\n\
             }\n\
             void target(Object... xs) {}\n\
         }",
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let str_arr = array_ty(db.db(), str_ty);

    let call = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "target"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("expected call");
    };
    let arg_tys = [str_ty, int_ty, str_arr];

    // Fixed arity with fewer params skips excess arguments.
    let fixed = Arguments::of(&ctx, owner, &[str_ty, int_ty], false, args, &arg_tys);
    assert_eq!(fixed.pairs.len(), 2);
    assert_eq!(fixed.pairs[0], (str_ty, str_ty));
    assert_eq!(fixed.pairs[1], (int_ty, int_ty));
    assert_eq!(fixed.positions, vec![0, 1]);
    assert_eq!(fixed.argument_of_pair(0), Some(0));
    assert_eq!(fixed.argument_of_pair(1), Some(1));
    assert_eq!(fixed.argument_of_pair(2), None);
    assert!(fixed.joined.is_empty());
    assert!(fixed.pending.is_empty());

    // Varargs with 3 arguments expands all varargs slots to element type.
    let vararg = Arguments::of(&ctx, owner, &[str_ty, str_arr], true, args, &arg_tys);
    assert_eq!(vararg.pairs.len(), 3);
    assert_eq!(vararg.formals, vec![str_ty, str_ty, str_ty]);
    assert_eq!(vararg.positions, vec![0, 1, 2]);

    // Varargs with 2 args and matching array in last slot binds whole array.
    let single_arr = Arguments::of(
        &ctx,
        owner,
        &[str_ty, str_arr],
        true,
        &args[..2],
        &[str_ty, str_arr],
    );
    assert_eq!(single_arr.formals, vec![str_ty, str_arr]);
    assert_eq!(single_arr.pairs, vec![(str_ty, str_ty), (str_arr, str_arr)]);
}

#[test]
fn arguments_of_nested_call_joins_or_skips_on_error_formal_or_eager_resolution() {
    let (db, sf) = java_db(
        "package p;\n\
         class C {\n\
             void m() {\n\
                 outer(inner());\n\
             }\n\
             <T> T inner() { return null; }\n\
             void outer(Object o) {}\n\
         }",
    );
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let nested_owner = resolve_class(db.db(), "java.util", "List");
    let int_boxed = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let num_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Number"),
        &[],
        Nullability::Unknown,
    );
    let int_prim = prim_ty(db.db(), PrimitiveType::Int);
    let t_nested = placeholder(db.db(), nested_owner, 0);

    let inner_call = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "inner"),
    );
    let nested = make_nested_call(
        inner_call,
        nested_owner,
        vec![vec![]],
        vec![(t_nested, int_boxed)],
        Vec::new(),
        t_nested,
        Vec::new(),
    );
    ctx.nested_calls.insert(inner_call, nested);

    // Non-error reference formal `Number` does NOT trigger eager resolution -> joined.
    let joined_args = Arguments::of(&ctx, owner, &[num_ty], false, &[inner_call], &[int_boxed]);
    assert_eq!(joined_args.joined.len(), 1);
    assert_eq!(joined_args.joined[0].pair, 0);
    assert!(matches!(joined_args.joined[0].kind, JoinedKind::Call(_)));
    assert_eq!(joined_args.pairs, vec![(num_ty, int_boxed)]);

    // Error formal suppresses joining and falls through to standalone pair.
    let err_ty = Type::new_error(db.db());
    let err_args = Arguments::of(&ctx, owner, &[err_ty], false, &[inner_call], &[int_boxed]);
    assert!(err_args.joined.is_empty());
    assert_eq!(err_args.pairs, vec![(err_ty, int_boxed)]);

    // Primitive formal `int` triggers JLS 18.5.2.1 eager resolution -> NOT joined.
    let eager_args = Arguments::of(&ctx, owner, &[int_prim], false, &[inner_call], &[int_boxed]);
    assert!(eager_args.joined.is_empty());
    assert_eq!(eager_args.pairs, vec![(int_prim, int_boxed)]);
}

#[test]
fn arguments_of_explicit_zero_param_and_implicit_lambdas_bare_and_non_bare() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.*;\n\
         class C {\n\
             void m() {\n\
                 take((String s) -> s, () -> \"ok\", x -> x);\n\
             }\n\
             void take(Function<String, String> a, Supplier<String> b, Function<String, String> c) {}\n\
         }",
    );
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let other_owner = resolve_class(db.db(), "java.lang", "Object");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let fn_tid = resolve_class(db.db(), "java.util.function", "Function");
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let fn_str = applied_ty(
        db.db(),
        fn_tid,
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let sup_str = applied1(db.db(), sup_tid, TypeArg::Invariant(str_ty));
    let bare_own = placeholder(db.db(), owner, 0);
    let bare_other = placeholder(db.db(), other_owner, 0);
    let error = Type::new_error(db.db());

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 3);
    for &lam in &lambdas {
        if let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lam] {
            ctx.in_progress.record_expr(body, InferTy::Resolved(str_ty));
        }
    }
    ctx.in_progress.record_expr(
        lambdas[0],
        InferTy::Resolved(crate::common::fn_ty(
            db.db(),
            None,
            &[str_ty],
            str_ty,
            false,
        )),
    );
    ctx.in_progress.record_expr(
        lambdas[1],
        InferTy::Resolved(crate::common::fn_ty(db.db(), None, &[], str_ty, false)),
    );

    // Non-bare formals: explicit and zero-param lambdas join; implicit lambda is pending.
    let non_bare = Arguments::of(
        &ctx,
        owner,
        &[fn_str, sup_str, fn_str],
        false,
        &lambdas,
        &[error, error, error],
    );
    assert_eq!(non_bare.joined.len(), 2);
    assert_eq!(non_bare.joined[0].pair, 0);
    assert!(matches!(non_bare.joined[0].kind, JoinedKind::Lambda(_)));
    assert_eq!(non_bare.joined[1].pair, 1);
    assert!(matches!(non_bare.joined[1].kind, JoinedKind::Lambda(_)));
    assert_eq!(non_bare.pending, vec![(2, lambdas[2])]);
    assert_eq!(
        non_bare.pairs,
        vec![(fn_str, error), (sup_str, error), (fn_str, error)]
    );

    // Bare type parameter of `owner`: explicit and zero-param become `(error, error)` without joining,
    // while implicit becomes pending with `(error, error)`.
    let bare = Arguments::of(
        &ctx,
        owner,
        &[bare_own, bare_own, bare_own],
        false,
        &lambdas,
        &[error, error, error],
    );
    assert!(bare.joined.is_empty());
    assert_eq!(bare.pending, vec![(2, lambdas[2])]);
    assert_eq!(
        bare.pairs,
        vec![(error, error), (error, error), (error, error)]
    );

    // Type parameter of a DIFFERENT owner is NOT bare for `owner`.
    let foreign_param = Arguments::of(
        &ctx,
        owner,
        &[bare_other, bare_other, bare_other],
        false,
        &lambdas,
        &[error, error, error],
    );
    assert_eq!(foreign_param.joined.len(), 2);
    assert_eq!(foreign_param.pending, vec![(2, lambdas[2])]);
    assert_eq!(foreign_param.pairs[2], (bare_other, error));
}

#[test]
fn arguments_of_exact_and_inexact_method_refs_bare_and_non_bare() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.*;\n\
         class Helper {\n\
             static int single(String s) { return 0; }\n\
             static int over(String s) { return 0; }\n\
             static int over(Integer i) { return 1; }\n\
             void m() {\n\
                 use(Helper::single, Helper::over);\n\
             }\n\
             void use(Function<String, Integer> a, Function<String, Integer> b) {}\n\
         }",
    );
    let owner = resolve_class(db.db(), "p", "Helper");
    let m_idx = crate::common::member_index_named(db.db(), owner, "m");
    let mut ctx = context_for(db.db(), sf, 0, m_idx);
    let helper_ty = applied_ty(db.db(), owner, &[], Nullability::NotNull);
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_boxed = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let fn_ty_arg = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.util.function", "Function"),
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_boxed)],
        Nullability::NotNull,
    );
    let bare_own = placeholder(db.db(), owner, 0);
    let error = Type::new_error(db.db());

    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(mrefs.len(), 2);
    for &mr in &mrefs {
        if let Expr::MethodRef {
            receiver: Some(r), ..
        } = ctx.bwsm.body.exprs[mr]
        {
            ctx.in_progress.record_type_name(r, owner);
            ctx.in_progress.record_expr(r, InferTy::Resolved(helper_ty));
        }
    }

    // Exact reference `Helper::single` produces its own function type directly (not pending).
    // Inexact overloaded reference `Helper::over` goes to `pending` with `(formal, error)`.
    let non_bare = Arguments::of(
        &ctx,
        owner,
        &[fn_ty_arg, fn_ty_arg],
        false,
        &mrefs,
        &[error, error],
    );
    assert_eq!(non_bare.pairs.len(), 2);
    assert_eq!(non_bare.pairs[0].0, fn_ty_arg);
    assert!(matches!(
        non_bare.pairs[0].1.kind(db.db()),
        TypeKind::Function { .. }
    ));
    assert_eq!(non_bare.pairs[1], (fn_ty_arg, error));
    assert_eq!(non_bare.pending, vec![(1, mrefs[1])]);

    // Bare formal forces even the exact reference into `pending` with `(error, error)`.
    let bare = Arguments::of(
        &ctx,
        owner,
        &[bare_own, bare_own],
        false,
        &mrefs,
        &[error, error],
    );
    assert_eq!(bare.pending, vec![(0, mrefs[0]), (1, mrefs[1])]);
    assert_eq!(bare.pairs, vec![(error, error), (error, error)]);
}

#[test]
fn arguments_of_splits_conditional_and_switch_expression_leaves() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.*;\n\
         class C {\n\
             void m(boolean flag, int k, String a, String b) {\n\
                 take(\n\
                     flag ? a : b,\n\
                     flag ? (x -> x) : (y -> y),\n\
                     switch (k) { case 1 -> (z -> z); default -> (w -> w); }\n\
                 );\n\
             }\n\
             void take(String s, Function<String, String> f, Function<String, String> g) {}\n\
         }",
    );
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let fn_ty_arg = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.util.function", "Function"),
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let error = Type::new_error(db.db());

    let take_call = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "take"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[take_call] else {
        panic!("expected take call");
    };
    let args = args.clone();
    assert_eq!(args.len(), 3);

    // Record types on the two branch expressions of the reference conditional `flag ? a : b`.
    if let Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
    } = ctx.bwsm.body.exprs[args[0]]
    {
        ctx.in_progress
            .record_expr(then_branch, InferTy::Resolved(str_ty));
        ctx.in_progress
            .record_expr(else_branch, InferTy::Resolved(str_ty));
    }

    let mapped = Arguments::of(
        &ctx,
        owner,
        &[str_ty, fn_ty_arg, fn_ty_arg],
        false,
        &args,
        &[str_ty, error, error],
    );
    // 2 leaves from ref conditional + 2 from poly conditional + 2 from poly switch = 6 pairs.
    assert_eq!(mapped.pairs.len(), 6);
    assert_eq!(mapped.positions, vec![0, 0, 1, 1, 2, 2]);
    assert_eq!(mapped.argument_of_pair(0), Some(0));
    assert_eq!(mapped.argument_of_pair(1), Some(0));
    assert_eq!(mapped.argument_of_pair(2), Some(1));
    assert_eq!(mapped.argument_of_pair(3), Some(1));
    assert_eq!(mapped.argument_of_pair(4), Some(2));
    assert_eq!(mapped.argument_of_pair(5), Some(2));
    assert_eq!(mapped.argument_of_pair(6), None);
    assert_eq!(mapped.pairs[0], (str_ty, str_ty));
    assert_eq!(mapped.pairs[1], (str_ty, str_ty));
    assert_eq!(mapped.pending.len(), 4);
    assert_eq!(mapped.pending[0].0, 2);
    assert_eq!(mapped.pending[1].0, 3);
    assert_eq!(mapped.pending[2].0, 4);
    assert_eq!(mapped.pending[3].0, 5);
}

#[test]
fn standalone_known_checks_errors_postponed_vars_exemptions_and_erroneous_formals() {
    let (db, sf) =
        java_db("package p; class C { void m(String s) { id(s); } void id(String x) {} }");
    let ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let foreign = resolve_class(db.db(), "java.lang", "Object");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let map_tid = resolve_class(db.db(), "java.util", "Map");
    let err_ty = Type::new_error(db.db());
    let own_tp = placeholder(db.db(), owner, 0);
    let foreign_tp = placeholder(db.db(), foreign, 0);
    let arg_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    // Empty arguments are trivially known.
    let empty = Arguments {
        formals: Vec::new(),
        pairs: Vec::new(),
        exprs: Vec::new(),
        positions: Vec::new(),
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(empty.standalone_known(&ctx, owner));

    // Concrete standalone pair -> known.
    let concrete = Arguments {
        formals: vec![str_ty],
        pairs: vec![(str_ty, str_ty)],
        exprs: vec![arg_expr],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(concrete.standalone_known(&ctx, owner));

    // Standalone error arg -> NOT known.
    let unknown_arg = Arguments {
        formals: vec![str_ty],
        pairs: vec![(str_ty, err_ty)],
        exprs: vec![arg_expr],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(!unknown_arg.standalone_known(&ctx, owner));

    // Standalone postponed BuilderReceiver infer var -> NOT known.
    let postponed_var = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let postponed_arg = Arguments {
        formals: vec![str_ty],
        pairs: vec![(str_ty, postponed_var)],
        exprs: vec![arg_expr],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(!postponed_arg.standalone_known(&ctx, owner));

    // Pending pair with Error arg is exempt -> known.
    let pending_ok = Arguments {
        formals: vec![str_ty],
        pairs: vec![(str_ty, err_ty)],
        exprs: vec![arg_expr],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: vec![(0, arg_expr)],
    };
    assert!(pending_ok.standalone_known(&ctx, owner));

    // Joined pair with Error arg is exempt -> known.
    let joined_ok = Arguments {
        formals: vec![str_ty],
        pairs: vec![(str_ty, err_ty)],
        exprs: vec![arg_expr],
        positions: vec![0],
        joined: vec![vlie_inference_context::state::Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(make_nested_call(
                arg_expr,
                owner,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                str_ty,
                Vec::new(),
            ))),
        }],
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(joined_ok.standalone_known(&ctx, owner));

    // Error param in pair (with non-error formal) is exempt -> known.
    let err_param_ok = Arguments {
        formals: vec![own_tp],
        pairs: vec![(err_ty, err_ty)],
        exprs: vec![arg_expr],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(err_param_ok.standalone_known(&ctx, owner));

    // Erroneous formal `Map<T_own, Error>` mentions `owner` -> disqualifies (`false`).
    let formal_with_own_and_err = applied_ty(
        db.db(),
        map_tid,
        &[TypeArg::Invariant(own_tp), TypeArg::Invariant(err_ty)],
        Nullability::NotNull,
    );
    let disqualifying = Arguments {
        formals: vec![formal_with_own_and_err],
        pairs: vec![(formal_with_own_and_err, str_ty)],
        exprs: vec![arg_expr],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(!disqualifying.standalone_known(&ctx, owner));

    // Erroneous formal `Map<T_foreign, Error>` does NOT mention `owner` -> remains judgeable (`true`).
    let formal_with_foreign_and_err = applied_ty(
        db.db(),
        map_tid,
        &[TypeArg::Invariant(foreign_tp), TypeArg::Invariant(err_ty)],
        Nullability::NotNull,
    );
    let unrelated_err = Arguments {
        formals: vec![formal_with_foreign_and_err],
        pairs: vec![(formal_with_foreign_and_err, err_ty)],
        exprs: vec![arg_expr],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(unrelated_err.standalone_known(&ctx, owner));
}
