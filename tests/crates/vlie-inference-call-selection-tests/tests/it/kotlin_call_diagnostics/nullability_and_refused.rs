// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`diagnose_kt_nullability_arg_errors`] and [`diagnose_refused_java_named_arguments`].

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_inference_call_selection::kotlin_call_diagnostics::{
    diagnose_kt_nullability_arg_errors, diagnose_refused_java_named_arguments,
};
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeKind};

use crate::common::{
    StubWalk, context_for, make_candidate, make_own_type_params, member_index_named, resolve_class,
};

use super::{
    diag_kinds, find_call_named, kt_any, kt_db, kt_int, kt_string, kt_ty, kt_unit, record_arg_tys,
    top_fn_candidate,
};

#[test]
fn nullability_arg_errors_returns_false_for_java_context_or_applicable_or_multi_mapped() {
    let mut db = kt_db();
    let (kt_sf, kt_file) = db.add_kotlin(
        "package p\n\
         fun f(s: String) {}\n\
         fun f(s: CharSequence) {}\n\
         fun ok(s: String?) {}\n\
         fun test() { f(null); ok(null) }\n",
    );
    let (java_sf, _) = db.add_java("package p;\nclass J { void run() { f(null); } }\n");
    db.seal_workspace();
    let mut kt_ctx = context_for(db.db(), kt_sf, 3, 0);
    let (call_f, args_f) = find_call_named(&kt_ctx, "f");
    let (call_ok, args_ok) = find_call_named(&kt_ctx, "ok");
    let null_ty = Type::new(db.db(), TypeKind::Never, Nullability::Nullable);
    let arg_tys = [InferTy::Resolved(null_ty)];
    record_arg_tys(&mut kt_ctx, &args_f, &arg_tys);
    record_arg_tys(&mut kt_ctx, &args_ok, &arg_tys);

    let sel_single = KotlinSelection::of_candidates::<StubWalk>(
        &kt_ctx,
        vec![top_fn_candidate(&kt_ctx, kt_file, 0)],
        call_f,
        &arg_tys,
        &args_f,
        &[],
    );
    // Java context returns false.
    let mut java_ctx = context_for(db.db(), java_sf, 0, 0);
    let (_, java_args) = find_call_named(&java_ctx, "f");
    assert!(!diagnose_kt_nullability_arg_errors(
        &mut java_ctx,
        &sel_single,
        &java_args,
        &arg_tys,
    ));

    // Applicable candidate returns false.
    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &kt_ctx,
        vec![top_fn_candidate(&kt_ctx, kt_file, 2)],
        call_ok,
        &arg_tys,
        &args_ok,
        &[],
    );
    assert!(!diagnose_kt_nullability_arg_errors(
        &mut kt_ctx,
        &sel_ok,
        &args_ok,
        &arg_tys,
    ));

    // Two mapped candidates returns false.
    let sel_two = KotlinSelection::of_candidates::<StubWalk>(
        &kt_ctx,
        vec![
            top_fn_candidate(&kt_ctx, kt_file, 0),
            top_fn_candidate(&kt_ctx, kt_file, 1),
        ],
        call_f,
        &arg_tys,
        &args_f,
        &[],
    );
    assert!(!diagnose_kt_nullability_arg_errors(
        &mut kt_ctx,
        &sel_two,
        &args_f,
        &arg_tys,
    ));

    // Zero mapped candidates returns false.
    let sel_empty =
        KotlinSelection::of_candidates::<StubWalk>(&kt_ctx, vec![], call_f, &arg_tys, &args_f, &[]);
    assert!(!diagnose_kt_nullability_arg_errors(
        &mut kt_ctx,
        &sel_empty,
        &args_f,
        &arg_tys,
    ));
    assert!(kt_ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn nullability_arg_errors_reports_k12002_for_null_literal_on_non_null_param() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(s: String) {}\n\
         fun test() { f(null) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let null_ty = Type::new(db.db(), TypeKind::Never, Nullability::Nullable);
    let arg_tys = [InferTy::Resolved(null_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_nullability_arg_errors(
        &mut ctx, &sel, &args, &arg_tys
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KNullForNonNullType]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("String")]
    );
}

#[test]
fn nullability_arg_errors_reports_k12001_for_nullable_value_assignable_when_non_null() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: Any) {}\n\
         fun test(s: String?) { f(s) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_string(db.db(), Nullability::Nullable))];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_nullability_arg_errors(
        &mut ctx, &sel, &args, &arg_tys
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KNullabilityMismatch]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("String?"), SmolStr::new("Any")]
    );
}

