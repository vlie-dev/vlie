// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_callback_attribution::deferred_lambda_compatibility`].

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_callback_attribution::deferred_lambda_compatibility::deferred_lambda_meets_no_interface;
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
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

fn first_lambda<'db>(ctx: &InferenceContext<'db>) -> vlie_hir_queries::ExprId<'db> {
    common::find_expr(ctx, |e| matches!(e, Expr::Lambda { .. }))
}

#[test]
fn non_fun_kotlin_interface_reports_mismatch_and_leaves_var_unbound() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val f = { value -> value }\n\
         }\n\
         interface Measure { fun measure(s: String): Int }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambda = first_lambda(&ctx);
    let init_ty = ctx.table.fresh_var();
    let measure = class_ty(ctx.db, "test", "Measure", &[]);
    let declared = InferTy::Resolved(measure);

    assert!(deferred_lambda_meets_no_interface(
        &mut ctx, lambda, &init_ty, &declared
    ));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::KTypeMismatch);
    assert_eq!(diag.range, ctx.expr_diagnostic_range(lambda));
    assert_eq!(diag.args.len(), 2);
    assert_eq!(diag.args[0].as_str(), "(???) -> ???");
    assert_eq!(diag.args[1].as_str(), "Measure");
    assert!(
        matches!(ctx.table.shallow_resolve(init_ty), InferTy::Var(_)),
        "deferred variable must remain unbound"
    );
}

#[test]
fn parameter_counts_format_found_signature_for_zero_one_two_three_and_implicit_it() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val a = { 42 }\n\
             val b = { -> 42 }\n\
             val c = { it }\n\
             val d = { x -> x }\n\
             val e = { x, y -> x }\n\
             val f = { x, y, z -> x }\n\
         }\n\
         interface Plain { fun run(): Int }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambdas = common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 6);

    let plain = InferTy::Resolved(class_ty(ctx.db, "test", "Plain", &[]));
    let expected_found = [
        "() -> ???",
        "() -> ???",
        "() -> ???",
        "(???) -> ???",
        "(???, ???) -> ???",
        "(???, ???, ???) -> ???",
    ];

    for (index, (&lambda, &want_found)) in lambdas.iter().zip(expected_found.iter()).enumerate() {
        let init_ty = ctx.table.fresh_var();
        assert!(
            deferred_lambda_meets_no_interface(&mut ctx, lambda, &init_ty, &plain),
            "lambda {index}"
        );
        let diag = &ctx.in_progress.diagnostics[index];
        assert_eq!(diag.kind, DiagnosticKind::KTypeMismatch);
        assert_eq!(diag.range, ctx.expr_diagnostic_range(lambda));
        assert_eq!(diag.args[0].as_str(), want_found);
        assert_eq!(diag.args[1].as_str(), "Plain");
        assert!(matches!(
            ctx.table.shallow_resolve(init_ty),
            InferTy::Var(_)
        ));
    }
    assert_eq!(ctx.in_progress.diagnostics.len(), 6);
}

#[test]
fn anonymous_function_expression_is_also_handled_as_lambda() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val f = fun(x: Int, y: String): Int { return x }\n\
         }\n\
         interface Plain { fun apply(x: Int, y: String): Int }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambda = first_lambda(&ctx);
    let init_ty = ctx.table.fresh_var();
    let declared = InferTy::Resolved(class_ty(ctx.db, "test", "Plain", &[]));

    assert!(deferred_lambda_meets_no_interface(
        &mut ctx, lambda, &init_ty, &declared
    ));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::KTypeMismatch);
    assert_eq!(diag.args[0].as_str(), "(???, ???) -> ???");
    assert_eq!(diag.args[1].as_str(), "Plain");
}

#[test]
fn marker_default_only_and_multi_abstract_interfaces_trigger_mismatch() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val f = { x -> x }\n\
         }\n\
         interface Empty\n\
         interface DefaultOnly { fun ok(): Int = 1 }\n\
         interface TwoAbstracts { fun first(): Int; fun second(): String }\n\
         fun interface EmptyFun\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambda = first_lambda(&ctx);

    for (idx, name) in ["Empty", "DefaultOnly", "TwoAbstracts", "EmptyFun"]
        .iter()
        .enumerate()
    {
        let init_ty = ctx.table.fresh_var();
        let declared = InferTy::Resolved(class_ty(ctx.db, "test", name, &[]));
        assert!(
            deferred_lambda_meets_no_interface(&mut ctx, lambda, &init_ty, &declared),
            "{name} should reject deferred lambda"
        );
        let diag = &ctx.in_progress.diagnostics[idx];
        assert_eq!(diag.kind, DiagnosticKind::KTypeMismatch);
        assert_eq!(diag.args[0].as_str(), "(???) -> ???");
        assert_eq!(diag.args[1].as_str(), *name);
    }
    assert_eq!(ctx.in_progress.diagnostics.len(), 4);
}

