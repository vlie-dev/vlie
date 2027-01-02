// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for SAM constructor type resolution, expected-type propagation,
//! recovery, and lowering-fact recording in `infer_sam_constructor_call`.

use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::java_nullability_sam::infer_sam_constructor_call;
use vlie_inference_context::context::Expected;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg};

use crate::common::{applied_ty, fn_ty, resolve_class};

use super::{
    base_sam_db, find_call, find_lambda, find_local, host_ctx, kt_ty, named_type_ref, set_versions,
    supplier_ty,
};

fn resolution_fixture() -> (vlie_salsa::TestDb, vlie_salsa::SourceFile) {
    let mut db = base_sam_db();
    let (sf, _) = db.add_kotlin(
        "package samres\n\
         import java.util.function.Supplier\n\
         class Host {\n\
             fun test(x: String?) {\n\
                 Supplier { x }\n\
             }\n\
             fun testTwo(x: String?) {\n\
                 Supplier(x, x)\n\
             }\n\
             fun testZero() {\n\
                 Supplier()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

#[test]
fn explicit_type_args_build_not_null_applied_sam_and_ignore_expected_class() {
    let (db, sf) = resolution_fixture();
    let mut ctx = host_ctx(&db, sf, "samres", "Host", "test");
    let call_id = find_call(&ctx);
    let lambda_id = find_lambda(&ctx);
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    let str_q = kt_ty(&db, "String", Nullability::Nullable);
    let int_nn = kt_ty(&db, "Int", Nullability::NotNull);

    // Push a conflicting expected type `Supplier<Int>` to verify explicit type args win.
    ctx.push_expected(Expected::Type(InferTy::Resolved(supplier_ty(
        &db,
        int_nn,
        Nullability::NotNull,
    ))));

    let raw_class = InferTy::Resolved(applied_ty(db.db(), sup_tid, &[], Nullability::NotNull));
    let explicit_nn = [named_type_ref("String", Nullability::NotNull)];
    let res = infer_sam_constructor_call(
        &mut ctx,
        call_id,
        sup_tid,
        raw_class.clone(),
        &explicit_nn,
        &[lambda_id],
    );
    assert_eq!(
        res,
        InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull))
    );

    // Explicit nullable type argument `Supplier<String?>` preserves arg nullability with NotNull outer.
    let explicit_q = [named_type_ref("String", Nullability::Nullable)];
    let res_q = infer_sam_constructor_call(
        &mut ctx,
        call_id,
        sup_tid,
        raw_class,
        &explicit_q,
        &[lambda_id],
    );
    assert_eq!(
        res_q,
        InferTy::Resolved(supplier_ty(&db, str_q, Nullability::NotNull))
    );
}

#[test]
fn inferred_class_takes_precedence_over_expected_when_no_flexibility_mismatch() {
    let (db, sf) = resolution_fixture();
    let mut ctx = host_ctx(&db, sf, "samres", "Host", "test");
    let call_id = find_call(&ctx);
    let lambda_id = find_lambda(&ctx);
    let local_x = find_local(&ctx);
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    let any_nn = kt_ty(&db, "Any", Nullability::NotNull);

    // Record lambda return as non-null `String` so flexibility check sees no mismatch.
    ctx.in_progress
        .record_expr(local_x, InferTy::Resolved(str_nn));

    let expected_any = supplier_ty(&db, any_nn, Nullability::NotNull);
    ctx.push_expected(Expected::Type(InferTy::Resolved(expected_any)));

    let solved_str = InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull));
    let res = infer_sam_constructor_call(
        &mut ctx,
        call_id,
        sup_tid,
        solved_str.clone(),
        &[],
        &[lambda_id],
    );
    assert_eq!(res, solved_str);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn expected_class_supplies_type_when_class_is_raw_var_or_other_and_strips_top_nullability() {
    let (db, sf) = resolution_fixture();
    let mut ctx = host_ctx(&db, sf, "samres", "Host", "test");
    let call_id = find_call(&ctx);
    let lambda_id = find_lambda(&ctx);
    let local_x = find_local(&ctx);
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    ctx.in_progress
        .record_expr(local_x, InferTy::Resolved(str_nn));

    // Expected `Supplier<String>?` is stripped to `Supplier<String>` (NotNull) via Var shallow_resolve.
    let expected_var = ctx.table.fresh_var();
    ctx.table.unify(
        db.db(),
        expected_var.clone(),
        InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::Nullable)),
    );
    ctx.push_expected(Expected::Type(expected_var));

    let raw_sup = InferTy::Resolved(applied_ty(db.db(), sup_tid, &[], Nullability::NotNull));
    let expected_nn = InferTy::Resolved(supplier_ty(&db, str_nn, Nullability::NotNull));
    assert_eq!(
        infer_sam_constructor_call(&mut ctx, call_id, sup_tid, raw_sup, &[], &[lambda_id]),
        expected_nn
    );

    // Unsolved Var `class` also adopts `expected_class`.
    let class_var = ctx.table.fresh_var();
    assert_eq!(
        infer_sam_constructor_call(&mut ctx, call_id, sup_tid, class_var, &[], &[lambda_id]),
        expected_nn
    );

    // Unrelated expected class (e.g. `Any`) or raw expected `Supplier` is ignored -> falls back to `class`.
    ctx.pop_expected();
    let any_ty = kt_ty(&db, "Any", Nullability::NotNull);
    ctx.push_expected(Expected::Type(InferTy::Resolved(any_ty)));
    let fallback_var = ctx.table.fresh_var();
    assert_eq!(
        infer_sam_constructor_call(
            &mut ctx,
            call_id,
            sup_tid,
            fallback_var.clone(),
            &[],
            &[lambda_id]
        ),
        fallback_var
    );

    ctx.pop_expected();
    let raw_expected = applied_ty(db.db(), sup_tid, &[], Nullability::NotNull);
    ctx.push_expected(Expected::Type(InferTy::Resolved(raw_expected)));
    let fallback_err = InferTy::Resolved(Type::new_error(db.db()));
    assert_eq!(
        infer_sam_constructor_call(
            &mut ctx,
            call_id,
            sup_tid,
            fallback_err.clone(),
            &[],
            &[lambda_id]
        ),
        fallback_err
    );
}

