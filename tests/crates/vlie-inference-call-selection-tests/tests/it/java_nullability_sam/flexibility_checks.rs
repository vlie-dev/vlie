// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for JDK `java.util.function.*` SAM-constructor flexibility and
//! nullability checks (`K12017` / `K12001`), language-version gates, return
//! filtering, and unstable smartcast settlement.

use vlie_core::{KotlinCompilerVersion, KotlinFeatures, KotlinVersion, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::java_nullability_sam::infer_sam_constructor_call;
use vlie_inference_context::context::UnstableSmartcast;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::common::{applied_ty, find_expr, resolve_class};

use super::{
    base_sam_db, find_all_locals, find_call, find_lambda, find_local, host_ctx, kt_ty,
    named_type_ref, set_versions, supplier_ty,
};

const FEATURE: &str =
    "ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces";

fn kt_flex_fixture() -> (vlie_salsa::TestDb, vlie_salsa::SourceFile) {
    let mut db = base_sam_db();
    db.add_kotlin(
        "package java.util.function\n\
         fun interface KotlinFakeSupplier<T> { fun get(): T }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package samflex\n\
         import java.util.function.Supplier\n\
         class Holder(var prop: String?)\n\
         class Host<T> {\n\
             fun singleReturn(x: String?) {\n\
                 Supplier { x }\n\
             }\n\
             fun branchReturn(b: Boolean, x: String?, y: String?) {\n\
                 Supplier { if (b) x else y }\n\
             }\n\
             fun nonLambdaArg(fnVal: Any) {\n\
                 Supplier(fnVal)\n\
             }\n\
             fun propReturn(h: Holder) {\n\
                 Supplier { h.prop }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

#[test]
fn language_version_and_feature_matrix_controls_k12001_vs_k12017_and_explicit_args() {
    // 1. Kotlin 2.1+ default (feature enabled): inferred args -> K12001 (KNullabilityMismatch).
    let (mut db, sf) = kt_flex_fixture();
    set_versions(
        &mut db,
        TargetVersions {
            kotlin: KotlinVersion::V2_1,
            ..TargetVersions::default()
        },
    );
    let mut ctx = host_ctx(&db, sf, "samflex", "Host", "singleReturn");
    let call = find_call(&ctx);
    let lambda = find_lambda(&ctx);
    let x_ref = find_local(&ctx);
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    let str_q = kt_ty(&db, "String", Nullability::Nullable);
    ctx.in_progress.record_expr(x_ref, InferTy::Resolved(str_q));
    let _ = infer_sam_constructor_call(
        &mut ctx,
        call,
        sup_tid,
        InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull)),
        &[],
        &[lambda],
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KNullabilityMismatch
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(x_ref)
    );

    // 2. Kotlin 2.1+ with EXPLICIT type args -> silent (`versions.kotlin >= V2_1` skips check).
    let mut ctx_exp21 = host_ctx(&db, sf, "samflex", "Host", "singleReturn");
    let call_e = find_call(&ctx_exp21);
    let lambda_e = find_lambda(&ctx_exp21);
    let x_e = find_local(&ctx_exp21);
    ctx_exp21
        .in_progress
        .record_expr(x_e, InferTy::Resolved(str_q));
    let exp_args = [named_type_ref("String", Nullability::NotNull)];
    let _ = infer_sam_constructor_call(
        &mut ctx_exp21,
        call_e,
        sup_tid,
        InferTy::Resolved(applied_ty(db.db(), sup_tid, &[], Nullability::NotNull)),
        &exp_args,
        &[lambda_e],
    );
    assert!(ctx_exp21.in_progress.diagnostics.is_empty());

    // 3. Kotlin 2.0 with compiler 2.0.20 and EXPLICIT type args -> K12017.
    let (mut db20, sf20) = kt_flex_fixture();
    set_versions(
        &mut db20,
        TargetVersions {
            kotlin: KotlinVersion::V2_0,
            kotlin_compiler: Some(KotlinCompilerVersion::new(2, 0, 20)),
            ..TargetVersions::default()
        },
    );
    let mut ctx20 = host_ctx(&db20, sf20, "samflex", "Host", "singleReturn");
    let call20 = find_call(&ctx20);
    let lambda20 = find_lambda(&ctx20);
    let x20 = find_local(&ctx20);
    let sup20 = resolve_class(db20.db(), "java.util.function", "Supplier");
    let str_q20 = kt_ty(&db20, "String", Nullability::Nullable);
    ctx20
        .in_progress
        .record_expr(x20, InferTy::Resolved(str_q20));
    let _ = infer_sam_constructor_call(
        &mut ctx20,
        call20,
        sup20,
        InferTy::Resolved(applied_ty(db20.db(), sup20, &[], Nullability::NotNull)),
        &[named_type_ref("String", Nullability::NotNull)],
        &[lambda20],
    );
    assert_eq!(ctx20.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx20.in_progress.diagnostics[0].kind,
        DiagnosticKind::KTypeMismatchWhenFlexibilityChanges
    );

    // 4. Kotlin 2.1 with `-XXLanguage:-FEATURE` -> K12017 (downgraded warning).
    let (mut db_off, sf_off) = kt_flex_fixture();
    set_versions(
        &mut db_off,
        TargetVersions {
            kotlin: KotlinVersion::V2_1,
            kotlin_features: KotlinFeatures::default().with(FEATURE, false),
            ..TargetVersions::default()
        },
    );
    let mut ctx_off = host_ctx(&db_off, sf_off, "samflex", "Host", "singleReturn");
    let call_off = find_call(&ctx_off);
    let lambda_off = find_lambda(&ctx_off);
    let x_off = find_local(&ctx_off);
    let sup_off = resolve_class(db_off.db(), "java.util.function", "Supplier");
    let str_nn_off = kt_ty(&db_off, "String", Nullability::NotNull);
    let str_q_off = kt_ty(&db_off, "String", Nullability::Nullable);
    ctx_off
        .in_progress
        .record_expr(x_off, InferTy::Resolved(str_q_off));
    let _ = infer_sam_constructor_call(
        &mut ctx_off,
        call_off,
        sup_off,
        InferTy::Resolved(supplier_ty(&db_off, str_nn_off, Nullability::NotNull)),
        &[],
        &[lambda_off],
    );
    assert_eq!(ctx_off.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx_off.in_progress.diagnostics[0].kind,
        DiagnosticKind::KTypeMismatchWhenFlexibilityChanges
    );

    // 5. Kotlin 2.0 with `-XXLanguage:+FEATURE` and explicit type args -> K12001.
    let (mut db_on, sf_on) = kt_flex_fixture();
    set_versions(
        &mut db_on,
        TargetVersions {
            kotlin: KotlinVersion::V2_0,
            kotlin_features: KotlinFeatures::default().with(FEATURE, true),
            ..TargetVersions::default()
        },
    );
    let mut ctx_on = host_ctx(&db_on, sf_on, "samflex", "Host", "singleReturn");
    let call_on = find_call(&ctx_on);
    let lambda_on = find_lambda(&ctx_on);
    let x_on = find_local(&ctx_on);
    let sup_on = resolve_class(db_on.db(), "java.util.function", "Supplier");
    let str_q_on = kt_ty(&db_on, "String", Nullability::Nullable);
    ctx_on
        .in_progress
        .record_expr(x_on, InferTy::Resolved(str_q_on));
    let _ = infer_sam_constructor_call(
        &mut ctx_on,
        call_on,
        sup_on,
        InferTy::Resolved(applied_ty(db_on.db(), sup_on, &[], Nullability::NotNull)),
        &[named_type_ref("String", Nullability::NotNull)],
        &[lambda_on],
    );
    assert_eq!(ctx_on.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx_on.in_progress.diagnostics[0].kind,
        DiagnosticKind::KNullabilityMismatch
    );
}

#[test]
fn guards_skip_java_files_non_java_owners_non_jdk_packages_and_non_lambda_args() {
    let (db, sf) = kt_flex_fixture();
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    let str_q = kt_ty(&db, "String", Nullability::Nullable);

    // 1. Kotlin `fun interface` even inside `java.util.function` -> `!owner_is_java` skips check.
    let mut ctx_kt = host_ctx(&db, sf, "samflex", "Host", "singleReturn");
    let call_kt = find_call(&ctx_kt);
    let lambda_kt = find_lambda(&ctx_kt);
    let x_kt = find_local(&ctx_kt);
    ctx_kt
        .in_progress
        .record_expr(x_kt, InferTy::Resolved(str_q));
    let fake_tid = resolve_class(db.db(), "java.util.function", "KotlinFakeSupplier");
    let fake_ty = applied_ty(
        db.db(),
        fake_tid,
        &[TypeArg::Invariant(str_nn)],
        Nullability::NotNull,
    );
    let _ = infer_sam_constructor_call(
        &mut ctx_kt,
        call_kt,
        fake_tid,
        InferTy::Resolved(fake_ty),
        &[],
        &[lambda_kt],
    );
    assert!(ctx_kt.in_progress.diagnostics.is_empty());

    // 2. `java.util.concurrent.Callable` and `custom.CustomSupplier` are outside `java.util.function`.
    for (pkg, name) in [
        ("java.util.concurrent", "Callable"),
        ("custom", "CustomSupplier"),
    ] {
        let mut ctx_pkg = host_ctx(&db, sf, "samflex", "Host", "singleReturn");
        let call_p = find_call(&ctx_pkg);
        let lambda_p = find_lambda(&ctx_pkg);
        let x_p = find_local(&ctx_pkg);
        ctx_pkg
            .in_progress
            .record_expr(x_p, InferTy::Resolved(str_q));
        let tid = resolve_class(db.db(), pkg, name);
        let ty = applied_ty(
            db.db(),
            tid,
            &[TypeArg::Invariant(str_nn)],
            Nullability::NotNull,
        );
        let _ = infer_sam_constructor_call(
            &mut ctx_pkg,
            call_p,
            tid,
            InferTy::Resolved(ty),
            &[],
            &[lambda_p],
        );
        assert!(ctx_pkg.in_progress.diagnostics.is_empty());
    }

    // 3. Non-lambda argument (`Supplier(fnVal)`) skips check.
    let mut ctx_nl = host_ctx(&db, sf, "samflex", "Host", "nonLambdaArg");
    let call_nl = find_call(&ctx_nl);
    let arg_nl = find_local(&ctx_nl);
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let _ = infer_sam_constructor_call(
        &mut ctx_nl,
        call_nl,
        sup_tid,
        InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull)),
        &[],
        &[arg_nl],
    );
    assert!(ctx_nl.in_progress.diagnostics.is_empty());

    // 4. Java source file skips check entirely.
    let mut jdb = base_sam_db();
    let (jsf, _) = jdb.add_java(
        "package j;\n\
         import java.util.function.Supplier;\n\
         class JHost {\n\
             void test(String x) {\n\
                 Supplier<String> s = () -> x;\n\
             }\n\
         }\n",
    );
    jdb.seal_workspace();
    let mut jctx = host_ctx(&jdb, jsf, "j", "JHost", "test");
    let jlambda = find_lambda(&jctx);
    let jx = find_local(&jctx);
    let j_str_nn = applied_ty(
        jdb.db(),
        resolve_class(jdb.db(), "java.lang", "String"),
        &[],
        Nullability::NotNull,
    );
    let j_str_q = applied_ty(
        jdb.db(),
        resolve_class(jdb.db(), "java.lang", "String"),
        &[],
        Nullability::Nullable,
    );
    jctx.in_progress.record_expr(jx, InferTy::Resolved(j_str_q));
    let jsup = resolve_class(jdb.db(), "java.util.function", "Supplier");
    let _ = infer_sam_constructor_call(
        &mut jctx,
        jlambda,
        jsup,
        InferTy::Resolved(applied_ty(
            jdb.db(),
            jsup,
            &[TypeArg::Invariant(j_str_nn)],
            Nullability::NotNull,
        )),
        &[],
        &[jlambda],
    );
    assert!(jctx.in_progress.diagnostics.is_empty());
}

