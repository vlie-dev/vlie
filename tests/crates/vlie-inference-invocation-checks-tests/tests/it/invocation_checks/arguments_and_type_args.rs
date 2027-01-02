// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for argument diagnostics, varargs element accessibility, and
//! explicit type argument resolution in `invocation_checks`.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_invocation_checks::invocation_checks::{
    check_varargs_element_accessible, diagnose_inferred_candidate_argument,
    explicit_type_arg_types, explicit_type_args_at, report_lambda_arity_fault,
    report_rejected_argument,
};
use vlie_item_tree::{Name, TypeRef};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{CompilerOptions, JavacOptions, TestDb};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use crate::common::{
    add_java_lang_stubs, applied_ty, context_for, find_all_exprs, find_expr, make_candidate,
    member_index_named, resolve_class,
};

fn enable_verbose_diags(db: &mut TestDb) {
    let args = vec!["-Xdiags:verbose".to_string()];
    let options = CompilerOptions::new(
        db.db(),
        Default::default(),
        Default::default(),
        Arc::new(JavacOptions::parse(&args)),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(options);
}

fn java_int<'db>(db: &'db dyn vlie_salsa::Db) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    )
}

fn java_string<'db>(db: &'db dyn vlie_salsa::Db) -> Type<'db> {
    applied_ty(
        db,
        resolve_class(db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    )
}

fn java_array<'db>(db: &'db dyn vlie_salsa::Db, elem: Type<'db>) -> Type<'db> {
    Type::new(db, TypeKind::Array(elem), Nullability::Unknown)
}

// ── check_varargs_element_accessible ───────────────────────────────────────

#[test]
fn check_varargs_element_accessible_reports_j11014_for_hidden_single_and_multidim_arrays() {
    let (mut db, sf) = TestDb::single_java(
        "package caller;\n\
         class Use {\n\
             void m() {\n\
                 target();\n\
             }\n\
             void target() {}\n\
         }",
    );
    db.add_java(
        "package other;\n\
         class PackagePrivate {}\n\
         public class PublicElem {}\n",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let db_ref = ctx.db;
    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let use_id = resolve_class(db_ref, "caller", "Use");
    let hidden_id = resolve_class(db_ref, "other", "PackagePrivate");
    let public_id = resolve_class(db_ref, "other", "PublicElem");
    let hidden_ty = applied_ty(db_ref, hidden_id, &[], Nullability::Unknown);
    let public_ty = applied_ty(db_ref, public_id, &[], Nullability::Unknown);
    let int_ty = java_int(db_ref);
    let unit_ty = Type::new(db_ref, TypeKind::Unit, Nullability::NotNull);

    let int_arr = java_array(db_ref, int_ty);
    let public_arr = java_array(db_ref, public_ty);
    let hidden_arr = java_array(db_ref, hidden_ty);
    let nested = java_array(db_ref, hidden_arr);

    let cand_with = |param| {
        let mut c = make_candidate(
            ResolvedName::Member {
                owner: use_id,
                member_index: 1,
            },
            "varMethod",
            vec![param],
            unit_ty,
        );
        c.varargs = true;
        c
    };

    // Non-array, primitive array, and public class array stay silent.
    check_varargs_element_accessible(&mut ctx, call, "varMethod", &cand_with(int_ty));
    check_varargs_element_accessible(&mut ctx, call, "varMethod", &cand_with(int_arr));
    check_varargs_element_accessible(&mut ctx, call, "varMethod", &cand_with(public_arr));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Single-dimensional array of inaccessible package-private class emits J11014.
    check_varargs_element_accessible(&mut ctx, call, "varMethod", &cand_with(hidden_arr));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::InaccessibleVarargsType);
    assert_eq!(diag.range, ctx.invocation_range(call));
    assert_eq!(
        diag.args.as_ref(),
        &[SmolStr::new("PackagePrivate"), SmolStr::new("varMethod")]
    );

    // Multi-dimensional array unwraps to the same inaccessible element class and emits J11014.
    check_varargs_element_accessible(&mut ctx, call, "varMethod", &cand_with(nested));
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::InaccessibleVarargsType
    );
}

// ── explicit_type_arg_types & explicit_type_args_at ────────────────────────