#[test]
fn nullability_arg_errors_skips_nullable_value_with_incompatible_base_type() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(s: String) {}\n\
         fun test(n: Int?) { f(n) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let int_nullable = kt_ty(db.db(), "kotlin", "Int", Nullability::Nullable);
    let arg_tys = [InferTy::Resolved(int_nullable)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(!diagnose_kt_nullability_arg_errors(
        &mut ctx, &sel, &args, &arg_tys
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn nullability_arg_errors_skips_platform_error_infer_var_and_own_type_param_formals() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Host\n\
         fun test(s: String?) { f(null, null, null, null) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let host = resolve_class(db.db(), "p", "Host");
    let null_ty = Type::new(db.db(), TypeKind::Never, Nullability::Nullable);
    let arg_tys = [
        InferTy::Resolved(null_ty),
        InferTy::Resolved(null_ty),
        InferTy::Resolved(null_ty),
        InferTy::Resolved(null_ty),
    ];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let platform_str = kt_string(db.db(), Nullability::Unknown);
    let err_ty = Type::new_error(db.db());
    let infer_var_ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: InferVarId::new(11),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let own_t = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: host,
            index: 0,
        },
        Nullability::NotNull,
    );

    let mut cand = make_candidate(
        ResolvedName::Member {
            owner: host,
            member_index: 0,
        },
        "f",
        vec![platform_str, err_ty, infer_var_ty, own_t],
        kt_unit(db.db()),
    );
    cand.type_params = Some(make_own_type_params(
        host,
        &["T"],
        vec![vec![kt_any(db.db(), Nullability::NotNull)]],
    ));

    // Selection fails because `own_t` has non-null bound `Any` and receives `null`.
    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![cand], call, &arg_tys, &args, &[]);
    assert!(sel.applicable_candidate().is_none());
    assert!(!diagnose_kt_nullability_arg_errors(
        &mut ctx, &sel, &args, &arg_tys
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn nullability_arg_errors_reports_for_explicitly_instantiated_generic_param() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun <T> f(x: T) {}\n\
         fun test(s: String?) { f<String>(s) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_string(db.db(), Nullability::Nullable))];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    let witnesses = [kt_string(db.db(), Nullability::NotNull)];

    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &witnesses,
    );
    assert!(diagnose_kt_nullability_arg_errors(
        &mut ctx, &sel, &args, &arg_tys
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KNullabilityMismatch]);
}

#[test]
fn nullability_arg_errors_reports_both_k12002_and_k12001_in_multi_arg_call() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: String, c: Any) {}\n\
         fun test(s: String?) { f(1, null, s) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let null_ty = Type::new(db.db(), TypeKind::Never, Nullability::Nullable);
    let arg_tys = [
        InferTy::Resolved(kt_int(db.db())),
        InferTy::Resolved(null_ty),
        InferTy::Resolved(kt_string(db.db(), Nullability::Nullable)),
    ];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );
    assert!(diagnose_kt_nullability_arg_errors(
        &mut ctx, &sel, &args, &arg_tys
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::KNullForNonNullType,
            DiagnosticKind::KNullabilityMismatch,
        ]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[1])
    );
    assert_eq!(
        ctx.in_progress.diagnostics[1].range,
        ctx.expr_diagnostic_range(args[2])
    );
}

