// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`diagnose_kt_call_application`].

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_call_application;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, Type};

use crate::common::{StubWalk, context_for, make_candidate, member_index_named, resolve_class};

use super::{
    diag_kinds, find_call_named, kt_db, kt_int, kt_string, kt_unit, member_candidates,
    record_arg_tys, top_fn_candidate,
};

#[test]
fn call_application_returns_false_for_java_context() {
    let mut db = kt_db();
    let (kt_sf, kt_file) = db.add_kotlin(
        "package p\n\
         fun f(x: String) {}\n\
         fun test() { f(1) }\n",
    );
    let (java_sf, _) = db.add_java(
        "package p;\n\
         class J { void run() { f(1); } void f(String s) {} }\n",
    );
    db.seal_workspace();
    let kt_ctx = context_for(db.db(), kt_sf, 1, 0);
    let (kt_call, kt_args) = find_call_named(&kt_ctx, "f");
    let kt_arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &kt_ctx,
        vec![top_fn_candidate(&kt_ctx, kt_file, 0)],
        kt_call,
        &kt_arg_tys,
        &kt_args,
        &[],
    );

    let mut java_ctx = context_for(db.db(), java_sf, 0, 0);
    let (java_call, java_args) = find_call_named(&java_ctx, "f");
    let reported = diagnose_kt_call_application::<StubWalk>(
        &mut java_ctx,
        java_call,
        "f",
        &sel,
        &java_args,
        &kt_arg_tys,
    );

    assert!(!reported);
    assert!(java_ctx.in_progress.diagnostics.is_empty());
    assert!(!java_ctx.in_progress.reported_calls.contains(&java_call));
}

#[test]
fn call_application_returns_false_when_candidate_is_applicable() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: Int) {}\n\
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

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.in_progress.reported_calls.contains(&call));
}

#[test]
fn call_application_returns_false_for_empty_candidates() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin("package p\nfun test() { f(1) }\n");
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![], call, &arg_tys, &args, &[]);

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.in_progress.reported_calls.contains(&call));
}

#[test]
fn call_application_reports_k11003_for_sole_mapped_kotlin_type_mismatch() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: String) {}\n\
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

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(call)
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("f")]
    );
}

#[test]
fn call_application_reports_k11003_for_sole_kotlin_candidate_receiving_null_literal() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: String) {}\n\
         fun test() { f(null) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let null_ty = Type::new(
        db.db(),
        vlie_type_model::TypeKind::Never,
        Nullability::Nullable,
    );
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

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn call_application_reports_k12002_for_sole_java_candidate_receiving_null_literal() {
    let mut db = kt_db();
    db.add_java(
        "package p;\n\
         public class JApi { public void take(String s) {} }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(j: JApi) { j.take(null) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "take");
    let null_ty = Type::new(
        db.db(),
        vlie_type_model::TypeKind::Never,
        Nullability::Nullable,
    );
    let arg_tys = [InferTy::Resolved(null_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let japi = resolve_class(db.db(), "p", "JApi");
    let take_idx = member_index_named(db.db(), japi, "take");
    let mut cand = make_candidate(
        ResolvedName::Member {
            owner: japi,
            member_index: take_idx,
        },
        "take",
        vec![kt_string(db.db(), Nullability::NotNull)],
        kt_unit(db.db()),
    );
    cand.accessible = true;

    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![cand], call, &arg_tys, &args, &[]);

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "take", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KNullForNonNullType]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );
}

#[test]
fn call_application_reports_k12001_for_sole_java_candidate_receiving_nullable_value() {
    let mut db = kt_db();
    db.add_java(
        "package p;\n\
         public class JApi { public void take(String s) {} }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(j: JApi, s: String?) { j.take(s) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "take");
    let arg_tys = [InferTy::Resolved(kt_string(db.db(), Nullability::Nullable))];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let japi = resolve_class(db.db(), "p", "JApi");
    let take_idx = member_index_named(db.db(), japi, "take");
    let cand = make_candidate(
        ResolvedName::Member {
            owner: japi,
            member_index: take_idx,
        },
        "take",
        vec![kt_string(db.db(), Nullability::NotNull)],
        kt_unit(db.db()),
    );
    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![cand], call, &arg_tys, &args, &[]);

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "take", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KNullabilityMismatch]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );
}

