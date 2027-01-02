// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`kotlin_overload_ambiguity`] and [`report_kotlin_overload`].

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_diagnostics::{
    kotlin_overload_ambiguity, report_kotlin_overload,
};
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::state::ChangedSignatures;
use vlie_type_model::{InferTy, Nullability, Type};

use crate::common::{StubWalk, context_for, find_expr};

use super::{diag_kinds, find_call_named, kt_db, kt_int, kt_ty, top_fn_candidate};

#[test]
fn ambiguity_emits_k06008_for_several_and_clears_undecided_set() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: Any) {}\n\
         fun f(a: Any, b: Int) {}\n\
         fun test() { f(1, 2) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    ctx.undecided_calls.insert(call);
    kotlin_overload_ambiguity(&mut ctx, call, "f", &sel, &arg_tys, None);

    assert!(!ctx.undecided_calls.contains(&call));
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::KOverloadResolutionAmbiguity]
    );
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.range, ctx.expr_diagnostic_range(call));
    assert_eq!(diag.args.as_ref(), &[SmolStr::new("f")]);
}

#[test]
fn ambiguity_suppresses_k06008_for_synthetic_empty_range_call() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun iterator(a: Int, b: Any) {}\n\
         fun iterator(a: Any, b: Int) {}\n\
         fun test(xs: List<Int>) { for (x in xs) {} }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let synthetic = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "iterator"),
    );
    assert!(
        ctx.expr_range(synthetic).is_empty(),
        "for-loop lowered iterator call should have an empty expr_range"
    );

    let int_ty = kt_int(db.db());
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[int_ty, int_ty], &[]);

    kotlin_overload_ambiguity(&mut ctx, synthetic, "iterator", &sel, &arg_tys, None);

    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn ambiguity_records_undecided_call_only_when_changed_signatures_active() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(a: Int, b: Any) {}\n\
         fun f(a: Any, b: Int) {}\n\
         fun test() { f(1, 2) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let int_ty = kt_int(db.db());
    let err_ty = Type::new_error(db.db());
    let arg_tys = [InferTy::Resolved(err_ty), InferTy::Resolved(int_ty)];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    ctx.changed_signatures = Some(Arc::new(ChangedSignatures::default()));
    kotlin_overload_ambiguity(&mut ctx, call, "f", &sel, &arg_tys, None);
    assert!(ctx.undecided_calls.contains(&call));
    assert!(ctx.in_progress.diagnostics.is_empty());

    ctx.changed_signatures = None;
    kotlin_overload_ambiguity(&mut ctx, call, "f", &sel, &arg_tys, None);
    assert!(!ctx.undecided_calls.contains(&call));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn ambiguity_records_undecided_for_incomplete_receiver_under_changed_signatures() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         class Incomplete : MissingBase()\n\
         fun f(a: Int, b: Any) {}\n\
         fun f(a: Any, b: Int) {}\n\
         fun test() { f(1, 2) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 3, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 1),
        top_fn_candidate(&ctx, file, 2),
    ];
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
    let sel = KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);
    let incomplete_recv = kt_ty(db.db(), "p", "Incomplete", Nullability::NotNull);

    ctx.changed_signatures = Some(Arc::new(ChangedSignatures::default()));
    kotlin_overload_ambiguity(&mut ctx, call, "f", &sel, &arg_tys, Some(incomplete_recv));

    assert!(ctx.undecided_calls.contains(&call));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn ambiguity_clears_undecided_call_when_choice_resolves_to_one_or_none() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun f(x: Number) {}\n\
         fun f(x: Int) {}\n\
         fun test() { f(1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "f");
    let cands = vec![
        top_fn_candidate(&ctx, file, 0),
        top_fn_candidate(&ctx, file, 1),
    ];
    let int_ty = kt_int(db.db());
    let arg_tys = [InferTy::Resolved(int_ty)];
    let sel_one =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, cands, call, &arg_tys, &args, &[]);

    ctx.changed_signatures = Some(Arc::new(ChangedSignatures::default()));
    ctx.undecided_calls.insert(call);
    kotlin_overload_ambiguity(&mut ctx, call, "f", &sel_one, &arg_tys, None);
    assert!(!ctx.undecided_calls.contains(&call));
    assert!(ctx.in_progress.diagnostics.is_empty());

    let sel_none =
        KotlinSelection::of_candidates::<StubWalk>(&ctx, vec![], call, &arg_tys, &args, &[]);
    ctx.undecided_calls.insert(call);
    kotlin_overload_ambiguity(&mut ctx, call, "f", &sel_none, &arg_tys, None);
    assert!(!ctx.undecided_calls.contains(&call));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn report_kotlin_overload_appends_diagnostics_with_exact_kind_range_and_name() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin("package p\nfun test() {}\n");
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let r1 = TextRange::new(TextSize::from(4), TextSize::from(10));
    let r2 = TextRange::new(TextSize::from(12), TextSize::from(20));

    report_kotlin_overload(
        &mut ctx,
        DiagnosticKind::KOverloadResolutionAmbiguity,
        r1,
        "compute",
    );
    report_kotlin_overload(
        &mut ctx,
        DiagnosticKind::KInapplicableCandidate,
        r2,
        "parse",
    );

    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KOverloadResolutionAmbiguity
    );
    assert_eq!(ctx.in_progress.diagnostics[0].range, r1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("compute")]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::KInapplicableCandidate
    );
    assert_eq!(ctx.in_progress.diagnostics[1].range, r2);
    assert_eq!(
        ctx.in_progress.diagnostics[1].args.as_ref(),
        &[SmolStr::new("parse")]
    );
}
