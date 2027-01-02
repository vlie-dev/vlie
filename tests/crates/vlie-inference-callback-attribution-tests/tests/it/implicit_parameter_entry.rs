// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_callback_attribution::implicit_parameter_entry`]
//! and [`vlie_inference_callback_attribution::method_reference_attribution::bind_lambda_implicit_scope`].

use std::sync::Arc;

use vlie_hir_queries::{
    Expr, ExprId, ImplicitParam, ParameterlessLambda, file_functions, function_body,
};
use vlie_inference_callback_attribution::implicit_parameter_entry::{
    gives_no_target, is_no_target,
};
use vlie_inference_callback_attribution::method_reference_attribution::bind_lambda_implicit_scope;
use vlie_inference_context::context::{CallbackInputs, Expected, InferenceContext};
use vlie_inference_receiver_lookup::implicit_parameter_types::MAX_NO_TARGET_DEPTH;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferTy, InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType,
    Type, TypeArg, TypeKind,
};

use crate::common;

fn kotlin_setup(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    common::add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, sf)
}

fn kotlin_and_java_setup(java_src: &str, kt_src: &str) -> (TestDb, SourceFile, SourceFile) {
    let mut db = TestDb::new();
    common::add_java_lang_stubs(&mut db);
    common::add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java(java_src);
    let (kt_sf, _) = db.add_kotlin(kt_src);
    db.seal_workspace();
    (db, java_sf, kt_sf)
}

fn class_ty<'db>(db: &'db dyn Db, pkg: &str, name: &str, args: &[TypeArg<'db>]) -> Type<'db> {
    let tid = common::resolve_class(db, pkg, name);
    common::applied_ty(db, tid, args, Nullability::NotNull)
}

fn lambda_body<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> ExprId<'db> {
    match ctx.bwsm.body.exprs[lambda] {
        Expr::Lambda { body, .. } => body,
        _ => panic!("expected Expr::Lambda"),
    }
}

fn lambda_scope<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
) -> vlie_hir_queries::ScopeIdx<'db> {
    ctx.bwsm
        .scopes
        .expr_scopes
        .get(&body)
        .and_then(|&scope| ctx.bwsm.scopes.lambda_scopes(scope).next())
        .expect("expected lambda scope for body")
}

fn bind_no_recv<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    taken: Option<&[Type<'db>]>,
) -> Option<Type<'db>> {
    let body = lambda_body(ctx, lambda);
    bind_lambda_implicit_scope(ctx, lambda, body, None, taken)
}

#[test]
fn is_no_target_primitives_arrays_and_unit() {
    let (db, sf) = kotlin_setup("package test\nfun anchor() {}\n");
    let ctx = common::context_for(db.db(), sf, 0, 0);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let fn_ty = common::fn_ty(ctx.db, None, &[str_ty], str_ty, false);

    for prim in [
        PrimitiveType::Boolean,
        PrimitiveType::Byte,
        PrimitiveType::Short,
        PrimitiveType::Int,
        PrimitiveType::Long,
        PrimitiveType::Char,
        PrimitiveType::Float,
        PrimitiveType::Double,
    ] {
        assert!(is_no_target(&ctx, common::prim_ty(ctx.db, prim)));
    }
    assert!(is_no_target(&ctx, Type::new_unit(ctx.db)));
    assert!(is_no_target(
        &ctx,
        common::array_ty(ctx.db, common::prim_ty(ctx.db, PrimitiveType::Int))
    ));
    assert!(is_no_target(&ctx, common::array_ty(ctx.db, str_ty)));
    assert!(is_no_target(&ctx, common::array_ty(ctx.db, fn_ty)));
}

