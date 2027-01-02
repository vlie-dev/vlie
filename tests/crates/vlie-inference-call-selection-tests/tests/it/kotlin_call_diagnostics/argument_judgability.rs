// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`kt_arguments_are_judged`] and [`mentions_function_type`].

use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_diagnostics::{
    kt_arguments_are_judged, mentions_function_type,
};
use vlie_inference_context::state::NestedCall;
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type,
    TypeArg, TypeKind,
};

use crate::common::{StubWalk, array_ty, context_for, fn_ty, prim_ty, resolve_class};

use super::{
    find_call_named, kt_any, kt_db, kt_generic_ty, kt_int, kt_string, kt_unit, record_arg_tys,
};

#[test]
fn arguments_are_judged_true_for_empty_and_concrete_arguments() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin("package p\nfun test(s: String) { f(1, s) }\n");
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (_, args) = find_call_named(&ctx, "f");
    let arg_tys = [
        InferTy::Resolved(kt_int(db.db())),
        InferTy::Resolved(kt_string(db.db(), Nullability::NotNull)),
    ];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    assert!(kt_arguments_are_judged::<StubWalk>(&ctx, &[], &[]));
    assert!(kt_arguments_are_judged::<StubWalk>(&ctx, &args, &arg_tys));
}

#[test]
fn arguments_are_judged_false_for_static_type_name_argument() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Widget\n\
         fun test() { f(Widget) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (_, args) = find_call_named(&ctx, "f");
    let widget = resolve_class(db.db(), "p", "Widget");
    let arg_tys = [InferTy::Resolved(kt_any(db.db(), Nullability::NotNull))];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    ctx.in_progress.record_type_name(args[0], widget);

    assert!(!kt_arguments_are_judged::<StubWalk>(&ctx, &args, &arg_tys));
}

#[test]
fn arguments_are_judged_distinguishes_judgeable_and_unjudgeable_method_refs() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun helper(x: Int): String = \"\"\n\
         fun test() { ok(::helper); bad(::missing) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (_, ok_args) = find_call_named(&ctx, "ok");
    let (_, bad_args) = find_call_named(&ctx, "bad");

    let ref_fn = fn_ty(
        db.db(),
        None,
        &[kt_int(db.db())],
        kt_string(db.db(), Nullability::NotNull),
        false,
    );
    let ok_tys = [InferTy::Resolved(ref_fn)];
    record_arg_tys(&mut ctx, &ok_args, &ok_tys);
    // Direct judgeable MethodRef is exempt from `mentions_function_type`.
    assert!(kt_arguments_are_judged::<StubWalk>(&ctx, &ok_args, &ok_tys));

    // Direct judgeable MethodRef carrying provisional Error type is STILL judgeable.
    let err_tys = [InferTy::Resolved(Type::new_error(db.db()))];
    record_arg_tys(&mut ctx, &ok_args, &err_tys);
    assert!(kt_arguments_are_judged::<StubWalk>(
        &ctx, &ok_args, &err_tys
    ));

    // Unresolved MethodRef is NOT judgeable.
    record_arg_tys(&mut ctx, &bad_args, &ok_tys);
    assert!(!kt_arguments_are_judged::<StubWalk>(
        &ctx, &bad_args, &ok_tys
    ));
}