#[test]
fn guards_skip_unit_nullable_error_type_param_and_non_sam_expected_returns() {
    let (db, sf) = kt_flex_fixture();
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    let str_q = kt_ty(&db, "String", Nullability::Nullable);
    let err = Type::new_error(db.db());
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let cons_tid = resolve_class(db.db(), "java.util.function", "Consumer");
    let not_sam_tid = resolve_class(db.db(), "java.util.function", "NotSam");
    let host_tid = resolve_class(db.db(), "samflex", "Host");

    // 1. Consumer<String> has Unit/void return -> skipped.
    // 2. Supplier<String?> holds null -> skipped.
    // 3. Supplier<Error> contains unresolved type -> skipped.
    // 4. Supplier<T> where T has default nullable upper bound Any? -> holds_null -> skipped.
    // 5. NotSam<String> has no SAM signature -> skipped.
    let tp_t = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: host_tid,
            index: 0,
        },
        Nullability::NotNull,
    );
    let cases = [
        (
            cons_tid,
            applied_ty(
                db.db(),
                cons_tid,
                &[TypeArg::Invariant(str_nn)],
                Nullability::NotNull,
            ),
        ),
        (sup_tid, supplier_ty(&db, str_q, Nullability::NotNull)),
        (sup_tid, supplier_ty(&db, err, Nullability::NotNull)),
        (sup_tid, supplier_ty(&db, tp_t, Nullability::NotNull)),
        (
            not_sam_tid,
            applied_ty(
                db.db(),
                not_sam_tid,
                &[TypeArg::Invariant(str_nn)],
                Nullability::NotNull,
            ),
        ),
    ];
    for (tid, target_ty) in cases {
        let mut ctx = host_ctx(&db, sf, "samflex", "Host", "singleReturn");
        let call = find_call(&ctx);
        let lambda = find_lambda(&ctx);
        let x_ref = find_local(&ctx);
        ctx.in_progress.record_expr(x_ref, InferTy::Resolved(str_q));
        let _ = infer_sam_constructor_call(
            &mut ctx,
            call,
            tid,
            InferTy::Resolved(target_ty),
            &[],
            &[lambda],
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    }
}