#[test]
fn is_no_target_applied_classes_interfaces_and_java_vs_kotlin_rules() {
    let (db, java_sf, kt_sf) = kotlin_and_java_setup(
        "package jtest;\n\
         public class JHost { void anchor() {} }\n\
         public sealed interface SealedSam permits SealedImpl { void run(); }\n\
         public final class SealedImpl implements SealedSam { public void run() {} }\n",
        "package ktest\n\
         fun anchor() {}\n\
         class UserClass\n\
         enum class Color { RED }\n\
         object Singleton\n\
         interface Marker\n\
         interface TwoAbstracts { fun a(); fun b() }\n\
         interface PlainSingle { fun go(x: Int): Int }\n\
         fun interface FunSam { fun go(x: Int): Int }\n",
    );
    let kctx = common::context_for(db.db(), kt_sf, 0, 0);
    let jctx = common::context_for(db.db(), java_sf, 0, 0);

    for (pkg, name) in [
        ("kotlin", "Any"),
        ("kotlin", "String"),
        ("kotlin", "Int"),
        ("kotlin", "Unit"),
        ("ktest", "UserClass"),
        ("ktest", "Color"),
        ("ktest", "Singleton"),
        ("ktest", "Marker"),
        ("ktest", "TwoAbstracts"),
    ] {
        assert!(
            is_no_target(&kctx, class_ty(kctx.db, pkg, name, &[])),
            "{pkg}.{name}"
        );
    }

    assert!(!is_no_target(
        &kctx,
        class_ty(kctx.db, "ktest", "FunSam", &[])
    ));

    let kt_int = class_ty(kctx.db, "kotlin", "Int", &[]);
    let kt_str = class_ty(kctx.db, "kotlin", "String", &[]);
    let fn1 = class_ty(
        kctx.db,
        "kotlin",
        "Function1",
        &[TypeArg::Invariant(kt_int), TypeArg::Invariant(kt_str)],
    );
    assert!(!is_no_target(&kctx, fn1));

    let runnable = class_ty(kctx.db, "java.lang", "Runnable", &[]);
    assert!(!is_no_target(&kctx, runnable));
    assert!(!is_no_target(&jctx, runnable));

    let plain_single = class_ty(kctx.db, "ktest", "PlainSingle", &[]);
    assert!(is_no_target(&kctx, plain_single));
    assert!(!is_no_target(&jctx, plain_single));

    let sealed_sam = class_ty(jctx.db, "jtest", "SealedSam", &[]);
    assert!(is_no_target(&jctx, sealed_sam));

    let unresolved = common::applied_ty(
        kctx.db,
        TypeId::new(
            kctx.db,
            DeclOrigin::Error,
            FqName::from_segments("ktest", &["Missing"]),
        ),
        &[],
        Nullability::NotNull,
    );
    assert!(!is_no_target(&kctx, unresolved));
}

#[test]
fn is_no_target_non_target_leaf_type_kinds_return_false() {
    let (db, sf) = kotlin_setup("package test\nfun anchor() {}\nclass Box<T>\n");
    let ctx = common::context_for(db.db(), sf, 0, 0);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let box_tid = common::resolve_class(ctx.db, "test", "Box");

    let captured = Type::new(
        ctx.db,
        TypeKind::Captured {
            owner: box_tid,
            index: 0,
            upper: str_ty,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );

    let candidates = [
        common::fn_ty(ctx.db, None, &[], str_ty, false),
        common::fn_ty(ctx.db, Some(str_ty), &[int_ty], str_ty, true),
        Type::new_error(ctx.db),
        Type::new_never(ctx.db, Nullability::NotNull),
        Type::null_type(ctx.db),
        Type::new(
            ctx.db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(42),
                unsigned: false,
            }),
            Nullability::NotNull,
        ),
        captured,
    ];
    for ty in candidates {
        assert!(!is_no_target(&ctx, ty));
    }
}

#[test]
fn is_no_target_flexible_types_inspect_lower_bound_only() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun anchor() {}\n\
         fun interface FunSam { fun run(x: Int): Int }\n",
    );
    let ctx = common::context_for(db.db(), sf, 0, 0);
    let int_ty = common::prim_ty(ctx.db, PrimitiveType::Int);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let any_null = common::applied_ty(
        ctx.db,
        common::resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::Nullable,
    );
    let fn_ty = common::fn_ty(ctx.db, None, &[str_ty], str_ty, false);
    let fun_sam = class_ty(ctx.db, "test", "FunSam", &[]);
    let flex = |lower, upper| {
        Type::new(
            ctx.db,
            TypeKind::Flexible { lower, upper },
            Nullability::NotNull,
        )
    };

    assert!(is_no_target(&ctx, flex(int_ty, fn_ty)));
    assert!(!is_no_target(&ctx, flex(fn_ty, int_ty)));
    assert!(is_no_target(&ctx, flex(str_ty, any_null)));
    assert!(!is_no_target(&ctx, flex(fun_sam, any_null)));
    assert!(!is_no_target(&ctx, flex(Type::new_error(ctx.db), str_ty)));
}

