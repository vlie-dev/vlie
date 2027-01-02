// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`diagnose_kt_mapping_errors`] rules 1–5 (mixing named/positional,
//! disallowed Java named args, unknown/duplicate named args, spreads, and
//! vararg trailing lambdas: `K11004`–`K11009`, `K11011`).

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_mapping_errors;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_type_model::{InferTy, Nullability, TypeArg};

use crate::common::{StubWalk, context_for, fn_ty, resolve_class};

use super::{
    diag_kinds, find_call_named, kt_db, kt_generic_ty, kt_int, kt_string, kt_unit,
    member_candidates, record_arg_tys, top_fn_candidate,
};

#[test]
fn mapping_errors_returns_false_for_java_context() {
    let mut db = kt_db();
    let (kt_sf, kt_file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int) {}\n\
         fun test() { f(1, 2) }\n",
    );
    let (java_sf, _) = db.add_java("package p;\nclass J { void run() { f(1, 2); } }\n");
    db.seal_workspace();
    let kt_ctx = context_for(db.db(), kt_sf, 1, 0);
    let (kt_call, kt_args) = find_call_named(&kt_ctx, "f");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &kt_ctx,
        vec![top_fn_candidate(&kt_ctx, kt_file, 0)],
        kt_call,
        &arg_tys,
        &kt_args,
        &[],
    );

    let mut java_ctx = context_for(db.db(), java_sf, 0, 0);
    let (java_call, java_args) = find_call_named(&java_ctx, "f");
    assert!(!diagnose_kt_mapping_errors::<StubWalk>(
        &mut java_ctx,
        java_call,
        "f",
        &sel,
        &java_args,
        &arg_tys,
    ));
    assert!(java_ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn mapping_errors_returns_false_when_applicable_or_mapped_or_empty() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: String) {}\n\
         fun g(a: Int) {}\n\
         fun test() { f(1); g(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call_f, args_f) = find_call_named(&ctx, "f");
    let (call_g, args_g) = find_call_named(&ctx, "g");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args_f, &arg_tys);
    record_arg_tys(&mut ctx, &args_g, &arg_tys);

    let sel_mapped = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call_f,
        &arg_tys,
        &args_f,
        &[],
    );
    assert!(!diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_f,
        "f",
        &sel_mapped,
        &args_f,
        &arg_tys,
    ));

    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 1)],
        call_g,
        &arg_tys,
        &args_g,
        &[],
    );
    assert!(!diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call_g, "g", &sel_ok, &args_g, &arg_tys,
    ));

    let sel_empty =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![], call_f, &arg_tys, &args_f, &[]);
    assert!(!diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call_f, "f", &sel_empty, &args_f, &arg_tys,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn mapping_errors_reports_k11007_for_mixing_named_and_positional_single_candidate() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: Int) {}\n\
         fun test() { f(b = 1, 2) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );

    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel, &args, &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KMixingNamedAndPositionalArguments]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[1])
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("f")]
    );
}

#[test]
fn mapping_errors_reports_k11007_when_overloads_mix_reordering_and_unknown_name() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: Int) {}\n\
         fun f(x: Int, y: Int) {}\n\
         fun test() { f(b = 1, 2) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel, &args, &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KMixingNamedAndPositionalArguments]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[1])
    );
}

#[test]
fn mapping_errors_falls_through_to_k11003_when_mixing_competes_with_too_many_args() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: Int) {}\n\
         fun f(b: Int) {}\n\
         fun test() { f(b = 1, 2) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel, &args, &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn mapping_errors_reports_k11006_for_named_argument_on_java_callee() {
    let mut db = kt_db();
    db.add_java("package p;\npublic class J { public void m(int x, int y) {} }\n");
    let (sf, _) = db.add_kotlin("package p\nfun test(j: J) { j.m(1, y = 2) }\n");
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "m");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let j = resolve_class(db.db(), "p", "J");
    let cands = member_candidates(&ctx, j, "m");
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "m", &sel, &args, &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KNamedArgumentsNotAllowed]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[1])
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("m")]
    );
}

#[test]
fn mapping_errors_reports_k11004_for_unknown_named_argument_single_and_unanimous() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int) {}\n\
         fun f(a: String) {}\n\
         fun test() { f(bogus = 1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let sel_single = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call,
        "f",
        &sel_single,
        &args,
        &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KUnknownNamedArgument]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("bogus"), SmolStr::new("f")]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );

    ctx.in_progress.diagnostics.clear();
    let sel_multi = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 1),
        ],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel_multi, &args, &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KUnknownNamedArgument]
    );
}

