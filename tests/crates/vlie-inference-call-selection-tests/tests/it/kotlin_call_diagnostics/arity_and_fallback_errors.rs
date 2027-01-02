// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`diagnose_kt_mapping_errors`] rules 6–7 (`K11002` argument-count
//! formatting, `K11003` fallback for non-array spreads and mixed mapping
//! failures, and `UnmappedNamedArguments` suppression).

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_mapping_errors;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, Type};

use crate::common::{StubWalk, context_for, make_candidate, resolve_class};

use super::{
    diag_kinds, find_call_named, kt_db, kt_int, kt_string, kt_unit, member_candidates,
    record_arg_tys, top_fn_candidate,
};

#[test]
fn mapping_errors_formats_k11002_for_named_missing_parameter() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(alpha: Int, beta: Int) {}\n\
         fun test() { f(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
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
        vec![DiagnosticKind::KInvalidArgumentCount]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[
            SmolStr::new("f"),
            SmolStr::new("a value for parameter 'beta'"),
            SmolStr::new("none was"),
        ]
    );
}

#[test]
fn mapping_errors_formats_k11002_for_unnamed_fixed_and_vararg_missing_arguments() {
    let mut db = kt_db();
    db.add_java(
        "package p;\n\
         public class J {\n\
             public void one(int a) {}\n\
             public void two(int a, int b) {}\n\
             public void variadicOne(int a, String... rest) {}\n\
             public void variadicTwo(int a, int b, String... rest) {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(j: J) { j.one(); j.two(1); j.variadicOne(); j.variadicTwo(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let j = resolve_class(db.db(), "p", "J");
    let int_ty = kt_int(db.db());

    // 1 required, 0 supplied -> "1 argument", "0 were".
    let (call_one, args_one) = find_call_named(&ctx, "one");
    let sel_one = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        member_candidates(&ctx, j, "one"),
        call_one,
        &[],
        &args_one,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_one,
        "one",
        &sel_one,
        &args_one,
        &[],
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[
            SmolStr::new("one"),
            SmolStr::new("1 argument"),
            SmolStr::new("0 were"),
        ]
    );

    // 2 required, 1 supplied -> "2 arguments", "1 was".
    ctx.in_progress.diagnostics.clear();
    let (call_two, args_two) = find_call_named(&ctx, "two");
    let arg_tys_two = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args_two, &arg_tys_two);
    let sel_two = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        member_candidates(&ctx, j, "two"),
        call_two,
        &arg_tys_two,
        &args_two,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_two,
        "two",
        &sel_two,
        &args_two,
        &arg_tys_two,
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[
            SmolStr::new("two"),
            SmolStr::new("2 arguments"),
            SmolStr::new("1 was"),
        ]
    );

    // Vararg (1 fixed + vararg), 0 supplied -> "at least 1 argument", "0 were".
    ctx.in_progress.diagnostics.clear();
    let (call_v1, args_v1) = find_call_named(&ctx, "variadicOne");
    let sel_v1 = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        member_candidates(&ctx, j, "variadicOne"),
        call_v1,
        &[],
        &args_v1,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_v1,
        "variadicOne",
        &sel_v1,
        &args_v1,
        &[],
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[
            SmolStr::new("variadicOne"),
            SmolStr::new("at least 1 argument"),
            SmolStr::new("0 were"),
        ]
    );

    // Vararg (2 fixed + vararg), 1 supplied -> "at least 2 arguments", "1 was".
    ctx.in_progress.diagnostics.clear();
    let (call_v2, args_v2) = find_call_named(&ctx, "variadicTwo");
    let arg_tys_v2 = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args_v2, &arg_tys_v2);
    let sel_v2 = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        member_candidates(&ctx, j, "variadicTwo"),
        call_v2,
        &arg_tys_v2,
        &args_v2,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_v2,
        "variadicTwo",
        &sel_v2,
        &args_v2,
        &arg_tys_v2,
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[
            SmolStr::new("variadicTwo"),
            SmolStr::new("at least 2 arguments"),
            SmolStr::new("1 was"),
        ]
    );
}