#[test]
fn is_no_target_intersection_types() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun anchor() {}\n\
         interface PlainA\n\
         interface PlainB\n\
         interface PlainC\n\
         fun interface FunSam { fun run(x: Int): Int }\n",
    );
    let ctx = common::context_for(db.db(), sf, 0, 0);
    let a = class_ty(ctx.db, "test", "PlainA", &[]);
    let b = class_ty(ctx.db, "test", "PlainB", &[]);
    let c = class_ty(ctx.db, "test", "PlainC", &[]);
    let sam = class_ty(ctx.db, "test", "FunSam", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let fn_ty = common::fn_ty(ctx.db, None, &[str_ty], str_ty, false);
    let inter = |parts: &[_]| {
        Type::new(
            ctx.db,
            TypeKind::Intersection(parts.into()),
            Nullability::NotNull,
        )
    };

    let all_plain = inter(&[a, b]);
    assert!(!is_no_target(&ctx, inter(&[])));
    assert!(is_no_target(&ctx, all_plain));
    assert!(is_no_target(&ctx, inter(&[str_ty, a])));
    assert!(!is_no_target(&ctx, inter(&[a, sam])));
    assert!(!is_no_target(&ctx, inter(&[a, fn_ty])));
    assert!(!is_no_target(&ctx, inter(&[a, Type::new_error(ctx.db)])));
    assert!(is_no_target(&ctx, inter(&[all_plain, c])));
}

#[test]
fn is_no_target_recursion_depth_bound_exact_boundary() {
    let (db, sf) = kotlin_setup("package test\nfun anchor() {}\n");
    let ctx = common::context_for(db.db(), sf, 0, 0);
    let leaf = common::prim_ty(ctx.db, PrimitiveType::Int);

    let mut flex_within = leaf;
    for _ in 0..(MAX_NO_TARGET_DEPTH - 1) {
        flex_within = Type::new(
            ctx.db,
            TypeKind::Flexible {
                lower: flex_within,
                upper: leaf,
            },
            Nullability::NotNull,
        );
    }
    assert!(is_no_target(&ctx, flex_within));
    let flex_at_limit = Type::new(
        ctx.db,
        TypeKind::Flexible {
            lower: flex_within,
            upper: leaf,
        },
        Nullability::NotNull,
    );
    assert!(!is_no_target(&ctx, flex_at_limit));

    let mut inter_within = leaf;
    for _ in 0..(MAX_NO_TARGET_DEPTH - 1) {
        inter_within = Type::new(
            ctx.db,
            TypeKind::Intersection(Box::new([inter_within])),
            Nullability::NotNull,
        );
    }
    assert!(is_no_target(&ctx, inter_within));
    let inter_at_limit = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([inter_within])),
        Nullability::NotNull,
    );
    assert!(!is_no_target(&ctx, inter_at_limit));
}