#[test]
fn arguments_are_judged_false_for_judgeable_method_ref_with_error_receiver() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Box { fun ping(): Int = 0 }\n\
         fun test(b: Box) { f(b::ping) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (_, args) = find_call_named(&ctx, "f");
    let Expr::MethodRef {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[args[0]]
    else {
        panic!("expected bound MethodRef");
    };
    let box_ty = crate::common::applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "Box"),
        &[],
        Nullability::NotNull,
    );
    let ref_ty = fn_ty(db.db(), None, &[], kt_int(db.db()), false);
    let arg_tys = [InferTy::Resolved(ref_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    // Clean receiver -> judgeable.
    ctx.in_progress.record_expr(recv, InferTy::Resolved(box_ty));
    assert!(kt_arguments_are_judged::<StubWalk>(&ctx, &args, &arg_tys));

    // Poisoned receiver -> subtree has error -> NOT judgeable.
    ctx.in_progress
        .record_expr(recv, InferTy::Resolved(Type::new_error(db.db())));
    assert!(!kt_arguments_are_judged::<StubWalk>(&ctx, &args, &arg_tys));
}

#[test]
fn arguments_are_judged_false_for_ordinary_error_but_true_for_nested_call_and_branch() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Owner\n\
         fun test(c: Boolean) { f(plain()); g(if (c) inner() else 1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (_, args_f) = find_call_named(&ctx, "f");
    let (_, args_g) = find_call_named(&ctx, "g");
    let (inner_call, _) = find_call_named(&ctx, "inner");
    let err_ty = Type::new_error(db.db());
    let err_tys = [InferTy::Resolved(err_ty)];
    record_arg_tys(&mut ctx, &args_f, &err_tys);
    record_arg_tys(&mut ctx, &args_g, &err_tys);

    // Ordinary Error-typed argument -> false.
    assert!(!kt_arguments_are_judged::<StubWalk>(
        &ctx, &args_f, &err_tys
    ));

    // Register `args_f[0]` in `ctx.nested_calls` -> exempt from direct and subtree Error check.
    let owner = resolve_class(db.db(), "p", "Owner");
    let make_nested = |call| NestedCall {
        call,
        owner,
        declared_bounds: vec![],
        pairs: vec![],
        joined: vec![],
        ret: kt_int(db.db()),
        throws: vec![],
        exact: vec![],
        recorded: vec![],
        pending: vec![],
    };
    ctx.nested_calls.insert(args_f[0], make_nested(args_f[0]));
    assert!(kt_arguments_are_judged::<StubWalk>(&ctx, &args_f, &err_tys));

    // Branching argument without nested call -> false.
    assert!(!kt_arguments_are_judged::<StubWalk>(
        &ctx, &args_g, &err_tys
    ));

    // Branching argument holding a nested call in one leaf -> true!
    ctx.in_progress
        .record_expr(inner_call, InferTy::Resolved(err_ty));
    ctx.nested_calls.insert(inner_call, make_nested(inner_call));
    assert!(kt_arguments_are_judged::<StubWalk>(&ctx, &args_g, &err_tys));
}

#[test]
fn arguments_are_judged_false_when_nested_call_child_argument_has_error() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Owner\n\
         fun test(x: Int) { outer(inner(x)) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (_, outer_args) = find_call_named(&ctx, "outer");
    let (inner_call, inner_args) = find_call_named(&ctx, "inner");
    let err_ty = Type::new_error(db.db());
    let owner = resolve_class(db.db(), "p", "Owner");

    ctx.in_progress
        .record_expr(inner_call, InferTy::Resolved(err_ty));
    ctx.in_progress
        .record_expr(inner_args[0], InferTy::Resolved(err_ty));
    ctx.nested_calls.insert(
        inner_call,
        NestedCall {
            call: inner_call,
            owner,
            declared_bounds: vec![],
            pairs: vec![],
            joined: vec![],
            ret: kt_int(db.db()),
            throws: vec![],
            exact: vec![],
            recorded: vec![],
            pending: vec![],
        },
    );

    assert!(!kt_arguments_are_judged::<StubWalk>(
        &ctx,
        &outer_args,
        &[InferTy::Resolved(err_ty)],
    ));
}

#[test]
fn arguments_are_judged_false_for_lambda_and_compound_function_types() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin("package p\nfun test(x: Any) { f(x) }\n");
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (_, args) = find_call_named(&ctx, "f");
    let fn_t = fn_ty(db.db(), None, &[], kt_unit(db.db()), false);
    let list_of_fn = kt_generic_ty(
        db.db(),
        "kotlin.collections",
        "List",
        &[TypeArg::Invariant(fn_t)],
        Nullability::NotNull,
    );

    let direct_fn = [InferTy::Resolved(fn_t)];
    record_arg_tys(&mut ctx, &args, &direct_fn);
    assert!(!kt_arguments_are_judged::<StubWalk>(
        &ctx, &args, &direct_fn
    ));

    let compound_fn = [InferTy::Resolved(list_of_fn)];
    record_arg_tys(&mut ctx, &args, &compound_fn);
    assert!(!kt_arguments_are_judged::<StubWalk>(
        &ctx,
        &args,
        &compound_fn
    ));
}

#[test]
fn arguments_are_judged_detects_error_in_subtree_and_inferred_val_initializer() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(a: Any) {\n\
             val inferred = bad()\n\
             val chained = inferred\n\
             val explicit: String = bad()\n\
             var mutable = bad()\n\
             f(a.prop)\n\
             g(inferred)\n\
             h(chained)\n\
             k(explicit)\n\
             m(mutable)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let err_ty = Type::new_error(db.db());
    let str_ty = kt_string(db.db(), Nullability::NotNull);

    // Mark every `bad()` call as Error.
    for (bad_call, _) in super::find_calls_named(&ctx, "bad") {
        ctx.in_progress
            .record_expr(bad_call, InferTy::Resolved(err_ty));
    }

    // 1. Subtree error inside `a.prop`: receiver `a` is Error, whole `a.prop` is String.
    let (_, args_f) = find_call_named(&ctx, "f");
    let Expr::FieldAccess { receiver: recv, .. } = ctx.bwsm.body.exprs[args_f[0]] else {
        panic!("expected FieldAccess");
    };
    ctx.in_progress.record_expr(recv, InferTy::Resolved(err_ty));
    ctx.in_progress
        .record_expr(args_f[0], InferTy::Resolved(str_ty));
    assert!(!kt_arguments_are_judged::<StubWalk>(
        &ctx,
        &args_f,
        &[InferTy::Resolved(str_ty)],
    ));

    // 2. Inferred immutable `val inferred = bad()` -> follows initializer -> false.
    let (_, args_g) = find_call_named(&ctx, "g");
    ctx.in_progress
        .record_expr(args_g[0], InferTy::Resolved(str_ty));
    assert!(!kt_arguments_are_judged::<StubWalk>(
        &ctx,
        &args_g,
        &[InferTy::Resolved(str_ty)],
    ));

    // 3. Transitive inferred immutable chain `val chained = inferred` -> false.
    let (_, args_h) = find_call_named(&ctx, "h");
    ctx.in_progress
        .record_expr(args_h[0], InferTy::Resolved(str_ty));
    // Record non-error on every read of `inferred` (including in `val chained = inferred`).
    let inferred_refs: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, _)| {
            ctx.resolve_local(id)
                .filter(|&b| ctx.bwsm.body.bindings[b].name.as_str() == "inferred")
                .map(|_| id)
        })
        .collect();
    assert!(!inferred_refs.is_empty());
    for id in inferred_refs {
        ctx.in_progress.record_expr(id, InferTy::Resolved(str_ty));
    }
    assert!(!kt_arguments_are_judged::<StubWalk>(
        &ctx,
        &args_h,
        &[InferTy::Resolved(str_ty)],
    ));

    // 4. Explicitly typed `val explicit: String = bad()` -> does NOT follow initializer -> true.
    let (_, args_k) = find_call_named(&ctx, "k");
    ctx.in_progress
        .record_expr(args_k[0], InferTy::Resolved(str_ty));
    assert!(kt_arguments_are_judged::<StubWalk>(
        &ctx,
        &args_k,
        &[InferTy::Resolved(str_ty)],
    ));

    // 5. Mutable `var mutable = bad()` -> does NOT follow initializer -> true.
    let (_, args_m) = find_call_named(&ctx, "m");
    ctx.in_progress
        .record_expr(args_m[0], InferTy::Resolved(str_ty));
    assert!(kt_arguments_are_judged::<StubWalk>(
        &ctx,
        &args_m,
        &[InferTy::Resolved(str_ty)],
    ));
}