#[test]
fn java_empty_and_multi_abstract_interfaces_from_kotlin_trigger_mismatch() {
    let (db, _java_sf, kt_sf) = kotlin_and_java_setup(
        "package jtest;\n\
         public interface JEmpty {}\n\
         public interface JTwo { void a(); void b(); }\n",
        "package ktest\n\
         fun target() {\n\
             val f = { -> 1 }\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), kt_sf, 0, 0);
    let lambda = first_lambda(&ctx);

    let j_empty = InferTy::Resolved(class_ty(ctx.db, "jtest", "JEmpty", &[]));
    let v1 = ctx.table.fresh_var();
    assert!(deferred_lambda_meets_no_interface(
        &mut ctx, lambda, &v1, &j_empty
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KTypeMismatch
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "() -> ???");
    assert_eq!(ctx.in_progress.diagnostics[0].args[1].as_str(), "JEmpty");

    let j_two = InferTy::Resolved(class_ty(ctx.db, "jtest", "JTwo", &[]));
    let v2 = ctx.table.fresh_var();
    assert!(deferred_lambda_meets_no_interface(
        &mut ctx, lambda, &v2, &j_two
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::KTypeMismatch
    );
    assert_eq!(ctx.in_progress.diagnostics[1].args[1].as_str(), "JTwo");
}

#[test]
fn generic_and_nullable_non_fun_interfaces_display_formatted_expected_type() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val f = { x -> x }\n\
         }\n\
         interface Boxed<T> { fun get(): T }\n\
         interface Measure { fun m(): Int }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambda = first_lambda(&ctx);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);

    let boxed_str = class_ty(ctx.db, "test", "Boxed", &[TypeArg::Invariant(str_ty)]);
    let v1 = ctx.table.fresh_var();
    assert!(deferred_lambda_meets_no_interface(
        &mut ctx,
        lambda,
        &v1,
        &InferTy::Resolved(boxed_str),
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].args[1].as_str(),
        "Boxed<String>"
    );

    let measure_tid = common::resolve_class(ctx.db, "test", "Measure");
    let nullable_measure = common::applied_ty(ctx.db, measure_tid, &[], Nullability::Nullable);
    let v2 = ctx.table.fresh_var();
    assert!(deferred_lambda_meets_no_interface(
        &mut ctx,
        lambda,
        &v2,
        &InferTy::Resolved(nullable_measure),
    ));
    assert_eq!(ctx.in_progress.diagnostics[1].args[1].as_str(), "Measure?");
}