#[test]
fn is_no_target_type_parameter_bounds_unbounded_multi_error_chained_and_cyclic() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun <MUnbounded, MFun : FunSam> genericFn() {}\n\
         interface PlainA\n\
         interface PlainB\n\
         fun interface FunSam { fun run(x: Int): Int }\n\
         class Unbounded<T>\n\
         class BoundPlain<T : PlainA>\n\
         class BoundStr<T : String>\n\
         class BoundFun<T : FunSam>\n\
         class BoundFnType<T : (Int) -> String>\n\
         class MultiPlain<T> where T : PlainA, T : PlainB\n\
         class MultiMixed<T> where T : PlainA, T : FunSam\n\
         class BoundError<T : MissingType>\n\
         class ChainPlain<A : String, B : A>\n\
         class ChainFun<A : FunSam, B : A>\n\
         class Cycle<A : B, B : A>\n",
    );
    let ctx = common::context_for(db.db(), sf, 0, 0);
    let tp = |owner, index: u16| {
        Type::new(
            ctx.db,
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    };

    assert!(is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "Unbounded"), 0)
    ));
    assert!(is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "BoundPlain"), 0)
    ));
    assert!(is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "BoundStr"), 0)
    ));
    assert!(!is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "BoundFun"), 0)
    ));
    assert!(!is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "BoundFnType"), 0)
    ));
    assert!(is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "MultiPlain"), 0)
    ));
    assert!(!is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "MultiMixed"), 0)
    ));
    assert!(!is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "BoundError"), 0)
    ));
    assert!(is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "ChainPlain"), 1)
    ));
    assert!(!is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "ChainFun"), 1)
    ));

    let cycle = common::resolve_class(ctx.db, "test", "Cycle");
    assert!(!is_no_target(&ctx, tp(cycle, 0)));
    assert!(!is_no_target(&ctx, tp(cycle, 1)));

    assert!(!is_no_target(
        &ctx,
        tp(common::resolve_class(ctx.db, "test", "Unbounded"), 99)
    ));
    let missing_owner = TypeId::new(
        ctx.db,
        DeclOrigin::Error,
        FqName::from_segments("test", &["Ghost"]),
    );
    assert!(!is_no_target(&ctx, tp(missing_owner, 0)));

    let fn_owner = vlie_inference_context::utils::declaring_method_type_param_owner(&ctx)
        .expect("method type param owner");
    assert!(is_no_target(&ctx, tp(fn_owner, 0)));
    assert!(!is_no_target(&ctx, tp(fn_owner, 1)));
}

#[test]
fn is_no_target_infer_var_open_vs_closed_and_flavour() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             run { 1 }\n\
         }\n\
         fun <R> run(block: () -> R): R = block()\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let call = common::find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let var_id = ctx.pcla.variable(call, 0);

    let builder_var = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: var_id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let invocation_var = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: var_id,
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let foreign_builder_var = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId::new(0x00FF_FF00),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );

    assert!(!is_no_target(&ctx, builder_var));
    assert!(!is_no_target(&ctx, invocation_var));
    assert!(!is_no_target(&ctx, foreign_builder_var));

    ctx.open_calls.insert(call);
    assert!(is_no_target(&ctx, builder_var));
    assert!(!is_no_target(&ctx, invocation_var));
    assert!(!is_no_target(&ctx, foreign_builder_var));

    ctx.open_calls.remove(&call);
    assert!(!is_no_target(&ctx, builder_var));
}

#[test]
fn gives_no_target_covers_every_expected_variant_and_stack_transitions() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             run { 1 }\n\
         }\n\
         fun <R> run(block: () -> R): R = block()\n\
         fun interface FunSam { fun f(x: Int): Int }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let call = common::find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let fn_ty = common::fn_ty(ctx.db, None, &[str_ty], str_ty, false);
    let fun_sam = class_ty(ctx.db, "test", "FunSam", &[]);
    let builder_var = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: ctx.pcla.variable(call, 0),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );

    assert!(gives_no_target(&ctx));

    ctx.push_expected(Expected::Nothing);
    assert!(gives_no_target(&ctx));

    let v = ctx.table.fresh_var();
    ctx.push_expected(Expected::Inferred(v.clone()));
    assert!(gives_no_target(&ctx));

    ctx.push_expected(Expected::Inferred(InferTy::Resolved(fn_ty)));
    assert!(gives_no_target(&ctx));

    ctx.push_expected(Expected::Unknown);
    assert!(!gives_no_target(&ctx));

    ctx.push_expected(Expected::CallbackInputs(Arc::new(CallbackInputs {
        receiver: None,
        params: Box::new([str_ty]),
        suspend: false,
    })));
    assert!(!gives_no_target(&ctx));

    ctx.push_expected(Expected::Type(v));
    assert!(!gives_no_target(&ctx));

    ctx.push_expected(Expected::Type(InferTy::IntLiteral));
    assert!(!gives_no_target(&ctx));

    ctx.push_expected(Expected::Type(InferTy::Resolved(str_ty)));
    assert!(gives_no_target(&ctx));

    ctx.push_expected(Expected::Type(InferTy::Resolved(fn_ty)));
    assert!(!gives_no_target(&ctx));

    ctx.push_expected(Expected::Type(InferTy::Resolved(fun_sam)));
    assert!(!gives_no_target(&ctx));

    ctx.push_expected(Expected::Type(InferTy::Resolved(builder_var)));
    assert!(!gives_no_target(&ctx));
    ctx.open_calls.insert(call);
    assert!(gives_no_target(&ctx));
    ctx.open_calls.remove(&call);
    assert!(!gives_no_target(&ctx));

    ctx.pop_expected();
    ctx.pop_expected();
    ctx.pop_expected();
    assert!(gives_no_target(&ctx));
}