#[test]
fn flexibility_mismatch_recovers_sam_class_to_expected_even_when_reporting_is_off() {
    let (mut db, sf) = resolution_fixture();
    // Compiler 2.0.10 predates `SamConstructorResult` (2.0.20) so no diagnostic is emitted,
    // yet `check_sam_constructor_flexibility` still detects mismatch and recovers `sam_class`.
    set_versions(
        &mut db,
        TargetVersions {
            kotlin: KotlinVersion::V2_0,
            kotlin_compiler: Some(KotlinCompilerVersion::new(2, 0, 10)),
            ..TargetVersions::default()
        },
    );
    let mut ctx = host_ctx(&db, sf, "samres", "Host", "test");
    let call_id = find_call(&ctx);
    let lambda_id = find_lambda(&ctx);
    let local_x = find_local(&ctx);
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    let str_q = kt_ty(&db, "String", Nullability::Nullable);

    ctx.in_progress
        .record_expr(local_x, InferTy::Resolved(str_q));
    let expected_nn = supplier_ty(&db, str_nn, Nullability::NotNull);
    ctx.push_expected(Expected::Type(InferTy::Resolved(expected_nn)));

    // `class` was inferred as `Supplier<String?>`, but expected is `Supplier<String>`.
    let solved_nullable = InferTy::Resolved(supplier_ty(&db, str_q, Nullability::NotNull));
    let res = infer_sam_constructor_call(
        &mut ctx,
        call_id,
        sup_tid,
        solved_nullable,
        &[],
        &[lambda_id],
    );
    assert_eq!(res, InferTy::Resolved(expected_nn));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Now at Kotlin 2.1, recovery ALSO emits KNullabilityMismatch (K12001).
    let (mut db2, sf2) = resolution_fixture();
    set_versions(
        &mut db2,
        TargetVersions {
            kotlin: KotlinVersion::V2_1,
            ..TargetVersions::default()
        },
    );
    let mut ctx2 = host_ctx(&db2, sf2, "samres", "Host", "test");
    let call2 = find_call(&ctx2);
    let lambda2 = find_lambda(&ctx2);
    let local_x2 = find_local(&ctx2);
    let sup_tid2 = resolve_class(db2.db(), "java.util.function", "Supplier");
    let str_nn2 = kt_ty(&db2, "String", Nullability::NotNull);
    let str_q2 = kt_ty(&db2, "String", Nullability::Nullable);
    ctx2.in_progress
        .record_expr(local_x2, InferTy::Resolved(str_q2));
    let expected_nn2 = supplier_ty(&db2, str_nn2, Nullability::NotNull);
    ctx2.push_expected(Expected::Type(InferTy::Resolved(expected_nn2)));
    let solved_q2 = InferTy::Resolved(supplier_ty(&db2, str_q2, Nullability::NotNull));
    let res2 = infer_sam_constructor_call(&mut ctx2, call2, sup_tid2, solved_q2, &[], &[lambda2]);
    assert_eq!(res2, InferTy::Resolved(expected_nn2));
    assert_eq!(ctx2.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx2.in_progress.diagnostics[0].kind,
        DiagnosticKind::KNullabilityMismatch
    );
}