#[test]
fn mentions_function_type_covers_all_type_kinds_and_depth_limit() {
    let mut db = kt_db();
    db.add_kotlin("package p\nclass Outer<T> { inner class Inner<U> }\n");
    db.seal_workspace();
    let db = db.db();

    let int_ty = kt_int(db);
    let str_ty = kt_string(db, Nullability::NotNull);
    let unit_ty = kt_unit(db);
    let plain_fn = fn_ty(db, None, &[int_ty], str_ty, false);
    let recv_fn = fn_ty(db, Some(str_ty), &[], unit_ty, false);
    let suspend_fn = fn_ty(db, None, &[], unit_ty, true);

    // Direct Function variants.
    assert!(mentions_function_type::<StubWalk>(db, plain_fn));
    assert!(mentions_function_type::<StubWalk>(db, recv_fn));
    assert!(mentions_function_type::<StubWalk>(db, suspend_fn));

    // Applied with Invariant, Covariant, Contravariant, Star, and outer.
    let list_tid = resolve_class(db, "kotlin.collections", "List");
    let inv_fn = Type::new(
        db,
        TypeKind::Applied {
            base: list_tid,
            args: vec![TypeArg::Invariant(plain_fn)].into(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let cov_fn = Type::new(
        db,
        TypeKind::Applied {
            base: list_tid,
            args: vec![TypeArg::Covariant(plain_fn)].into(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let contra_fn = Type::new(
        db,
        TypeKind::Applied {
            base: list_tid,
            args: vec![TypeArg::Contravariant(plain_fn)].into(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let star_only = Type::new(
        db,
        TypeKind::Applied {
            base: list_tid,
            args: vec![TypeArg::Star].into(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let outer_tid = resolve_class(db, "p", "Outer");
    let outer_with_fn = Type::new(
        db,
        TypeKind::Applied {
            base: outer_tid,
            args: vec![TypeArg::Invariant(plain_fn)].into(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let inner_with_fn_outer = Type::new(
        db,
        TypeKind::Applied {
            base: list_tid,
            args: vec![TypeArg::Invariant(int_ty)].into(),
            outer: Some(outer_with_fn),
        },
        Nullability::NotNull,
    );

    assert!(mentions_function_type::<StubWalk>(db, inv_fn));
    assert!(mentions_function_type::<StubWalk>(db, cov_fn));
    assert!(mentions_function_type::<StubWalk>(db, contra_fn));
    assert!(!mentions_function_type::<StubWalk>(db, star_only));
    assert!(mentions_function_type::<StubWalk>(db, inner_with_fn_outer));

    // Array.
    assert!(mentions_function_type::<StubWalk>(
        db,
        array_ty(db, plain_fn)
    ));
    assert!(mentions_function_type::<StubWalk>(
        db,
        array_ty(db, array_ty(db, plain_fn))
    ));
    assert!(!mentions_function_type::<StubWalk>(
        db,
        array_ty(db, int_ty)
    ));

    // Flexible (lower, upper, neither).
    let flex_lower = Type::new(
        db,
        TypeKind::Flexible {
            lower: plain_fn,
            upper: str_ty,
        },
        Nullability::NotNull,
    );
    let flex_upper = Type::new(
        db,
        TypeKind::Flexible {
            lower: str_ty,
            upper: plain_fn,
        },
        Nullability::NotNull,
    );
    let flex_none = Type::new(
        db,
        TypeKind::Flexible {
            lower: int_ty,
            upper: str_ty,
        },
        Nullability::NotNull,
    );
    assert!(mentions_function_type::<StubWalk>(db, flex_lower));
    assert!(mentions_function_type::<StubWalk>(db, flex_upper));
    assert!(!mentions_function_type::<StubWalk>(db, flex_none));

    // Intersection (with and without function).
    let inter_with = Type::new(
        db,
        TypeKind::Intersection(vec![int_ty, plain_fn].into()),
        Nullability::NotNull,
    );
    let inter_none = Type::new(
        db,
        TypeKind::Intersection(vec![int_ty, str_ty].into()),
        Nullability::NotNull,
    );
    assert!(mentions_function_type::<StubWalk>(db, inter_with));
    assert!(!mentions_function_type::<StubWalk>(db, inter_none));

    // Non-function leaf kinds.
    let leaves = [
        prim_ty(db, PrimitiveType::Int),
        Type::new(db, TypeKind::Unit, Nullability::NotNull),
        Type::new_error(db),
        Type::new(db, TypeKind::Never, Nullability::NotNull),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: outer_tid,
                index: 0,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(1),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(42),
                unsigned: false,
            }),
            Nullability::NotNull,
        ),
    ];
    for leaf in leaves {
        assert!(!mentions_function_type::<StubWalk>(db, leaf));
    }

    // Depth bound: 31 arrays around Function -> true; 32 arrays around Function -> false.
    let mut depth_31 = plain_fn;
    for _ in 0..31 {
        depth_31 = array_ty(db, depth_31);
    }
    assert!(mentions_function_type::<StubWalk>(db, depth_31));

    let depth_32 = array_ty(db, depth_31);
    assert!(!mentions_function_type::<StubWalk>(db, depth_32));
}