#[test]
fn bind_lambda_implicit_scope_single_zero_and_multi_taken_params() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val a = { it }\n\
             val b = { it }\n\
             val c = { it }\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambdas = common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 3);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);

    assert_eq!(
        bind_no_recv(&mut ctx, lambdas[0], Some(&[str_ty])),
        Some(str_ty)
    );
    let it0 = ctx.implicit_its[&lambdas[0]].expect("single param binds it");
    assert_eq!(it0.lambda, ParameterlessLambda::Own(lambdas[0]));
    assert_eq!(it0.ty, Some(str_ty));

    assert_eq!(bind_no_recv(&mut ctx, lambdas[1], Some(&[])), None);
    assert!(ctx.implicit_its[&lambdas[1]].is_none());

    assert_eq!(
        bind_no_recv(&mut ctx, lambdas[2], Some(&[int_ty, str_ty])),
        None
    );
    assert!(ctx.implicit_its[&lambdas[2]].is_none());
}

#[test]
fn bind_lambda_implicit_scope_none_taken_follows_gives_no_target() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val a = { it }\n\
             val b = { it }\n\
             val c = { it }\n\
             val d = { it }\n\
             val e = { it }\n\
         }\n\
         fun interface FunSam { fun run(x: Int): Int }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambdas = common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 5);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let fun_sam = class_ty(ctx.db, "test", "FunSam", &[]);

    ctx.push_expected(Expected::Nothing);
    assert_eq!(bind_no_recv(&mut ctx, lambdas[0], None), None);
    assert!(ctx.implicit_its[&lambdas[0]].is_none());

    ctx.push_expected(Expected::Type(InferTy::Resolved(str_ty)));
    assert_eq!(bind_no_recv(&mut ctx, lambdas[1], None), None);
    assert!(ctx.implicit_its[&lambdas[1]].is_none());

    ctx.push_expected(Expected::Unknown);
    assert_eq!(bind_no_recv(&mut ctx, lambdas[2], None), None);
    let it2 = ctx.implicit_its[&lambdas[2]].expect("unknown target binds unknown it");
    assert_eq!(it2.lambda, ParameterlessLambda::Own(lambdas[2]));
    assert_eq!(it2.ty, None);

    let v = ctx.table.fresh_var();
    ctx.push_expected(Expected::Type(v));
    assert_eq!(bind_no_recv(&mut ctx, lambdas[3], None), None);
    let it3 = ctx.implicit_its[&lambdas[3]].expect("infer var target binds unknown it");
    assert_eq!(it3.lambda, ParameterlessLambda::Own(lambdas[3]));
    assert_eq!(it3.ty, None);

    ctx.push_expected(Expected::Type(InferTy::Resolved(fun_sam)));
    assert_eq!(bind_no_recv(&mut ctx, lambdas[4], None), None);
    let it4 = ctx.implicit_its[&lambdas[4]].expect("functional target binds unknown it");
    assert_eq!(it4.lambda, ParameterlessLambda::Own(lambdas[4]));
    assert_eq!(it4.ty, None);
}