#[test]
fn mapping_errors_formats_k11002_for_too_many_arguments_with_and_without_defaults() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun exact(a: Int) {}\n\
         fun withDefault(a: Int, b: Int = 1) {}\n\
         fun oneDefault(a: Int = 1) {}\n\
         fun zero() {}\n\
         fun test() { exact(1, 2); withDefault(1, 2, 3); oneDefault(1, 2); zero(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 4, 0);
    let int_ty = kt_int(db.db());

    let (call_e, args_e) = find_call_named(&ctx, "exact");
    let tys_e = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args_e, &tys_e);
    let sel_e = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call_e,
        &tys_e,
        &args_e,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call_e, "exact", &sel_e, &args_e, &tys_e,
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[
            SmolStr::new("exact"),
            SmolStr::new("1 argument"),
            SmolStr::new("2 were"),
        ]
    );

    ctx.in_progress.diagnostics.clear();
    let (call_d, args_d) = find_call_named(&ctx, "withDefault");
    let tys_d = [
        InferTy::Resolved(int_ty),
        InferTy::Resolved(int_ty),
        InferTy::Resolved(int_ty),
    ];
    record_arg_tys(&mut ctx, &args_d, &tys_d);
    let sel_d = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 1)],
        call_d,
        &tys_d,
        &args_d,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_d,
        "withDefault",
        &sel_d,
        &args_d,
        &tys_d,
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[
            SmolStr::new("withDefault"),
            SmolStr::new("at most 2 arguments"),
            SmolStr::new("3 were"),
        ]
    );

    ctx.in_progress.diagnostics.clear();
    let (call_od, args_od) = find_call_named(&ctx, "oneDefault");
    let tys_od = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args_od, &tys_od);
    let sel_od = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 2)],
        call_od,
        &tys_od,
        &args_od,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_od,
        "oneDefault",
        &sel_od,
        &args_od,
        &tys_od,
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[
            SmolStr::new("oneDefault"),
            SmolStr::new("at most 1 argument"),
            SmolStr::new("2 were"),
        ]
    );

    ctx.in_progress.diagnostics.clear();
    let (call_z, args_z) = find_call_named(&ctx, "zero");
    let tys_z = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args_z, &tys_z);
    let sel_z = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 3)],
        call_z,
        &tys_z,
        &args_z,
        &[],
    );
    assert!(diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call_z, "zero", &sel_z, &args_z, &tys_z,
    ));
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[
            SmolStr::new("zero"),
            SmolStr::new("0 arguments"),
            SmolStr::new("1 was"),
        ]
    );
}

#[test]
fn mapping_errors_reports_k11002_when_all_overloads_fail_argument_count() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f() {}\n\
         fun f(a: Int, b: Int) {}\n\
         fun test() { f(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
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
        vec![DiagnosticKind::KInvalidArgumentCount]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(call)
    );
}

#[test]
fn mapping_errors_reports_k11003_for_spread_of_non_array_and_suppresses_when_unjudged() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(vararg xs: String) {}\n\
         fun test(s: String) { f(*s) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let str_ty = kt_string(db.db(), Nullability::NotNull);
    let arg_tys = [InferTy::Resolved(str_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    let Expr::Spread(inner) = ctx.bwsm.body.exprs[args[0]] else {
        panic!("expected Expr::Spread");
    };
    ctx.in_progress
        .record_expr(inner, InferTy::Resolved(str_ty));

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
        vec![DiagnosticKind::KInapplicableCandidate]
    );

    ctx.in_progress.diagnostics.clear();
    let err_tys = [InferTy::Resolved(Type::new_error(db.db()))];
    assert!(!diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "f", &sel, &args, &err_tys,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn mapping_errors_returns_false_for_unmapped_named_arguments_on_non_java_callee() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin("package p\nfun test(cb: (Int) -> Unit) { cb(x = 1) }\n");
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "cb");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let cand = make_candidate(ResolvedName::Error, "cb", vec![int_ty], kt_unit(db.db()));
    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![cand], call, &arg_tys, &args, &[]);

    assert!(!diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx, call, "cb", &sel, &args, &arg_tys,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
}