#[test]
fn call_application_falls_back_to_k11003_for_sole_java_candidate_non_nullability_mismatch() {
    let mut db = kt_db();
    db.add_java(
        "package p;\n\
         public class JApi { public void take(String s) {} }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(j: JApi) { j.take(42) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "take");
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let japi = resolve_class(db.db(), "p", "JApi");
    let take_idx = member_index_named(db.db(), japi, "take");
    let cand = make_candidate(
        ResolvedName::Member {
            owner: japi,
            member_index: take_idx,
        },
        "take",
        vec![kt_string(db.db(), Nullability::NotNull)],
        kt_unit(db.db()),
    );
    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![cand], call, &arg_tys, &args, &[]);

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "take", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn call_application_reports_k11003_when_multiple_java_candidates_fail_nullability() {
    let mut db = kt_db();
    db.add_java(
        "package p;\n\
         public class JApi {\n\
             public void take(String s) {}\n\
             public void take(Integer i) {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(j: JApi) { j.take(null) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "take");
    let null_ty = Type::new(
        db.db(),
        vlie_type_model::TypeKind::Never,
        Nullability::Nullable,
    );
    let arg_tys = [InferTy::Resolved(null_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let japi = resolve_class(db.db(), "p", "JApi");
    let mut cands = member_candidates(&ctx, japi, "take");
    assert_eq!(cands.len(), 2);
    cands[0].params = vec![kt_string(db.db(), Nullability::NotNull)];
    cands[1].params = vec![kt_int(db.db())];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "take", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn call_application_defers_sole_generic_candidate_without_explicit_type_args() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun <T : CharSequence> f(x: T) {}\n\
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

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.in_progress.reported_calls.contains(&call));
}

#[test]
fn call_application_reports_k11003_for_sole_generic_with_resolved_explicit_witnesses() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun <T> f(x: T) {}\n\
         fun test() { f<String>(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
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

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn call_application_suppresses_sole_generic_when_explicit_witness_has_error() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun <T> f(x: T) {}\n\
         fun test() { f<MissingType>(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    let witnesses = [Type::new_error(db.db())];
    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &witnesses,
    );

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.in_progress.reported_calls.contains(&call));
}

#[test]
fn call_application_suppresses_sole_generic_when_explicit_witness_count_wrong() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun <T> f(x: T) {}\n\
         fun test() { f<String, Int>(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    let witnesses = [kt_string(db.db(), Nullability::NotNull), kt_int(db.db())];
    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &witnesses,
    );

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn call_application_reports_k11003_for_multiple_generic_candidates_without_witnesses() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun <T : String> f(x: T) {}\n\
         fun <T : Boolean> f(x: T) {}\n\
         fun test() { f(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let arg_tys = [InferTy::Resolved(kt_int(db.db()))];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn call_application_defers_source_generic_with_method_ref_arg() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun helper(x: Int): Int = x\n\
         fun <T : String> f(cb: (T) -> Int) {}\n\
         fun test() { f(::helper) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let int_ty = kt_int(db.db());
    let ref_ty = crate::common::fn_ty(db.db(), None, &[int_ty], int_ty, false);
    let arg_tys = [InferTy::Resolved(ref_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);
    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 1)],
        call,
        &arg_tys,
        &args,
        &[],
    );

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn call_application_suppresses_k11003_for_nullable_extension_receiver_mismatch() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun String.ext(x: Int) {}\n\
         fun test(s: String?) { s.ext(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "ext");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let mut cand = top_fn_candidate(&ctx, file, 0);
    cand.extended = Some(kt_string(db.db(), Nullability::NotNull));
    cand.called_on = Some(kt_string(db.db(), Nullability::Nullable));

    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![cand], call, &arg_tys, &args, &[]);

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "ext", &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.in_progress.reported_calls.contains(&call));
}

#[test]
fn call_application_emits_k11003_for_unrelated_non_null_extension_receiver_mismatch() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun String.ext(x: Int) {}\n\
         fun test(n: Int) { n.ext(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "ext");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let mut cand = top_fn_candidate(&ctx, file, 0);
    cand.extended = Some(kt_string(db.db(), Nullability::NotNull));
    cand.called_on = Some(int_ty);

    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![cand], call, &arg_tys, &args, &[]);

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "ext", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
}

#[test]
fn call_application_suppresses_k11003_when_arguments_are_unjudged() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: String) {}\n\
         fun test(x: Int) { f(x) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let int_ty = kt_int(db.db());
    let fn_arg = crate::common::fn_ty(db.db(), None, &[], int_ty, false);
    let arg_tys = [InferTy::Resolved(fn_arg)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        call,
        &arg_tys,
        &args,
        &[],
    );

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.in_progress.reported_calls.contains(&call));
}

#[test]
fn call_application_delegates_to_mapping_errors_and_marks_reported_calls() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: Int) {}\n\
         fun test() { f(1, 2) }\n",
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

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "f", &sel, &args, &arg_tys);
    assert!(reported);
    assert!(ctx.in_progress.reported_calls.contains(&call));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInvalidArgumentCount]
    );
}

