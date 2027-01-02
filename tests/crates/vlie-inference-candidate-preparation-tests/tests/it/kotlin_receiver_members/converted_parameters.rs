// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `ConvertedParameters::for_call` in `kotlin_receiver_members`.

use vlie_hir_queries::Expr;
use vlie_inference_candidate_preparation::kotlin_receiver_members::ConvertedParameters;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{applied_ty, context_for, find_all_exprs_sorted, fn_ty, resolve_class};

use super::setup_db;

#[test]
fn for_call_returns_none_when_no_parameter_converts() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         interface PlainIface {\n\
             fun run(x: Int): String\n\
         }\n\
         class Concrete {\n\
             fun run(x: Int): String = \"\"\n\
         }\n\
         fun caller(x: Int, s: String) {\n\
             val a = x\n\
             val b = s\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 2, 0);
    let kt_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let fn_int_str = fn_ty(db.db(), None, &[kt_int], kt_str, false);
    let plain_iface = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "PlainIface"),
        &[],
        Nullability::NotNull,
    );
    let concrete = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "Concrete"),
        &[],
        Nullability::NotNull,
    );
    let runnable = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Runnable"),
        &[],
        Nullability::NotNull,
    );

    assert!(ConvertedParameters::for_call(&ctx, &[], &[], &[]).is_none());
    assert!(
        ConvertedParameters::for_call(&ctx, &[kt_int, kt_str], &[kt_int, kt_str], &[]).is_none()
    );
    // Non-callback argument passed to Java SAM parameter does not convert.
    assert!(ConvertedParameters::for_call(&ctx, &[runnable], &[kt_int], &[]).is_none());
    // Regular non-`fun` Kotlin interface and concrete class do not SAM-convert.
    assert!(ConvertedParameters::for_call(&ctx, &[plain_iface], &[fn_int_str], &[]).is_none());
    assert!(ConvertedParameters::for_call(&ctx, &[concrete], &[fn_int_str], &[]).is_none());
    // Already structural function parameter is left unchanged.
    assert!(ConvertedParameters::for_call(&ctx, &[fn_int_str], &[fn_int_str], &[]).is_none());
}

#[test]
fn for_call_converts_java_sam_interfaces_and_sets_java_sam_flag() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 0, 0);
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let kt_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let kt_unit = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Unit"),
        &[],
        Nullability::NotNull,
    );

    let runnable = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Runnable"),
        &[],
        Nullability::NotNull,
    );
    let arg_fn0 = fn_ty(db.db(), None, &[], kt_unit, false);
    let conv_run = ConvertedParameters::for_call(&ctx, &[runnable], &[arg_fn0], &[])
        .expect("Runnable converts");
    assert!(conv_run.sam);
    assert!(conv_run.java_sam);
    assert_eq!(conv_run.types.len(), 1);
    assert!(matches!(
        conv_run.types[0].kind(db.db()),
        TypeKind::Function {
            receiver: None,
            params,
            suspend: false,
            ..
        } if params.is_empty()
    ));

    let fn_iface = resolve_class(db.db(), "java.util.function", "Function");
    let java_fn_param = applied_ty(
        db.db(),
        fn_iface,
        &[TypeArg::Invariant(kt_str), TypeArg::Invariant(kt_int)],
        Nullability::NotNull,
    );
    let arg_fn1 = fn_ty(db.db(), None, &[kt_str], kt_int, false);
    let conv_fn = ConvertedParameters::for_call(&ctx, &[java_fn_param], &[arg_fn1], &[])
        .expect("Function<String, Int> converts");
    assert!(conv_fn.sam);
    assert!(conv_fn.java_sam);
    match conv_fn.types[0].kind(db.db()) {
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            assert!(receiver.is_none());
            assert!(!suspend);
            assert_eq!(params.len(), 1);
            assert_eq!(
                params[0].with_nullability_stripped(db.db()),
                kt_str.with_nullability_stripped(db.db())
            );
            assert_eq!(
                ret.with_nullability_stripped(db.db()),
                kt_int.with_nullability_stripped(db.db())
            );
        }
        other => panic!("expected Function type, got {other:?}"),
    }

    let bi_iface = resolve_class(db.db(), "java.util.function", "BiFunction");
    let bi_param = applied_ty(
        db.db(),
        bi_iface,
        &[
            TypeArg::Invariant(kt_str),
            TypeArg::Invariant(kt_int),
            TypeArg::Invariant(kt_str),
        ],
        Nullability::NotNull,
    );
    let arg_fn2 = fn_ty(db.db(), None, &[kt_str, kt_int], kt_str, false);
    let conv_bi = ConvertedParameters::for_call(&ctx, &[bi_param], &[arg_fn2], &[])
        .expect("BiFunction converts");
    assert!(conv_bi.sam);
    assert!(conv_bi.java_sam);
    assert!(matches!(
        conv_bi.types[0].kind(db.db()),
        TypeKind::Function { params, .. } if params.len() == 2
    ));
}

