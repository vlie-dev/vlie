// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for exact/inexact method-reference arity mismatches (`J08010`, `J08034`),
//! left-to-right fault ordering, neither-void-nor-value-compatible lambdas (`J10007`,
//! `J11003`, `J11002`), varargs SAM expansion, and `callback_shapes_fit` arity edges.

use vlie_diagnostics::DiagnosticKind;
use vlie_inference_candidate_preparation::candidate_diagnostics::{
    callback_shapes_fit, diagnose_call_application,
};
use vlie_inference_context::state::{Applicability, CallArguments, CallSelection, Site};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_type_model::{InferTy, PrimitiveType, TypeArg};

use super::{
    candidates_at_site, diag_kinds, find_call, java_class_ty, java_db, java_generic_ty,
    member_names_for, register_method_ref_site,
};
use crate::common;

#[test]
fn exact_method_ref_arity_mismatch_emits_j08010_and_inexact_emits_j08034() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.BiFunction;\n\
         class Helper {\n\
             static void single(String s) {}\n\
             static int over(String s) { return 0; }\n\
             static int over(Integer i) { return 1; }\n\
         }\n\
         class Host {\n\
             void needZero(Runnable r) {}\n\
             void needTwo(BiFunction<String, String, Integer> fn) {}\n\
             void caller() {\n\
                 needZero(Helper::single);\n\
                 needTwo(Helper::over);\n\
             }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 1, caller_idx);

    let (z_call, z_args) = find_call(&ctx, "needZero");
    register_method_ref_site(&mut ctx, z_args[0], None);
    let z_cands = member_names_for(db.db(), host, "needZero");
    let z_tys = [ctx.error_ty()];
    let z_sel = CallSelection::of_call(&ctx, &z_cands, &z_tys, &z_args, true, None, &[]);
    let z_diag = diagnose_call_application(
        &mut ctx,
        z_call,
        "needZero",
        &z_cands,
        &z_sel,
        &CallArguments {
            exprs: &z_args,
            types: &z_tys,
        },
        None,
    );
    assert_eq!(z_diag.applicability, Applicability::NoneApplies);

    let (t_call, t_args) = find_call(&ctx, "needTwo");
    register_method_ref_site(&mut ctx, t_args[0], None);
    let t_cands = member_names_for(db.db(), host, "needTwo");
    let t_tys = [ctx.error_ty()];
    let t_sel = CallSelection::of_call(&ctx, &t_cands, &t_tys, &t_args, true, None, &[]);
    let t_diag = diagnose_call_application(
        &mut ctx,
        t_call,
        "needTwo",
        &t_cands,
        &t_sel,
        &CallArguments {
            exprs: &t_args,
            types: &t_tys,
        },
        None,
    );
    assert_eq!(t_diag.applicability, Applicability::NoneApplies);

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::MethodReferenceNotApplicable,
            DiagnosticKind::MethodReferenceArityMismatch,
        ]
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "single");
    assert_eq!(ctx.in_progress.diagnostics[1].args[0].as_str(), "over");
    assert_eq!(ctx.in_progress.diagnostics[1].args[1].as_str(), "2");
}