#[test]
fn nullability_arg_errors_handles_short_arg_tys_and_non_null_or_error_actuals() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: String, b: String, c: String) {}\n\
         fun test(x: Int, y: String, z: String?) { f(x, y, z) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let full_tys = [
        InferTy::Resolved(kt_int(db.db())),
        InferTy::Resolved(Type::new_error(db.db())),
        InferTy::Resolved(kt_string(db.db(), Nullability::NotNull)),
    ];
    record_arg_tys(&mut ctx, &args, &full_tys);
    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &full_tys,
        &args,
        &[],
    );

    // Passing shorter `arg_tys` does not panic and emits nothing.
    assert!(!diagnose_kt_nullability_arg_errors(
        &mut ctx,
        &sel,
        &args,
        &full_tys[..2],
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn refused_java_named_arguments_reports_k11006_at_first_named_arg() {
    let mut db = kt_db();
    db.add_java("package p;\npublic class J { public void send(int a, int b) {} }\n");
    let (sf, _) = db.add_kotlin("package p\nfun test(j: J) { j.send(1, b = 2) }\n");
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "send");
    let j = resolve_class(db.db(), "p", "J");
    let idx = member_index_named(db.db(), j, "send");
    ctx.in_progress.refused_call_candidates.insert(
        call,
        vec![ResolvedName::Member {
            owner: j,
            member_index: idx,
        }],
    );

    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    let sel_empty =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![], call, &arg_tys, &args, &[]);

    assert!(diagnose_refused_java_named_arguments(
        &mut ctx, call, "send", &sel_empty, &args,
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
        &[SmolStr::new("send")]
    );
}

#[test]
fn refused_java_named_arguments_returns_false_on_all_guard_conditions() {
    let mut db = kt_db();
    db.add_java("package p;\npublic class J { public void send(int a) {} }\n");
    let (sf, kt_file) = db.add_kotlin(
        "package p\n\
         fun send(x: String) {}\n\
         fun sendPos(a: Int) {}\n\
         fun test(j: J) { j.send(x = 1); j.sendPos(1) }\n",
    );
    let (java_sf, _) = db.add_java("package p;\nclass C { void run(J j) { j.send(1); } }\n");
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call_named, args_named) = find_call_named(&ctx, "send");
    let (call_pos, args_pos) = find_call_named(&ctx, "sendPos");
    let j = resolve_class(db.db(), "p", "J");
    let idx = member_index_named(db.db(), j, "send");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty)];
    let sel_empty = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![],
        call_named,
        &arg_tys,
        &args_named,
        &[],
    );

    // 1. No entry in refused_call_candidates -> false.
    assert!(!diagnose_refused_java_named_arguments(
        &mut ctx,
        call_named,
        "send",
        &sel_empty,
        &args_named,
    ));

    // 2. Only Kotlin candidates in refused_call_candidates -> false.
    ctx.in_progress.refused_call_candidates.insert(
        call_named,
        vec![ResolvedName::TopLevelFn {
            file: kt_file,
            item_index: 0,
        }],
    );
    assert!(!diagnose_refused_java_named_arguments(
        &mut ctx,
        call_named,
        "send",
        &sel_empty,
        &args_named,
    ));

    // 3. Java candidate present, but selection has a mapped Kotlin candidate -> false.
    ctx.in_progress.refused_call_candidates.insert(
        call_named,
        vec![ResolvedName::Member {
            owner: j,
            member_index: idx,
        }],
    );
    let sel_mapped = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, kt_file, 0)],
        call_named,
        &arg_tys,
        &args_named,
        &[],
    );
    assert!(!diagnose_refused_java_named_arguments(
        &mut ctx,
        call_named,
        "send",
        &sel_mapped,
        &args_named,
    ));

    // 4. Java candidate present, but call has no named arguments -> false.
    ctx.in_progress.refused_call_candidates.insert(
        call_pos,
        vec![ResolvedName::Member {
            owner: j,
            member_index: idx,
        }],
    );
    let sel_pos_empty = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![],
        call_pos,
        &arg_tys,
        &args_pos,
        &[],
    );
    assert!(!diagnose_refused_java_named_arguments(
        &mut ctx,
        call_pos,
        "sendPos",
        &sel_pos_empty,
        &args_pos,
    ));

    // 5. Empty args slice with named call -> false (out-of-bounds guard).
    assert!(!diagnose_refused_java_named_arguments(
        &mut ctx,
        call_named,
        "send",
        &sel_empty,
        &[],
    ));

    // 6. Java context -> false.
    let mut java_ctx = context_for(db.db(), java_sf, 0, 0);
    let (java_call, java_args) = find_call_named(&java_ctx, "send");
    assert!(!diagnose_refused_java_named_arguments(
        &mut java_ctx,
        java_call,
        "send",
        &sel_empty,
        &java_args,
    ));

    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(java_ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn refused_java_named_arguments_skips_java_override_with_kotlin_param_names() {
    let mut db = kt_db();
    db.add_java(
        "package p;\n\
         public class JNamed implements KBase {\n\
             @Override public void opNamed(String x, int y) {}\n\
         }\n\
         public class JAllConflict implements KA, KB {\n\
             @Override public void opConflict(String x) {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         interface KBase { fun opNamed(first: String, second: Int) }\n\
         interface KA { fun opConflict(left: String) }\n\
         interface KB { fun opConflict(right: String) }\n\
         fun test(jn: JNamed, jc: JAllConflict) {\n\
             jn.opNamed(wrong = \"a\", second = 1)\n\
             jc.opConflict(left = \"a\")\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 3, 0);
    let (call_named, args_named) = find_call_named(&ctx, "opNamed");
    let (call_conflict, args_conflict) = find_call_named(&ctx, "opConflict");

    let jnamed = resolve_class(db.db(), "p", "JNamed");
    let jnamed_idx = member_index_named(db.db(), jnamed, "opNamed");
    let jconflict = resolve_class(db.db(), "p", "JAllConflict");
    let jconflict_idx = member_index_named(db.db(), jconflict, "opConflict");

    // 1. Java override inheriting Kotlin parameter names (`first`, `second`) does NOT forbid
    //    named arguments -> `diagnose_refused_java_named_arguments` returns false (K11004 owns it).
    ctx.in_progress.refused_call_candidates.insert(
        call_named,
        vec![ResolvedName::Member {
            owner: jnamed,
            member_index: jnamed_idx,
        }],
    );
    let sel_empty_named =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![], call_named, &[], &args_named, &[]);
    assert!(!diagnose_refused_java_named_arguments(
        &mut ctx,
        call_named,
        "opNamed",
        &sel_empty_named,
        &args_named,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 2. Java override whose parameter names were ALL cleared by conflicting Kotlin ancestors
    //    forbids named arguments -> emits K11006 (`KNamedArgumentsNotAllowed`).
    ctx.in_progress.refused_call_candidates.insert(
        call_conflict,
        vec![ResolvedName::Member {
            owner: jconflict,
            member_index: jconflict_idx,
        }],
    );
    let sel_empty_conflict = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![],
        call_conflict,
        &[],
        &args_conflict,
        &[],
    );
    assert!(diagnose_refused_java_named_arguments(
        &mut ctx,
        call_conflict,
        "opConflict",
        &sel_empty_conflict,
        &args_conflict,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KNamedArgumentsNotAllowed]
    );
}