#[test]
fn for_call_converts_kotlin_fun_interface_with_suspend_and_receiver_without_java_sam() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun interface KtPred<T> {\n\
             fun test(item: T): Boolean\n\
         }\n\
         fun interface SuspendAction {\n\
             suspend fun execute(code: Int): String\n\
         }\n\
         fun interface ReceiverAction {\n\
             fun String.transform(n: Int): Boolean\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 3, 0);
    let kt_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let kt_bool = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );

    let pred_tid = resolve_class(db.db(), "p", "KtPred");
    let pred_param = applied_ty(
        db.db(),
        pred_tid,
        &[TypeArg::Invariant(kt_str)],
        Nullability::NotNull,
    );
    let arg_pred = fn_ty(db.db(), None, &[kt_str], kt_bool, false);
    let conv_pred =
        ConvertedParameters::for_call(&ctx, &[pred_param], &[arg_pred], &[]).expect("KtPred");
    assert!(conv_pred.sam);
    assert!(!conv_pred.java_sam);
    assert_eq!(conv_pred.types[0], arg_pred);

    let suspend_param = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "SuspendAction"),
        &[],
        Nullability::NotNull,
    );
    let arg_susp = fn_ty(db.db(), None, &[kt_int], kt_str, true);
    let conv_susp = ConvertedParameters::for_call(&ctx, &[suspend_param], &[arg_susp], &[])
        .expect("SuspendAction");
    assert!(conv_susp.sam);
    assert!(!conv_susp.java_sam);
    match conv_susp.types[0].kind(db.db()) {
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            assert!(receiver.is_none());
            assert!(*suspend);
            assert_eq!(params.as_ref(), &[kt_int]);
            assert_eq!(*ret, kt_str);
        }
        other => panic!("expected suspend Function type, got {other:?}"),
    }

    let recv_param = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "ReceiverAction"),
        &[],
        Nullability::NotNull,
    );
    let arg_recv = fn_ty(db.db(), Some(kt_str), &[kt_int], kt_bool, false);
    let conv_recv = ConvertedParameters::for_call(&ctx, &[recv_param], &[arg_recv], &[])
        .expect("ReceiverAction");
    assert!(conv_recv.sam);
    assert!(!conv_recv.java_sam);
    match conv_recv.types[0].kind(db.db()) {
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            assert_eq!(*receiver, Some(kt_str));
            assert!(!suspend);
            assert_eq!(params.as_ref(), &[kt_int]);
            assert_eq!(*ret, kt_bool);
        }
        other => panic!("expected receiver Function type, got {other:?}"),
    }
}

#[test]
fn for_call_converts_kotlin_function_class_params_without_setting_sam_flags() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 0, 0);
    let kt_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let fn1_tid = resolve_class(db.db(), "kotlin", "Function1");
    let fn1_class_ty = applied_ty(
        db.db(),
        fn1_tid,
        &[TypeArg::Invariant(kt_int), TypeArg::Invariant(kt_str)],
        Nullability::NotNull,
    );
    let structural = fn_ty(db.db(), None, &[kt_int], kt_str, false);

    // Parameter is `kotlin.Function1<Int, String>`, argument is structural `(Int) -> String`:
    // converts to structural function type, but `sam` and `java_sam` stay false.
    let conv_class_param = ConvertedParameters::for_call(&ctx, &[fn1_class_ty], &[structural], &[])
        .expect("Function1 parameter converts");
    assert!(!conv_class_param.sam);
    assert!(!conv_class_param.java_sam);
    assert_eq!(conv_class_param.types[0], structural);

    // Argument is `kotlin.Function1<Int, String>` (detected by `function_value_signature`),
    // parameter is Java `Function<Int, String>`: triggers Java SAM conversion.
    let java_fn = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.util.function", "Function"),
        &[TypeArg::Invariant(kt_int), TypeArg::Invariant(kt_str)],
        Nullability::NotNull,
    );
    let conv_from_fn1_arg = ConvertedParameters::for_call(&ctx, &[java_fn], &[fn1_class_ty], &[])
        .expect("Function1 arg triggers SAM conversion");
    assert!(conv_from_fn1_arg.sam);
    assert!(conv_from_fn1_arg.java_sam);
    match conv_from_fn1_arg.types[0].kind(db.db()) {
        TypeKind::Function {
            receiver: None,
            params,
            ret,
            suspend: false,
        } => {
            assert_eq!(params.len(), 1);
            assert_eq!(
                params[0].with_nullability_stripped(db.db()),
                kt_int.with_nullability_stripped(db.db())
            );
            assert_eq!(
                ret.with_nullability_stripped(db.db()),
                kt_str.with_nullability_stripped(db.db())
            );
        }
        other => panic!("expected converted Function1 type, got {other:?}"),
    }
}