#[test]
fn bind_lambda_implicit_scope_skips_explicit_params_arrow_anonymous_fun_and_java() {
    let (db, java_sf, kt_sf) = kotlin_and_java_setup(
        "package jtest;\n\
         public class Host {\n\
             void m() { Object o = (String s) -> s; }\n\
         }\n",
        "package ktest\n\
         fun target() {\n\
             val a = { x -> x }\n\
             val b = { -> 1 }\n\
             val c = fun(x: Int): Int { return x }\n\
         }\n",
    );
    let mut kctx = common::context_for(db.db(), kt_sf, 0, 0);
    let k_lambdas = common::find_all_exprs_sorted(&kctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(k_lambdas.len(), 3);
    let int_ty = class_ty(kctx.db, "kotlin", "Int", &[]);

    for lambda in k_lambdas {
        assert_eq!(bind_no_recv(&mut kctx, lambda, Some(&[int_ty])), None);
        assert!(!kctx.implicit_its.contains_key(&lambda));
    }

    let mut jctx = common::context_for(db.db(), java_sf, 0, 0);
    let j_lambda = common::find_expr(&jctx, |e| matches!(e, Expr::Lambda { .. }));
    let j_str = class_ty(jctx.db, "java.lang", "String", &[]);
    assert_eq!(bind_no_recv(&mut jctx, j_lambda, Some(&[j_str])), None);
    assert!(!jctx.implicit_its.contains_key(&j_lambda));
}

#[test]
fn bind_lambda_implicit_scope_nested_lambdas_inherit_or_shadow_outer_it() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val a = { { { it } } }\n\
             val b = { { x -> { it } } }\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambdas = common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 6);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);

    let (outer, mid, inner) = (lambdas[0], lambdas[1], lambdas[2]);
    assert_eq!(bind_no_recv(&mut ctx, outer, Some(&[str_ty])), Some(str_ty));
    assert_eq!(bind_no_recv(&mut ctx, mid, Some(&[])), None);
    let mid_it = ctx.implicit_its[&mid].expect("mid inherits outer");
    assert_eq!(mid_it.lambda, ParameterlessLambda::Own(outer));
    assert_eq!(mid_it.ty, Some(str_ty));

    assert_eq!(
        bind_no_recv(&mut ctx, inner, Some(&[int_ty, bool_ty])),
        None
    );
    let inner_it = ctx.implicit_its[&inner].expect("inner inherits outer through mid");
    assert_eq!(inner_it.lambda, ParameterlessLambda::Own(outer));
    assert_eq!(inner_it.ty, Some(str_ty));

    ctx.push_expected(Expected::Nothing);
    assert_eq!(bind_no_recv(&mut ctx, inner, None), None);
    let inner_no_target = ctx.implicit_its[&inner].expect("no-target inherits outer");
    assert_eq!(inner_no_target.lambda, ParameterlessLambda::Own(outer));
    assert_eq!(inner_no_target.ty, Some(str_ty));

    ctx.push_expected(Expected::Unknown);
    assert_eq!(bind_no_recv(&mut ctx, inner, None), None);
    let inner_unknown = ctx.implicit_its[&inner].expect("unknown shadows outer");
    assert_eq!(inner_unknown.lambda, ParameterlessLambda::Own(inner));
    assert_eq!(inner_unknown.ty, None);

    assert_eq!(bind_no_recv(&mut ctx, inner, Some(&[int_ty])), Some(int_ty));
    let inner_own = ctx.implicit_its[&inner].expect("single param shadows outer");
    assert_eq!(inner_own.lambda, ParameterlessLambda::Own(inner));
    assert_eq!(inner_own.ty, Some(int_ty));

    assert_eq!(bind_no_recv(&mut ctx, outer, None), None);
    assert_eq!(bind_no_recv(&mut ctx, mid, Some(&[])), None);
    let inherited_unknown = ctx.implicit_its[&mid].expect("inherits unknown outer");
    assert_eq!(inherited_unknown.lambda, ParameterlessLambda::Own(outer));
    assert_eq!(inherited_unknown.ty, None);

    assert_eq!(bind_no_recv(&mut ctx, outer, Some(&[])), None);
    assert_eq!(bind_no_recv(&mut ctx, mid, Some(&[])), None);
    assert!(ctx.implicit_its[&mid].is_none());

    let (outer2, mid_explicit, inner2) = (lambdas[3], lambdas[4], lambdas[5]);
    assert_eq!(
        bind_no_recv(&mut ctx, outer2, Some(&[str_ty])),
        Some(str_ty)
    );
    assert_eq!(bind_no_recv(&mut ctx, mid_explicit, Some(&[int_ty])), None);
    assert!(!ctx.implicit_its.contains_key(&mid_explicit));
    assert_eq!(bind_no_recv(&mut ctx, inner2, Some(&[])), None);
    let inner2_it = ctx.implicit_its[&inner2].expect("skips explicit-param middle lambda");
    assert_eq!(inner2_it.lambda, ParameterlessLambda::Own(outer2));
    assert_eq!(inner2_it.ty, Some(str_ty));
}