#[test]
fn explicit_type_arg_types_and_at_resolve_written_type_arguments_in_body_scope() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             <A, B> void f() {}\n\
             void m() {\n\
                 this.<String, Integer>f();\n\
                 this.f();\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 1);

    let calls = find_all_exprs(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 2);
    let string_id = resolve_class(ctx.db, "java.lang", "String");
    let integer_id = resolve_class(ctx.db, "java.lang", "Integer");

    let resolved = explicit_type_args_at(&ctx, calls[0]);
    assert_eq!(resolved.len(), 2);
    assert!(matches!(
        resolved[0].kind(ctx.db),
        TypeKind::Applied { base, .. } if *base == string_id
    ));
    assert!(matches!(
        resolved[1].kind(ctx.db),
        TypeKind::Applied { base, .. } if *base == integer_id
    ));
    assert!(explicit_type_args_at(&ctx, calls[1]).is_empty());

    // Direct explicit_type_arg_types with a mix of known and unknown TypeRefs.
    let refs = [
        TypeRef::named([], Name::new("String")),
        TypeRef::named([], Name::new("NoSuchType")),
    ];
    let direct = explicit_type_arg_types(&ctx, &refs, ctx.expr_position(calls[0]));
    assert_eq!(direct.len(), 2);
    assert!(matches!(
        direct[0].kind(ctx.db),
        TypeKind::Applied { base, .. } if *base == string_id
    ));
    assert!(direct[1].has_error(ctx.db));
}

// ── diagnose_inferred_candidate_argument ───────────────────────────────────