#[test]
fn call_application_does_not_mark_reported_calls_when_mapping_error_returns_false() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(fnVal: (Int) -> Unit) { fnVal(x = 1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let (call, args) = find_call_named(&ctx, "fnVal");
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args, &arg_tys);

    let cand = make_candidate(ResolvedName::Error, "fnVal", vec![int_ty], kt_unit(db.db()));
    let sel =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![cand], call, &arg_tys, &args, &[]);

    let reported =
        diagnose_kt_call_application::<StubWalk>(&mut ctx, call, "fnVal", &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.in_progress.reported_calls.contains(&call));
}

#[test]
fn call_application_handles_absent_effective_params_and_mixed_recovery_consistently() {
    use vlie_inference_call_selection::kotlin_call_diagnostics::{
        diagnose_kt_mapping_errors, diagnose_refused_java_named_arguments,
    };
    use vlie_inference_context::state::KotlinArgumentMapping;

    let mut db = kt_db();
    db.add_java(
        "package p;\n\
         public class JNull {\n\
             public void take(String s) {}\n\
             public void named(int a) {}\n\
         }\n",
    );
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun two(a: Int, b: Int) {}\n\
         fun one(a: Int) {}\n\
         fun test(j: JNull) {\n\
             two(1)\n\
             j.take(null)\n\
             j.named(a = 1)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let int_ty = kt_int(db.db());
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let null_ty = Type::new(
        db.db(),
        vlie_type_model::TypeKind::Never,
        Nullability::Nullable,
    );
    let err_ty = Type::new_error(db.db());

    // 1. Sole `(Unmapped, None)` candidate via `KotlinSelection::among` with arity mismatch
    //    and judged arguments -> emits K11003 (`KInapplicableCandidate`).
    let (call_two, args_two) = find_call_named(&ctx, "two");
    let judged_tys = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args_two, &judged_tys);
    let sel_unmapped_none = KotlinSelection::among::<StubWalk>(
        &ctx,
        vec![top_fn_candidate(&ctx, file, 0)],
        &[int_ty],
        &args_two,
    );
    assert!(!sel_unmapped_none.has_mapped_candidate());
    assert!(diagnose_kt_call_application::<StubWalk>(
        &mut ctx,
        call_two,
        "two",
        &sel_unmapped_none,
        &args_two,
        &judged_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );
    assert!(ctx.in_progress.reported_calls.contains(&call_two));

    // 2. Same `(Unmapped, None)` candidate with unjudged (`Error`) argument -> emits nothing.
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress.reported_calls.clear();
    let unjudged_tys = [InferTy::Resolved(err_ty)];
    record_arg_tys(&mut ctx, &args_two, &unjudged_tys);
    assert!(!diagnose_kt_call_application::<StubWalk>(
        &mut ctx,
        call_two,
        "two",
        &sel_unmapped_none,
        &args_two,
        &unjudged_tys,
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.in_progress.reported_calls.contains(&call_two));

    // 3. Sole `(Mapped, None)` candidate (already-mapped signature whose arity disagrees)
    //    with judged arguments -> emits K11003 via mapping-error fallback.
    record_arg_tys(&mut ctx, &args_two, &judged_tys);
    let mut pre_mapped_mismatch = top_fn_candidate(&ctx, file, 0);
    pre_mapped_mismatch.kotlin_mapping = Some(KotlinArgumentMapping {
        omitted_defaults: 0,
        varargs: false,
        vararg_element: None,
        declaration_params: None,
    });
    let sel_mapped_none = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![pre_mapped_mismatch.clone()],
        call_two,
        &judged_tys,
        &args_two,
        &[],
    );
    assert!(!sel_mapped_none.has_mapped_candidate());
    assert!(diagnose_kt_call_application::<StubWalk>(
        &mut ctx,
        call_two,
        "two",
        &sel_mapped_none,
        &args_two,
        &judged_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );

    // 4. Mixed recovery: `[(Mapped, None), (ShapeError(NoValueForParameter), None)]`
    //    delegates through `diagnose_kt_mapping_errors` and emits K11003.
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress.reported_calls.clear();
    let sel_mixed_unmapped_shape = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![pre_mapped_mismatch.clone(), top_fn_candidate(&ctx, file, 0)],
        call_two,
        &judged_tys,
        &args_two,
        &[],
    );
    assert!(!sel_mixed_unmapped_shape.has_mapped_candidate());
    assert!(diagnose_kt_call_application::<StubWalk>(
        &mut ctx,
        call_two,
        "two",
        &sel_mixed_unmapped_shape,
        &args_two,
        &judged_tys,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KInapplicableCandidate]
    );

    // 5. Mixed recovery: `[(Mapped, None), (Mapped, Some([non_null_java_param]))]` with `null`
    //    literal -> both `diagnose_kt_call_application` and `diagnose_kt_nullability_arg_errors`
    //    ignore the absent-effective-params entry and emit K12002 for the sole valid Java entry.
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress.reported_calls.clear();
    let (call_take, args_take) = find_call_named(&ctx, "take");
    let null_arg_tys = [InferTy::Resolved(null_ty)];
    record_arg_tys(&mut ctx, &args_take, &null_arg_tys);
    let jnull = resolve_class(db.db(), "p", "JNull");
    let take_idx = member_index_named(db.db(), jnull, "take");
    let java_take = make_candidate(
        ResolvedName::Member {
            owner: jnull,
            member_index: take_idx,
        },
        "take",
        vec![str_nn],
        kt_unit(db.db()),
    );
    let sel_mixed_null = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![pre_mapped_mismatch.clone(), java_take],
        call_take,
        &null_arg_tys,
        &args_take,
        &[],
    );
    assert!(sel_mixed_null.has_mapped_candidate());
    assert!(!diagnose_kt_mapping_errors::<StubWalk>(
        &mut ctx,
        call_take,
        "take",
        &sel_mixed_null,
        &args_take,
        &null_arg_tys,
    ));
    assert!(diagnose_kt_call_application::<StubWalk>(
        &mut ctx,
        call_take,
        "take",
        &sel_mixed_null,
        &args_take,
        &null_arg_tys,
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::KNullForNonNullType]);

    // 6. Refused Java named arguments alongside an absent-effective-params `(Mapped, None)`
    //    candidate must NOT suppress K11006 (`KNamedArgumentsNotAllowed`).
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress.reported_calls.clear();
    let (call_named, args_named) = find_call_named(&ctx, "named");
    let named_tys = [InferTy::Resolved(int_ty)];
    record_arg_tys(&mut ctx, &args_named, &named_tys);
    let named_idx = member_index_named(db.db(), jnull, "named");
    ctx.in_progress.refused_call_candidates.insert(
        call_named,
        vec![ResolvedName::Member {
            owner: jnull,
            member_index: named_idx,
        }],
    );
    let sel_refused = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![pre_mapped_mismatch],
        call_named,
        &named_tys,
        &args_named,
        &[],
    );
    assert!(!sel_refused.has_mapped_candidate());
    assert!(diagnose_refused_java_named_arguments(
        &mut ctx,
        call_named,
        "named",
        &sel_refused,
        &args_named,
    ));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KNamedArgumentsNotAllowed]
    );
}