#[test]
fn bind_lambda_implicit_scope_enclosing_class_lambda_inherits_enclosing_it() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val outer = {\n\
                 class Local {\n\
                     fun method() {\n\
                         val inner = { it }\n\
                     }\n\
                 }\n\
             }\n\
         }\n",
    );
    let funcs = file_functions(db.db(), sf);
    let inner_method = funcs
        .into_iter()
        .find(|f| f.inner_method_index(db.db()).is_some())
        .expect("local class method FunctionLoc");
    let bwsm = function_body(db.db(), inner_method);
    let fim = file_import_map(db.db(), sf);
    let mut ctx = InferenceContext::new(db.db(), inner_method, bwsm, fim);
    let inner_lambda = common::find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(
        ctx.kotlin_sites().parameterless_lambda_around(inner_lambda),
        Some(ParameterlessLambda::Enclosing)
    );

    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    ctx.enclosing_it = ImplicitParam::Typed(str_ty);
    assert_eq!(bind_no_recv(&mut ctx, inner_lambda, Some(&[])), None);
    let typed = ctx.implicit_its[&inner_lambda].expect("enclosing typed it");
    assert_eq!(typed.lambda, ParameterlessLambda::Enclosing);
    assert_eq!(typed.ty, Some(str_ty));

    ctx.enclosing_it = ImplicitParam::Unknown;
    assert_eq!(bind_no_recv(&mut ctx, inner_lambda, Some(&[])), None);
    let unknown = ctx.implicit_its[&inner_lambda].expect("enclosing unknown it");
    assert_eq!(unknown.lambda, ParameterlessLambda::Enclosing);
    assert_eq!(unknown.ty, None);

    ctx.enclosing_it = ImplicitParam::Absent;
    assert_eq!(bind_no_recv(&mut ctx, inner_lambda, Some(&[])), None);
    assert!(ctx.implicit_its[&inner_lambda].is_none());
}

#[test]
fn bind_lambda_implicit_scope_binds_updates_and_rolls_back_receiver() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val a = { it }\n\
             val b = { x -> x }\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambdas = common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 2);
    let any_ty = class_ty(ctx.db, "kotlin", "Any", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);

    let (paramless, explicit) = (lambdas[0], lambdas[1]);
    let body0 = lambda_body(&ctx, paramless);
    let scope0 = lambda_scope(&ctx, body0);

    ctx.push_expected(Expected::Unknown);
    assert_eq!(
        bind_lambda_implicit_scope(&mut ctx, paramless, body0, Some(any_ty), None),
        None
    );
    assert_eq!(ctx.implicit_its[&paramless].expect("unknown").ty, None);
    assert_eq!(ctx.lambda_receiver_scopes[&scope0].lambda, paramless);
    assert_eq!(ctx.lambda_receiver_scopes[&scope0].ty, any_ty);

    assert_eq!(
        bind_lambda_implicit_scope(&mut ctx, paramless, body0, Some(str_ty), Some(&[int_ty])),
        Some(int_ty)
    );
    assert_eq!(
        ctx.implicit_its[&paramless].expect("typed").ty,
        Some(int_ty)
    );
    assert_eq!(ctx.lambda_receiver_scopes[&scope0].ty, str_ty);

    let body1 = lambda_body(&ctx, explicit);
    let scope1 = lambda_scope(&ctx, body1);
    assert_eq!(
        bind_lambda_implicit_scope(&mut ctx, explicit, body1, Some(str_ty), Some(&[int_ty])),
        None
    );
    assert!(!ctx.implicit_its.contains_key(&explicit));
    assert_eq!(ctx.lambda_receiver_scopes[&scope1].lambda, explicit);
    assert_eq!(ctx.lambda_receiver_scopes[&scope1].ty, str_ty);

    ctx.pcla.begin_trial();
    assert_eq!(
        bind_lambda_implicit_scope(&mut ctx, explicit, body1, Some(int_ty), None),
        None
    );
    assert_eq!(ctx.lambda_receiver_scopes[&scope1].ty, int_ty);
    vlie_inference_context::pcla::finish_trial(&mut ctx, false);
    assert_eq!(ctx.lambda_receiver_scopes[&scope1].ty, str_ty);
}