#[test]
fn diagnose_inferred_candidate_argument_checks_fixed_arity_concrete_params_only() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             <T> void f(T a, String b) {}\n\
             void m(int x) {\n\
                 f(x, x);\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("expected call");
    };
    let args: Vec<_> = args.to_vec();
    let c_id = resolve_class(ctx.db, "", "C");
    let f_idx = member_index_named(ctx.db, c_id, "f");
    let int_ty = java_int(ctx.db);
    let string_ty = java_string(ctx.db);
    let unit_ty = Type::new(ctx.db, TypeKind::Unit, Nullability::NotNull);
    let t_param = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: c_id,
            index: 0,
        },
        Nullability::Unknown,
    );

    let cand = make_candidate(
        ResolvedName::Member {
            owner: c_id,
            member_index: f_idx,
        },
        "f",
        vec![t_param, string_ty],
        unit_ty,
    );

    // Arity mismatch (too few or too many) returns false without emitting diagnostics.
    assert!(!diagnose_inferred_candidate_argument(
        &mut ctx,
        call,
        "f",
        &cand,
        &args[..1],
        &[int_ty],
        |_| true,
    ));
    assert!(!diagnose_inferred_candidate_argument(
        &mut ctx,
        call,
        "f",
        &cand,
        &args,
        &[int_ty, string_ty, int_ty],
        |_| true,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // When `concrete` excludes the mismatching param, returns false.
    assert!(!diagnose_inferred_candidate_argument(
        &mut ctx,
        call,
        "f",
        &cand,
        &args,
        &[int_ty, int_ty],
        |_| false,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // When all concrete params are assignable, returns false.
    let db_ref = ctx.db;
    assert!(!diagnose_inferred_candidate_argument(
        &mut ctx,
        call,
        "f",
        &cand,
        &args,
        &[int_ty, string_ty],
        |ty| !matches!(ty.kind(db_ref), TypeKind::TypeParam { .. }),
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // When concrete param 2 (`String`) rejects `int`, emits J11003 ArgumentTypeMismatch and returns true.
    assert!(diagnose_inferred_candidate_argument(
        &mut ctx,
        call,
        "f",
        &cand,
        &args,
        &[int_ty, int_ty],
        |ty| !matches!(ty.kind(db_ref), TypeKind::TypeParam { .. }),
    ));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::ArgumentTypeMismatch
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[1])
    );
}

#[test]
fn diagnose_inferred_candidate_argument_handles_varargs_fixed_array_and_element_mismatch() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void v(int a, String... xs) {}\n\
             void m(int a, String[] arr) {\n\
                 v(a, arr);\n\
                 v(a, \"ok\", a);\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let calls = find_all_exprs(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 2);
    let Expr::Call { args: args0, .. } = &ctx.bwsm.body.exprs[calls[0]] else {
        panic!("expected call 0");
    };
    let args0: Vec<_> = args0.to_vec();
    let Expr::Call { args: args1, .. } = &ctx.bwsm.body.exprs[calls[1]] else {
        panic!("expected call 1");
    };
    let args1: Vec<_> = args1.to_vec();

    let c_id = resolve_class(ctx.db, "", "C");
    let v_idx = member_index_named(ctx.db, c_id, "v");
    let int_ty = java_int(ctx.db);
    let string_ty = java_string(ctx.db);
    let str_arr_ty = java_array(ctx.db, string_ty);
    let unit_ty = Type::new(ctx.db, TypeKind::Unit, Nullability::NotNull);

    let mut cand = make_candidate(
        ResolvedName::Member {
            owner: c_id,
            member_index: v_idx,
        },
        "v",
        vec![int_ty, str_arr_ty],
        unit_ty,
    );
    cand.varargs = true;

    // Lone trailing argument assignable to `String[]` invokes by fixed arity -> no varargs error.
    assert!(!diagnose_inferred_candidate_argument(
        &mut ctx,
        calls[0],
        "v",
        &cand,
        &args0,
        &[int_ty, str_arr_ty],
        |_| true,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Zero varargs arguments (only fixed arg) -> ok.
    assert!(!diagnose_inferred_candidate_argument(
        &mut ctx,
        calls[0],
        "v",
        &cand,
        &args0[..1],
        &[int_ty],
        |_| true,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Non-concrete varargs element skips check.
    assert!(!diagnose_inferred_candidate_argument(
        &mut ctx,
        calls[1],
        "v",
        &cand,
        &args1,
        &[int_ty, string_ty, int_ty],
        |ty| ty != string_ty,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Concrete varargs element rejects trailing `int` -> emits varargs mismatch and returns true.
    assert!(diagnose_inferred_candidate_argument(
        &mut ctx,
        calls[1],
        "v",
        &cand,
        &args1,
        &[int_ty, string_ty, int_ty],
        |_| true,
    ));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::VarargsArgumentMismatch
    );
}

// ── report_rejected_argument & report_lambda_arity_fault ───────────────────

#[test]
fn report_rejected_argument_uses_argument_range_in_compact_mode_and_skips_error_param() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void f(String s) {}\n\
             void m(int x) {\n\
                 f(x);\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("expected call");
    };
    let args: Vec<_> = args.to_vec();
    let int_ty = java_int(ctx.db);
    let string_ty = java_string(ctx.db);

    // Error parameter type stays silent.
    let err_ty = Type::new_error(ctx.db);
    report_rejected_argument(&mut ctx, call, "f", &args, &[int_ty], 0, err_ty);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Compact mode anchors on the rejected argument expression.
    report_rejected_argument(&mut ctx, call, "f", &args, &[int_ty], 0, string_ty);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::ArgumentTypeMismatch);
    assert_eq!(diag.range, ctx.expr_diagnostic_range(args[0]));
    assert_eq!(diag.args[0], SmolStr::new("1"));
    assert_eq!(diag.args[1], SmolStr::new("f"));
    assert_eq!(diag.args[2], SmolStr::new("String"));
    assert_eq!(diag.args[3], SmolStr::new("int"));

    // Out-of-bounds `args` index falls back to invocation range without panicking.
    report_rejected_argument(&mut ctx, call, "f", &[], &[int_ty], 0, string_ty);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[1].range,
        ctx.invocation_range(call)
    );
}

#[test]
fn report_rejected_argument_uses_invocation_or_creation_head_range_in_verbose_mode() {
    let (mut db, sf) = TestDb::single_java(
        "class Box { Box(String s) {} }\n\
         class C {\n\
             void f(String s) {}\n\
             void m(int x) {\n\
                 f(x);\n\
                 new Box(x);\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    enable_verbose_diags(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 1);

    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let new_expr = find_expr(&ctx, |e| matches!(e, Expr::New { .. }));
    let Expr::Call {
        args: call_args, ..
    } = &ctx.bwsm.body.exprs[call]
    else {
        panic!("expected call");
    };
    let call_args: Vec<_> = call_args.to_vec();
    let Expr::New { args: new_args, .. } = &ctx.bwsm.body.exprs[new_expr] else {
        panic!("expected new");
    };
    let new_args: Vec<_> = new_args.to_vec();

    let int_ty = java_int(ctx.db);
    let string_ty = java_string(ctx.db);

    report_rejected_argument(&mut ctx, call, "f", &call_args, &[int_ty], 0, string_ty);
    report_rejected_argument(
        &mut ctx,
        new_expr,
        "<init>",
        &new_args,
        &[int_ty],
        0,
        string_ty,
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.invocation_range(call)
    );
    assert_eq!(
        ctx.in_progress.diagnostics[1].range,
        ctx.creation_head_range(new_expr)
    );
}

#[test]
fn report_lambda_arity_fault_covers_compact_verbose_lone_and_multi_candidate_modes() {
    // 1. Compact mode emits LambdaParameterTypesMismatch anchored on the lambda argument.
    let (mut db_compact, sf_compact) = TestDb::single_java(
        "interface Fn { void run(int a); }\n\
         class C {\n\
             void f(Fn fn) {}\n\
             void m() {\n\
                 f((a, b) -> {});\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db_compact);
    db_compact.seal_workspace();
    let mut ctx_compact = context_for(db_compact.db(), sf_compact, 1, 1);

    let call_c = find_expr(&ctx_compact, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args: args_c, .. } = &ctx_compact.bwsm.body.exprs[call_c] else {
        panic!("expected call");
    };
    let args_c: Vec<_> = args_c.to_vec();
    let fn_ty_c = applied_ty(
        ctx_compact.db,
        resolve_class(ctx_compact.db, "", "Fn"),
        &[],
        Nullability::Unknown,
    );
    let err_ty_c = Type::new_error(ctx_compact.db);
    report_lambda_arity_fault(
        &mut ctx_compact,
        call_c,
        "f",
        true,
        &args_c,
        &[err_ty_c],
        (0, fn_ty_c),
    );
    assert_eq!(ctx_compact.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx_compact.in_progress.diagnostics[0].kind,
        DiagnosticKind::LambdaParameterTypesMismatch
    );
    assert_eq!(
        ctx_compact.in_progress.diagnostics[0].range,
        ctx_compact.expr_diagnostic_range(args_c[0])
    );

    // 2. Verbose mode: `!lone` emits NoApplicableOverload; `lone` emits ArgumentTypeMismatch
    //    with the lambda parameter count on Call and on New.
    let (mut db_verbose, sf_verbose) = TestDb::single_java(
        "interface Fn { void run(int a); }\n\
         class Box { Box(Fn fn) {} }\n\
         class C {\n\
             void f(Fn fn) {}\n\
             void m() {\n\
                 f((a, b) -> {});\n\
                 new Box((a, b, c) -> {});\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db_verbose);
    enable_verbose_diags(&mut db_verbose);
    db_verbose.seal_workspace();
    let mut ctx_v = context_for(db_verbose.db(), sf_verbose, 2, 1);

    let call_v = find_expr(&ctx_v, |e| matches!(e, Expr::Call { .. }));
    let new_v = find_expr(&ctx_v, |e| matches!(e, Expr::New { .. }));
    let Expr::Call { args: c_args, .. } = &ctx_v.bwsm.body.exprs[call_v] else {
        panic!("expected call");
    };
    let c_args: Vec<_> = c_args.to_vec();
    let Expr::New { args: n_args, .. } = &ctx_v.bwsm.body.exprs[new_v] else {
        panic!("expected new");
    };
    let n_args: Vec<_> = n_args.to_vec();
    let fn_ty_v = applied_ty(
        ctx_v.db,
        resolve_class(ctx_v.db, "", "Fn"),
        &[],
        Nullability::Unknown,
    );
    let err_ty_v = Type::new_error(ctx_v.db);

    report_lambda_arity_fault(
        &mut ctx_v,
        call_v,
        "f",
        false,
        &c_args,
        &[err_ty_v],
        (0, fn_ty_v),
    );
    report_lambda_arity_fault(
        &mut ctx_v,
        call_v,
        "f",
        true,
        &c_args,
        &[err_ty_v],
        (0, fn_ty_v),
    );
    report_lambda_arity_fault(
        &mut ctx_v,
        new_v,
        "<init>",
        true,
        &n_args,
        &[err_ty_v],
        (0, fn_ty_v),
    );

    assert_eq!(ctx_v.in_progress.diagnostics.len(), 3);
    assert_eq!(
        ctx_v.in_progress.diagnostics[0].kind,
        DiagnosticKind::NoApplicableOverload
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[1].kind,
        DiagnosticKind::ArgumentTypeMismatch
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[1].range,
        ctx_v.invocation_range(call_v)
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[1].args[3],
        SmolStr::new("a lambda taking 2 parameter(s)")
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[2].kind,
        DiagnosticKind::ArgumentTypeMismatch
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[2].range,
        ctx_v.creation_head_range(new_v)
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[2].args[3],
        SmolStr::new("a lambda taking 3 parameter(s)")
    );
}