#[test]
fn return_expr_filtering_distinguishes_nullability_platform_unrelated_var_and_multiple_branches() {
    let (db, sf) = kt_flex_fixture();
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let fn_tid = resolve_class(db.db(), "java.util.function", "Function");
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    let str_q = kt_ty(&db, "String", Nullability::Nullable);
    let str_plat = kt_ty(&db, "String", Nullability::Unknown);
    let int_nn = kt_ty(&db, "Int", Nullability::NotNull);
    let int_q = kt_ty(&db, "Int", Nullability::Nullable);
    let null_ty = Type::null_type(db.db());
    let err_ty = Type::new_error(db.db());

    // Silent cases: platform String!, non-null String, unrelated nullable Int?, Error, unsolved Var.
    let silent_returns = [
        InferTy::Resolved(str_plat),
        InferTy::Resolved(str_nn),
        InferTy::Resolved(int_q),
        InferTy::Resolved(err_ty),
    ];
    for ret_ty in silent_returns {
        let mut ctx = host_ctx(&db, sf, "samflex", "Host", "singleReturn");
        let call = find_call(&ctx);
        let lambda = find_lambda(&ctx);
        let x_ref = find_local(&ctx);
        ctx.in_progress.record_expr(x_ref, ret_ty);
        let _ = infer_sam_constructor_call(
            &mut ctx,
            call,
            sup_tid,
            InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull)),
            &[],
            &[lambda],
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    }

    // Unsolved Var return expression is skipped.
    let mut ctx_var = host_ctx(&db, sf, "samflex", "Host", "singleReturn");
    let call_v = find_call(&ctx_var);
    let lambda_v = find_lambda(&ctx_var);
    let x_v = find_local(&ctx_var);
    let v = ctx_var.table.fresh_var();
    ctx_var.in_progress.record_expr(x_v, v);
    let _ = infer_sam_constructor_call(
        &mut ctx_var,
        call_v,
        sup_tid,
        InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull)),
        &[],
        &[lambda_v],
    );
    assert!(ctx_var.in_progress.diagnostics.is_empty());

    // `null` literal (`Nothing?`) triggers K12001 on `Function<Int, String>`.
    let mut ctx_null = host_ctx(&db, sf, "samflex", "Host", "singleReturn");
    let call_n = find_call(&ctx_null);
    let lambda_n = find_lambda(&ctx_null);
    let x_n = find_local(&ctx_null);
    ctx_null
        .in_progress
        .record_expr(x_n, InferTy::Resolved(null_ty));
    let fn_int_str = applied_ty(
        db.db(),
        fn_tid,
        &[TypeArg::Invariant(int_nn), TypeArg::Invariant(str_nn)],
        Nullability::NotNull,
    );
    let _ = infer_sam_constructor_call(
        &mut ctx_null,
        call_n,
        fn_tid,
        InferTy::Resolved(fn_int_str),
        &[],
        &[lambda_n],
    );
    assert_eq!(ctx_null.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx_null.in_progress.diagnostics[0].kind,
        DiagnosticKind::KNullabilityMismatch
    );

    // Branching lambda `{ if (b) x else y }`: x is `String?`, y is `String` -> only x reported;
    // when both x and y are `String?` -> both reported.
    let mut ctx_br = host_ctx(&db, sf, "samflex", "Host", "branchReturn");
    let call_br = find_call(&ctx_br);
    let lambda_br = find_lambda(&ctx_br);
    let locals = find_all_locals(&ctx_br);
    // locals[0] = b, locals[1] = x, locals[2] = y.
    ctx_br
        .in_progress
        .record_expr(locals[1], InferTy::Resolved(str_q));
    ctx_br
        .in_progress
        .record_expr(locals[2], InferTy::Resolved(str_nn));
    let _ = infer_sam_constructor_call(
        &mut ctx_br,
        call_br,
        sup_tid,
        InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull)),
        &[],
        &[lambda_br],
    );
    assert_eq!(ctx_br.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx_br.in_progress.diagnostics[0].range,
        ctx_br.expr_diagnostic_range(locals[1])
    );

    ctx_br.in_progress.diagnostics.clear();
    ctx_br
        .in_progress
        .record_expr(locals[2], InferTy::Resolved(str_q));
    let _ = infer_sam_constructor_call(
        &mut ctx_br,
        call_br,
        sup_tid,
        InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull)),
        &[],
        &[lambda_br],
    );
    assert_eq!(ctx_br.in_progress.diagnostics.len(), 2);
}