#[test]
fn earlier_fault_wins_between_lambda_arity_and_method_ref_arity() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         class Helper {\n\
             static void over(String s) {}\n\
             static void over(Integer i) {}\n\
         }\n\
         class Host {\n\
             void lambdaFirst(Consumer<String> c, Runnable r) {}\n\
             void mrefFirst(Runnable r, Consumer<String> c) {}\n\
             void caller() {\n\
                 lambdaFirst((a, b) -> {}, Helper::over);\n\
                 mrefFirst(Helper::over, (a, b) -> {});\n\
             }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 1, caller_idx);

    let (lf_call, lf_args) = find_call(&ctx, "lambdaFirst");
    register_method_ref_site(&mut ctx, lf_args[1], None);
    let lf_cands = member_names_for(db.db(), host, "lambdaFirst");
    let lf_tys = [ctx.error_ty(), ctx.error_ty()];
    let lf_sel = CallSelection::of_call(&ctx, &lf_cands, &lf_tys, &lf_args, true, None, &[]);
    let _ = diagnose_call_application(
        &mut ctx,
        lf_call,
        "lambdaFirst",
        &lf_cands,
        &lf_sel,
        &CallArguments {
            exprs: &lf_args,
            types: &lf_tys,
        },
        None,
    );

    let (mf_call, mf_args) = find_call(&ctx, "mrefFirst");
    register_method_ref_site(&mut ctx, mf_args[0], None);
    let mf_cands = member_names_for(db.db(), host, "mrefFirst");
    let mf_tys = [ctx.error_ty(), ctx.error_ty()];
    let mf_sel = CallSelection::of_call(&ctx, &mf_cands, &mf_tys, &mf_args, true, None, &[]);
    let _ = diagnose_call_application(
        &mut ctx,
        mf_call,
        "mrefFirst",
        &mf_cands,
        &mf_sel,
        &CallArguments {
            exprs: &mf_args,
            types: &mf_tys,
        },
        None,
    );

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::LambdaParameterTypesMismatch,
            DiagnosticKind::MethodReferenceArityMismatch,
        ]
    );
}

#[test]
fn neither_compatible_lambda_on_generic_candidate_emits_j11003_and_clears_lone_lambda() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Supplier;\n\
         class Host {\n\
             <T> T compute(Supplier<T> s) { return null; }\n\
             void caller(boolean flag) {\n\
                 compute(() -> { if (flag) return \"a\"; else return; });\n\
             }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "compute");
    let cands = member_names_for(db.db(), host, "compute");
    let arg_tys = [ctx.error_ty()];
    let sel = CallSelection::of_call(&ctx, &cands, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "compute",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::ArgumentTypeMismatch]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].args[3].as_str(),
        "a lambda neither void- nor value-compatible"
    );
    assert!(!ctx.lone_candidate_lambdas.contains(&args[0]));
}

#[test]
fn neither_compatible_lambda_on_overloaded_candidates_emits_j10007_once_and_j11002() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Supplier;\n\
         class Host {\n\
             void run(Supplier<String> s) {}\n\
             void run(Supplier<Integer> s) {}\n\
             void caller(boolean flag) {\n\
                 run(() -> { if (flag) return \"a\"; else return; });\n\
             }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "run");
    let cands = member_names_for(db.db(), host, "run");
    let arg_tys = [ctx.error_ty()];
    let sel = CallSelection::of_call(&ctx, &cands, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "run",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible,
            DiagnosticKind::NoApplicableOverload,
        ]
    );
}

#[test]
fn varargs_candidate_with_lambda_arity_fault_expands_sam_tail() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         class Host {\n\
             void runAll(int n, Consumer<String>... tasks) {}\n\
             void caller() { runAll(1, s -> {}, (a, b) -> {}); }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "runAll");
    let cands = member_names_for(db.db(), host, "runAll");
    let arg_tys = [InferTy::IntLiteral, ctx.error_ty(), ctx.error_ty()];
    let sel = CallSelection::of_call(&ctx, &cands, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "runAll",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::LambdaParameterTypesMismatch]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[2])
    );
}

#[test]
fn callback_shapes_fit_rejects_arity_mismatch_between_params_and_args() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         class Host {\n\
             void run(Consumer<String> c) {}\n\
             void caller() { run(s -> {}); }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (_, args) = find_call(&ctx, "run");
    let cands = candidates_at_site(
        &ctx,
        &member_names_for(db.db(), host, "run"),
        Site::ImplicitSelf,
    );
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let cons_str = java_generic_ty(
        db.db(),
        "java.util.function",
        "Consumer",
        &[TypeArg::Invariant(str_ty)],
    );
    let supp_str = java_generic_ty(
        db.db(),
        "java.util.function",
        "Supplier",
        &[TypeArg::Invariant(str_ty)],
    );
    let int_ty = common::prim_ty(db.db(), PrimitiveType::Int);
    assert!(callback_shapes_fit(&ctx, &cands[0], &[cons_str], &args));
    assert!(!callback_shapes_fit(&ctx, &cands[0], &[int_ty], &args));
    assert!(!callback_shapes_fit(&ctx, &cands[0], &[supp_str], &args));
}