#[test]
fn lowering_facts_record_functional_target_and_sam_conversion_only_when_applicable() {
    let (db, sf) = resolution_fixture();
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let not_sam_tid = resolve_class(db.db(), "java.util.function", "NotSam");
    let str_nn = kt_ty(&db, "String", Nullability::NotNull);
    let sam_ty = supplier_ty(&db, str_nn, Nullability::NotNull);
    let arg_fn_ty = fn_ty(db.db(), None, &[], str_nn, false);

    // Case 1: record_lowering_facts == false -> nothing recorded.
    let mut ctx_off = host_ctx(&db, sf, "samres", "Host", "test");
    let call_off = find_call(&ctx_off);
    let lambda_off = find_lambda(&ctx_off);
    ctx_off
        .in_progress
        .record_expr(lambda_off, InferTy::Resolved(arg_fn_ty));
    let _ = infer_sam_constructor_call(
        &mut ctx_off,
        call_off,
        sup_tid,
        InferTy::Resolved(sam_ty),
        &[],
        &[lambda_off],
    );
    assert!(ctx_off.functional_targets.is_empty());
    assert!(ctx_off.sam_conversions.is_empty());

    // Case 2: record_lowering_facts == true with Resolved arg type -> records both maps.
    let mut ctx_on = host_ctx(&db, sf, "samres", "Host", "test");
    ctx_on.record_lowering_facts = true;
    let call_on = find_call(&ctx_on);
    let lambda_on = find_lambda(&ctx_on);
    let local_x = find_local(&ctx_on);
    ctx_on
        .in_progress
        .record_expr(local_x, InferTy::Resolved(str_nn));
    ctx_on
        .in_progress
        .record_expr(lambda_on, InferTy::Resolved(arg_fn_ty));
    let _ = infer_sam_constructor_call(
        &mut ctx_on,
        call_on,
        sup_tid,
        InferTy::Resolved(sam_ty),
        &[],
        &[lambda_on],
    );
    assert_eq!(ctx_on.functional_targets.get(&lambda_on), Some(&sam_ty));
    assert_eq!(
        ctx_on.sam_conversions.get(&lambda_on),
        Some(&(arg_fn_ty, sam_ty))
    );

    // Case 3: record_lowering_facts == true with unsolved Var arg type -> functional_targets only.
    let mut ctx_var = host_ctx(&db, sf, "samres", "Host", "test");
    ctx_var.record_lowering_facts = true;
    let call_var = find_call(&ctx_var);
    let lambda_var = find_lambda(&ctx_var);
    let v = ctx_var.table.fresh_var();
    ctx_var.in_progress.record_expr(lambda_var, v);
    let _ = infer_sam_constructor_call(
        &mut ctx_var,
        call_var,
        sup_tid,
        InferTy::Resolved(sam_ty),
        &[],
        &[lambda_var],
    );
    assert_eq!(ctx_var.functional_targets.get(&lambda_var), Some(&sam_ty));
    assert!(!ctx_var.sam_conversions.contains_key(&lambda_var));

    // Case 4: Non-functional interface (`NotSam`) -> records neither.
    let mut ctx_ns = host_ctx(&db, sf, "samres", "Host", "test");
    ctx_ns.record_lowering_facts = true;
    let call_ns = find_call(&ctx_ns);
    let lambda_ns = find_lambda(&ctx_ns);
    ctx_ns
        .in_progress
        .record_expr(lambda_ns, InferTy::Resolved(arg_fn_ty));
    let not_sam_ty = applied_ty(
        db.db(),
        not_sam_tid,
        &[TypeArg::Invariant(str_nn)],
        Nullability::NotNull,
    );
    let _ = infer_sam_constructor_call(
        &mut ctx_ns,
        call_ns,
        not_sam_tid,
        InferTy::Resolved(not_sam_ty),
        &[],
        &[lambda_ns],
    );
    assert!(ctx_ns.functional_targets.is_empty());
    assert!(ctx_ns.sam_conversions.is_empty());

    // Case 5: Zero or two arguments -> records neither.
    let mut ctx_two = host_ctx(&db, sf, "samres", "Host", "testTwo");
    ctx_two.record_lowering_facts = true;
    let call_two = find_call(&ctx_two);
    let args_two: Vec<_> = match &ctx_two.bwsm.body.exprs[call_two] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => panic!("expected call"),
    };
    let _ = infer_sam_constructor_call(
        &mut ctx_two,
        call_two,
        sup_tid,
        InferTy::Resolved(sam_ty),
        &[],
        &args_two,
    );
    assert!(ctx_two.functional_targets.is_empty());

    let mut ctx_zero = host_ctx(&db, sf, "samres", "Host", "testZero");
    ctx_zero.record_lowering_facts = true;
    let call_zero = find_call(&ctx_zero);
    let _ = infer_sam_constructor_call(
        &mut ctx_zero,
        call_zero,
        sup_tid,
        InferTy::Resolved(sam_ty),
        &[],
        &[],
    );
    assert!(ctx_zero.functional_targets.is_empty());
}