#[test]
fn unstable_smartcast_on_returned_expr_settles_to_declared_nullable_and_triggers_mismatch() {
    let (db, sf) = kt_flex_fixture();
    let mut ctx = host_ctx(&db, sf, "samflex", "Host", "propReturn");
    let call = find_call(&ctx);
    let lambda = find_lambda(&ctx);
    let prop_read = find_expr(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    let str_q = kt_ty(&db, "String", Nullability::Nullable);

    // Simulate a mutable property `h.prop` smart-casted from `String?` to `String`.
    ctx.in_progress
        .record_expr(prop_read, InferTy::Resolved(str_nn));
    let prop_range = ctx.expr_diagnostic_range(prop_read);
    ctx.in_progress.unstable_smartcasts.insert(
        prop_read,
        UnstableSmartcast {
            declared: str_q,
            report: Diagnostic::new(
                DiagnosticKind::KMutablePropertySmartcastImpossible,
                prop_range,
            ),
        },
    );

    // `check_sam_constructor_flexibility` settles against platform `String!`, reverting `h.prop`
    // to its declared `String?` (dropping the smartcast error) and then emitting K12001.
    let _ = infer_sam_constructor_call(
        &mut ctx,
        call,
        sup_tid,
        InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull)),
        &[],
        &[lambda],
    );
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&prop_read));
    assert_eq!(ctx.expr_ty(prop_read), InferTy::Resolved(str_q));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KNullabilityMismatch
    );
    assert_eq!(ctx.in_progress.diagnostics[0].range, prop_range);
}