#[test]
fn mapping_errors_reports_k11003_when_overloads_disagree_on_unknown_named_arg() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int) {}\n\
         fun f(bogus: Int, extra: Int) {}\n\
         fun test() { f(bogus = 1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 1),
        ],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel, &args, &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn mapping_errors_reports_k11005_for_argument_passed_twice_and_trailing_lambda() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: Int = 0) {}\n\
         fun f(a: String, c: Int = 0) {}\n\
         fun runBlock(block: () -> Unit) {}\n\
         fun test() { f(1, a = 2); runBlock(block = {}) {} }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 3, 0);
    let (call_f, args_f) = find_call_named(&ctx, "f");
    let int_ty = kt_int(db.db());
    let arg_tys_f = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args_f, &arg_tys_f);

    // Single candidate duplicate arg -> K11005.
    let sel_single = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call_f,
        &arg_tys_f,
        &args_f,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_f,
        "f",
        &sel_single,
        &args_f,
        &arg_tys_f,
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KArgumentPassedTwice]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("a"), SmolStr::new("f")]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args_f[1])
    );

    // Unanimous overloads duplicate arg -> K11005.
    ctx.in_progress.diagnostics.clear();
    let sel_multi = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 1),
        ],
        call_f,
        &arg_tys_f,
        &args_f,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call_f, "f", &sel_multi, &args_f, &arg_tys_f,
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KArgumentPassedTwice]);

    // Trailing lambda already bound -> K11005.
    ctx.in_progress.diagnostics.clear();
    let (call_run, args_run) = find_call_named(&ctx, "runBlock");
    let fn_u = fn_ty(db.db(), None, &[], kt_unit(db.db()), false);
    let arg_tys_run = [InferTy::Resolved(fn_u), InferTy::Resolved(fn_u)];
    record_arg_tys(&mut ctx, &args_run, &arg_tys_run);
    let sel_run = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 2)],
        call_run,
        &arg_tys_run,
        &args_run,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_run,
        "runBlock",
        &sel_run,
        &args_run,
        &arg_tys_run,
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KArgumentPassedTwice]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("block"), SmolStr::new("runBlock")]
    );
}

#[test]
fn mapping_errors_reports_k11008_for_non_vararg_spread_and_falls_through_against_vararg_overload() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Array<String>) {}\n\
         fun f(a: String, b: String) {}\n\
         fun f(x: Int, vararg ys: String) {}\n\
         fun f(x: Int, y: Int, vararg ys: String) {}\n\
         fun test(xs: Array<String>) { f(*xs) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 4, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arr_str = kt_generic_ty(
        db.db(),
        "kotlin",
        "Array",
        &[TypeArg::Invariant(kt_string(db.db(), Nullability::NotNull))],
        Nullability::NotNull,
    );
    let arg_tys = [InferTy::Resolved(arr_str)];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    if let Expr::Spread(inner) = ctx.bwsm.body.exprs[args[0]] {
        ctx.in_progress
            .record_expr(inner, InferTy::Resolved(arr_str));
    }

    // 1. Single non-vararg candidate -> K11008.
    let sel_single = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call,
        "f",
        &sel_single,
        &args,
        &arg_tys,
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KNonVarargSpread]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );

    // 2. Multiple non-vararg candidates (`no_vararg_candidate == true`) -> K11008.
    ctx.in_progress.diagnostics.clear();
    let sel_no_vararg = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 1),
        ],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call,
        "f",
        &sel_no_vararg,
        &args,
        &arg_tys,
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KNonVarargSpread]);

    // 3. All candidates fail with NonVarargSpread even though one has a vararg at index 1 -> K11008.
    ctx.in_progress.diagnostics.clear();
    let sel_all_spread = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 2),
        ],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call,
        "f",
        &sel_all_spread,
        &args,
        &arg_tys,
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KNonVarargSpread]);

    // 4. NonVarargSpread competes with vararg overload failing NoValueForParameter -> K11003!
    ctx.in_progress.diagnostics.clear();
    let sel_mixed = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 3),
        ],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel_mixed, &args, &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn mapping_errors_reports_k11009_at_inner_expr_for_spread_of_nullable_array() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(vararg xs: String) {}\n\
         fun f(vararg xs: Any) {}\n\
         fun f() {}\n\
         fun test(xs: Array<String>?) { f(*xs) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 3, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arr_nullable = kt_generic_ty(
        db.db(),
        "kotlin",
        "Array",
        &[TypeArg::Invariant(kt_string(db.db(), Nullability::NotNull))],
        Nullability::Nullable,
    );
    let arg_tys = [InferTy::Resolved(arr_nullable)];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    let Expr::Spread(inner) = ctx.bwsm.body.exprs[args[0]] else {
        panic!("expected Expr::Spread");
    };
    ctx.in_progress
        .record_expr(inner, InferTy::Resolved(arr_nullable));

    // Single candidate -> K11009 at inner expression range.
    let sel_single = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call,
        "f",
        &sel_single,
        &args,
        &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KSpreadOfNullableArray]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(inner)
    );

    // Unanimous overloads -> K11009.
    ctx.in_progress.diagnostics.clear();
    let sel_unanimous = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 1),
        ],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call,
        "f",
        &sel_unanimous,
        &args,
        &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KSpreadOfNullableArray]
    );

    // Mixed with TooManyArguments -> falls through to K11003.
    ctx.in_progress.diagnostics.clear();
    let sel_mixed = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 2),
        ],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel_mixed, &args, &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn mapping_errors_reports_k11011_for_vararg_trailing_lambda_outside_parentheses() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(vararg blocks: () -> Unit) {}\n\
         fun f(vararg ops: () -> Int) {}\n\
         fun f() {}\n\
         fun test() { f() {} }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 3, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let fn_u = fn_ty(db.db(), None, &[], kt_unit(db.db()), false);
    let arg_tys = [InferTy::Resolved(fn_u)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    // Single candidate -> K11011.
    let sel_single = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call,
        "f",
        &sel_single,
        &args,
        &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KVarargOutsideParentheses]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("blocks"), SmolStr::new("f")]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );

    // Multiple unanimous vararg-outside-parens candidates -> K11011.
    ctx.in_progress.diagnostics.clear();
    let sel_multi = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 1),
        ],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel_multi, &args, &arg_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KVarargOutsideParentheses]
    );

    // Mixed with TooManyArguments -> falls through (lambda arg unjudged -> returns false).
    ctx.in_progress.diagnostics.clear();
    let sel_mixed = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![
            top_fn_candidate(&ctx, file, 0),
            top_fn_candidate(&ctx, file, 2),
        ],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(!diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel_mixed, &args, &arg_tys,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
}