#[test]
fn kotlin_fun_interface_and_java_sam_interface_return_false_without_diagnostic() {
    let (db, _java_sf, kt_sf) = kotlin_and_java_setup(
        "package jtest;\n\
         public interface JSam { int run(String s); }\n",
        "package ktest\n\
         fun target() {\n\
             val f = { x -> x }\n\
         }\n\
         interface BaseSingle { fun run(x: Int): Int }\n\
         fun interface IntOp { fun apply(x: Int): Int }\n\
         fun interface InheritedFun : BaseSingle\n",
    );
    let mut ctx = common::context_for(db.db(), kt_sf, 0, 0);
    let lambda = first_lambda(&ctx);
    let j_str = class_ty(ctx.db, "java.lang", "String", &[]);
    let j_int = class_ty(ctx.db, "java.lang", "Integer", &[]);

    let sam_types = [
        class_ty(ctx.db, "ktest", "IntOp", &[]),
        class_ty(ctx.db, "ktest", "InheritedFun", &[]),
        class_ty(ctx.db, "jtest", "JSam", &[]),
        class_ty(ctx.db, "java.lang", "Runnable", &[]),
        class_ty(
            ctx.db,
            "java.util.function",
            "Function",
            &[TypeArg::Invariant(j_str), TypeArg::Invariant(j_int)],
        ),
    ];

    for sam in sam_types {
        let init_ty = ctx.table.fresh_var();
        let declared = InferTy::Resolved(sam);
        assert!(!deferred_lambda_meets_no_interface(
            &mut ctx, lambda, &init_ty, &declared
        ));
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn non_lambda_expressions_return_false_without_diagnostic() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target(x: Int) {\n\
             val lit = 42\n\
             val ref = x\n\
             val sum = x + 1\n\
             val res = helper()\n\
         }\n\
         fun helper(): Int = 0\n\
         interface Plain { fun go(): Int }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let plain = InferTy::Resolved(class_ty(ctx.db, "test", "Plain", &[]));

    let non_lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, e)| !matches!(e, Expr::Lambda { .. }))
        .map(|(id, _)| id)
        .collect();
    assert!(!non_lambdas.is_empty());

    for expr in non_lambdas {
        let init_ty = ctx.table.fresh_var();
        assert!(!deferred_lambda_meets_no_interface(
            &mut ctx, expr, &init_ty, &plain
        ));
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn unresolved_or_literal_declared_type_returns_false() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val f = { x -> x }\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambda = first_lambda(&ctx);
    let decl_var = ctx.table.fresh_var();

    let non_resolved_declared = [
        decl_var,
        InferTy::IntLiteral,
        InferTy::LongLiteral,
        InferTy::FloatLiteral,
        InferTy::DoubleLiteral,
    ];

    for declared in non_resolved_declared {
        let init_ty = ctx.table.fresh_var();
        assert!(!deferred_lambda_meets_no_interface(
            &mut ctx, lambda, &init_ty, &declared
        ));
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn already_resolved_init_ty_or_unified_var_returns_false_while_var_to_var_still_reports() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val f = { x -> x }\n\
         }\n\
         interface Measure { fun m(s: String): Int }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambda = first_lambda(&ctx);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let fn_ty = common::fn_ty(ctx.db, None, &[int_ty], int_ty, false);
    let declared = InferTy::Resolved(class_ty(ctx.db, "test", "Measure", &[]));

    assert!(!deferred_lambda_meets_no_interface(
        &mut ctx,
        lambda,
        &InferTy::Resolved(fn_ty),
        &declared,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    let bound_var = ctx.table.fresh_var();
    assert!(
        ctx.table
            .unify(ctx.db, bound_var.clone(), InferTy::Resolved(fn_ty))
    );
    assert!(!deferred_lambda_meets_no_interface(
        &mut ctx, lambda, &bound_var, &declared,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    let v1 = ctx.table.fresh_var();
    let v2 = ctx.table.fresh_var();
    assert!(ctx.table.unify(ctx.db, v1.clone(), v2.clone()));
    assert!(deferred_lambda_meets_no_interface(
        &mut ctx, lambda, &v1, &declared
    ));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert!(matches!(ctx.table.shallow_resolve(v1), InferTy::Var(_)));
    assert!(matches!(ctx.table.shallow_resolve(v2), InferTy::Var(_)));
}

#[test]
fn non_interface_classes_and_non_applied_types_return_false() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val f = { x -> x }\n\
         }\n\
         class Concrete<T>\n\
         enum class Color { RED }\n\
         object Singleton\n\
         interface A { fun a(): Int }\n\
         interface B { fun b(): Int }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambda = first_lambda(&ctx);
    let concrete_tid = common::resolve_class(ctx.db, "test", "Concrete");
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let a_ty = class_ty(ctx.db, "test", "A", &[]);
    let b_ty = class_ty(ctx.db, "test", "B", &[]);

    let non_interface_targets = [
        class_ty(ctx.db, "kotlin", "String", &[]),
        class_ty(ctx.db, "kotlin", "Any", &[]),
        class_ty(ctx.db, "test", "Concrete", &[TypeArg::Invariant(str_ty)]),
        class_ty(ctx.db, "test", "Color", &[]),
        class_ty(ctx.db, "test", "Singleton", &[]),
        common::fn_ty(ctx.db, None, &[str_ty], str_ty, false),
        common::prim_ty(ctx.db, PrimitiveType::Int),
        Type::new_unit(ctx.db),
        Type::new_error(ctx.db),
        common::array_ty(ctx.db, str_ty),
        Type::new(
            ctx.db,
            TypeKind::Intersection(Box::new([a_ty, b_ty])),
            Nullability::NotNull,
        ),
        Type::new(
            ctx.db,
            TypeKind::TypeParam {
                owner: concrete_tid,
                index: 0,
            },
            Nullability::NotNull,
        ),
    ];

    for target in non_interface_targets {
        let init_ty = ctx.table.fresh_var();
        assert!(!deferred_lambda_meets_no_interface(
            &mut ctx,
            lambda,
            &init_ty,
            &InferTy::Resolved(target),
        ));
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn unprintable_expected_type_and_unresolved_interface_suppress_diagnostic() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val f = { x -> x }\n\
         }\n\
         interface Boxed<T> { fun get(): T }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambda = first_lambda(&ctx);

    let boxed_error = class_ty(
        ctx.db,
        "test",
        "Boxed",
        &[TypeArg::Invariant(Type::new_error(ctx.db))],
    );
    let boxed_inv_var = class_ty(
        ctx.db,
        "test",
        "Boxed",
        &[TypeArg::Invariant(Type::new(
            ctx.db,
            TypeKind::InferVar {
                id: InferVarId::new(1),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        ))],
    );
    let boxed_builder_var = class_ty(
        ctx.db,
        "test",
        "Boxed",
        &[TypeArg::Invariant(Type::new(
            ctx.db,
            TypeKind::InferVar {
                id: InferVarId::new(2),
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        ))],
    );
    let unresolved = common::applied_ty(
        ctx.db,
        TypeId::new(
            ctx.db,
            DeclOrigin::Error,
            FqName::from_segments("test", &["MissingInterface"]),
        ),
        &[],
        Nullability::NotNull,
    );

    for target in [boxed_error, boxed_inv_var, boxed_builder_var, unresolved] {
        let init_ty = ctx.table.fresh_var();
        assert!(!deferred_lambda_meets_no_interface(
            &mut ctx,
            lambda,
            &init_ty,
            &InferTy::Resolved(target),
        ));
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn java_vs_kotlin_context_for_plain_kotlin_interface_and_sealed_java_interface() {
    let (db, java_sf, kt_sf) = kotlin_and_java_setup(
        "package jtest;\n\
         public class Host {\n\
             void m() { Object o = (String s) -> s; }\n\
         }\n\
         public sealed interface SealedSam permits SealedImpl { void run(); }\n\
         public final class SealedImpl implements SealedSam { public void run() {} }\n",
        "package ktest\n\
         fun target() {\n\
             val f = { s -> s }\n\
         }\n\
         interface Measure { fun m(s: String): Int }\n",
    );
    let mut kctx = common::context_for(db.db(), kt_sf, 0, 0);
    let k_lambda = first_lambda(&kctx);
    let measure = InferTy::Resolved(class_ty(kctx.db, "ktest", "Measure", &[]));

    let kv = kctx.table.fresh_var();
    assert!(deferred_lambda_meets_no_interface(
        &mut kctx, k_lambda, &kv, &measure
    ));
    assert_eq!(kctx.in_progress.diagnostics.len(), 1);

    let mut jctx = common::context_for(db.db(), java_sf, 0, 0);
    let j_lambda = first_lambda(&jctx);
    let jv1 = jctx.table.fresh_var();
    assert!(
        !deferred_lambda_meets_no_interface(&mut jctx, j_lambda, &jv1, &measure),
        "Java SAM rule accepts single-abstract Kotlin interface"
    );
    assert!(jctx.in_progress.diagnostics.is_empty());

    let sealed_sam = InferTy::Resolved(class_ty(jctx.db, "jtest", "SealedSam", &[]));
    let jv2 = jctx.table.fresh_var();
    assert!(
        deferred_lambda_meets_no_interface(&mut jctx, j_lambda, &jv2, &sealed_sam),
        "Java sealed interface is NotFunInterface under Java SAM rule"
    );
    assert_eq!(jctx.in_progress.diagnostics.len(), 1);
}

#[test]
fn kotlin_reflection_interface_as_lambda_target_triggers_mismatch() {
    let (db, sf) = kotlin_setup(
        "package test\n\
         fun target() {\n\
             val f = { x -> x }\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let lambda = first_lambda(&ctx);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);

    let kfn1 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KFunction1",
        &[TypeArg::Invariant(int_ty), TypeArg::Invariant(str_ty)],
    );
    let kcallable = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KCallable",
        &[TypeArg::Invariant(int_ty)],
    );

    let v1 = ctx.table.fresh_var();
    assert!(deferred_lambda_meets_no_interface(
        &mut ctx,
        lambda,
        &v1,
        &InferTy::Resolved(kfn1),
    ));
    let v2 = ctx.table.fresh_var();
    assert!(deferred_lambda_meets_no_interface(
        &mut ctx,
        lambda,
        &v2,
        &InferTy::Resolved(kcallable),
    ));
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KTypeMismatch
    );
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::KTypeMismatch
    );
}