#[test]
fn for_call_detects_lambda_and_method_ref_args_and_accumulates_mixed_flags() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun interface KtHook {\n\
             fun onEvent(v: Int): String\n\
         }\n\
         fun helper(v: Int): String = \"\"\n\
         fun caller(x: Int) {\n\
             val a = { n: Int -> \"\" }\n\
             val b = ::helper\n\
             val c = x\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 2, 0);
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let paths = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Path(_)));
    assert_eq!(lambdas.len(), 1);
    assert_eq!(refs.len(), 1);
    assert!(!paths.is_empty());

    let kt_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let err_ty = Type::new_error(db.db());
    let kt_hook = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "KtHook"),
        &[],
        Nullability::NotNull,
    );
    let java_fn = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.util.function", "Function"),
        &[TypeArg::Invariant(kt_int), TypeArg::Invariant(kt_str)],
        Nullability::NotNull,
    );

    // Even with Error arg type, `Expr::Lambda` and `Expr::MethodRef` trigger conversion.
    let via_lambda = ConvertedParameters::for_call(
        &ctx,
        &[kt_int, kt_hook],
        &[kt_int, err_ty],
        &[paths[0], lambdas[0]],
    )
    .expect("lambda arg triggers KtHook conversion");
    assert!(via_lambda.sam);
    assert!(!via_lambda.java_sam);
    assert_eq!(via_lambda.types[0], kt_int);
    assert!(matches!(
        via_lambda.types[1].kind(db.db()),
        TypeKind::Function { .. }
    ));

    // Mixed Kotlin fun interface + Java SAM interface: `java_sam` ORs across positions.
    let mixed = ConvertedParameters::for_call(
        &ctx,
        &[kt_hook, java_fn, kt_str],
        &[err_ty, err_ty, kt_str],
        &[lambdas[0], refs[0], paths[0]],
    )
    .expect("mixed KtHook + Java Function");
    assert!(mixed.sam);
    assert!(mixed.java_sam);
    assert!(matches!(
        mixed.types[0].kind(db.db()),
        TypeKind::Function { .. }
    ));
    assert!(matches!(
        mixed.types[1].kind(db.db()),
        TypeKind::Function { .. }
    ));
    assert_eq!(mixed.types[2], kt_str);

    // Reverse order (Java SAM first, Kotlin fun interface second) keeps `java_sam == true`.
    let reversed = ConvertedParameters::for_call(
        &ctx,
        &[java_fn, kt_hook],
        &[err_ty, err_ty],
        &[refs[0], lambdas[0]],
    )
    .expect("reversed Java Function + KtHook");
    assert!(reversed.sam);
    assert!(reversed.java_sam);
}

#[test]
fn for_call_returns_none_without_truncating_when_params_outnumber_args() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun interface KtHook { fun onEvent(v: Int): String }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 1, 0);
    let kt_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let kt_hook = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "KtHook"),
        &[],
        Nullability::NotNull,
    );
    let fn_arg = fn_ty(db.db(), None, &[kt_int], kt_str, false);

    // More formal parameters than arguments, no parameter converts -> must return None (not truncated).
    assert!(ConvertedParameters::for_call(&ctx, &[kt_int, kt_str], &[kt_int], &[]).is_none());

    // When an earlier parameter converts while trailing parameters have no arg, trailing params are preserved.
    let partial = ConvertedParameters::for_call(&ctx, &[kt_hook, kt_str], &[fn_arg], &[])
        .expect("leading SAM converts while preserving trailing param");
    assert!(partial.sam);
    assert!(!partial.java_sam);
    assert_eq!(partial.types.len(), 2);
    assert!(matches!(
        partial.types[0].kind(db.db()),
        TypeKind::Function { .. }
    ));
    assert_eq!(partial.types[1], kt_str);
}
