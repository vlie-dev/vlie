// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `KotlinSelection` public APIs (`among`, `of_candidates`,
//! `candidates`, `applicable`, `applicable_candidate`, `settles_on_first`,
//! `has_mapped_candidate`, `typed_candidate`, `context_parameters`,
//! `record_navigation_candidates`, `is_unique`) and recovery / error-signature
//! behavior.

use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_diagnostics::{KotlinChoice, kotlin_choice};
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::state::TypeArgFit;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::InferTy;

use crate::common::{StubWalk, find_all_exprs_sorted};

use super::{
    extension_candidates, find_call, kotlin_db, kt_int, kt_string, kt_ty, top_level_candidates,
    top_level_fn_context,
};

#[test]
fn empty_candidate_pool_returns_none_and_false_across_queries() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin("package app\nfun caller() {}\n");
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");

    let sel = KotlinSelection::among::<StubWalk>(&ctx, Vec::new(), &[], &[]);
    assert_eq!(sel.candidates().count(), 0);
    assert!(sel.applicable().is_empty());
    assert!(sel.applicable_candidate().is_none());
    assert!(sel.typed_candidate(0).is_none());
    assert!(!sel.is_unique(&ctx));
    assert!(!sel.settles_on_first(&ctx));
    assert!(!sel.has_mapped_candidate());
    assert!(sel.context_parameters(&ResolvedName::Error).is_empty());
}

#[test]
fn single_applicable_and_non_first_winner_distinguish_settles_on_first() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun pick(x: Int): Int = x\n\
         fun pick(x: String): String = x\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);

    let cands = top_level_candidates(&ctx, sf, "pick");
    assert_eq!(cands.len(), 2);
    let first_name = cands[0].name.clone();
    let second_name = cands[1].name.clone();

    // First candidate wins -> settles_on_first is true, candidates() still exposes both.
    let sel_first = KotlinSelection::among::<StubWalk>(&ctx, cands.clone(), &[int_ty], &[]);
    assert_eq!(sel_first.candidates().count(), 2);
    assert_eq!(sel_first.applicable().len(), 1);
    assert_eq!(
        sel_first.applicable_candidate().expect("winner").name,
        first_name
    );
    assert!(sel_first.is_unique(&ctx));
    assert!(sel_first.settles_on_first(&ctx));
    assert_eq!(
        sel_first.typed_candidate(1).expect("typed").name,
        first_name
    );

    // Second candidate wins -> is_unique is true, settles_on_first is false!
    let sel_second = KotlinSelection::among::<StubWalk>(&ctx, cands, &[str_ty], &[]);
    assert_eq!(sel_second.applicable().len(), 1);
    assert_eq!(
        sel_second.applicable_candidate().expect("winner").name,
        second_name
    );
    assert!(sel_second.is_unique(&ctx));
    assert!(!sel_second.settles_on_first(&ctx));
}

#[test]
fn ambiguous_selection_returns_first_applicable_for_recovery_and_is_not_unique() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         interface A\n\
         interface B\n\
         class AB : A, B\n\
         fun consume(x: A) {}\n\
         fun consume(x: B) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let ab = kt_ty(d, "app", "AB");
    let cands = top_level_candidates(&ctx, sf, "consume");
    let first_name = cands[0].name.clone();

    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[ab], &[]);
    assert_eq!(sel.applicable().len(), 2);
    assert!(!sel.is_unique(&ctx));
    assert!(!sel.settles_on_first(&ctx));
    assert_eq!(
        sel.applicable_candidate().expect("recovery").name,
        first_name
    );
    assert_eq!(sel.typed_candidate(1).expect("typed").name, first_name);
}

#[test]
fn of_candidates_explicit_type_args_filter_and_wrong_count_recovery() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun work(x: Int) {}\n\
         fun <T> work(x: T) {}\n\
         fun <A, B> work(a: A, b: B) {}\n\
         fun caller() {\n\
             work<String>(\"hi\")\n\
             work<String>(1, 2)\n\
             work<String, Int, String>(\"a\")\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);

    let calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "work"),
    );
    assert_eq!(calls.len(), 3);

    let args_of = |id| {
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[id] else {
            unreachable!();
        };
        args.to_vec()
    };

    // 1. 1 explicit witness `<String>` filters pool down to `<T> work(T)` only!
    let cands = top_level_candidates(&ctx, sf, "work");
    assert_eq!(cands.len(), 3);
    let one_tp_name = cands[1].name.clone();
    let sel_one = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        cands.clone(),
        calls[0],
        &[InferTy::Resolved(str_ty)],
        &args_of(calls[0]),
        &[str_ty],
    );
    assert_eq!(sel_one.candidates().count(), 1);
    assert_eq!(sel_one.applicable().len(), 1);
    assert_eq!(
        sel_one.applicable_candidate().expect("one").name,
        one_tp_name
    );
    assert!(sel_one.is_unique(&ctx));

    // 2. 1 witness filters pool (`filtered_by_type_args = true`), but 2 args fail arity of `<T> work(T)`.
    // `typed_candidate` still recovers `entries.first()` because `filtered_by_type_args` is true!
    let sel_filtered_recovery = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        cands.clone(),
        calls[1],
        &[InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)],
        &args_of(calls[1]),
        &[str_ty],
    );
    assert!(sel_filtered_recovery.applicable().is_empty());
    assert!(!sel_filtered_recovery.has_mapped_candidate());
    assert_eq!(
        sel_filtered_recovery
            .typed_candidate(2)
            .expect("filtered_by_type_args fallback")
            .name,
        one_tp_name
    );

    // 3. 3 witnesses match NO overload: all 3 retained with TypeArgFit::WrongCount.
    // None is applicable, `typed_candidate(1)` falls back to first arity-matching candidate.
    let sel_wrong_count = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        cands,
        calls[2],
        &[InferTy::Resolved(str_ty)],
        &args_of(calls[2]),
        &[str_ty, int_ty, str_ty],
    );
    assert_eq!(sel_wrong_count.candidates().count(), 3);
    assert!(sel_wrong_count.applicable().is_empty());
    assert!(sel_wrong_count.typed_candidate(1).is_some());
}

#[test]
fn typed_candidate_recovery_priority_chain_covers_all_tiers() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun plainMismatch(x: Int) {}\n\
         fun <T : Number> boundViolation(x: T) {}\n\
         fun wrongArity(a: Int, b: Int) {}\n\
         fun namedMismatch(x: Int) {}\n\
         fun caller() {\n\
             namedMismatch(bad = \"s\")\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);

    let plain = top_level_candidates(&ctx, sf, "plainMismatch")
        .pop()
        .expect("plain");
    let bound = top_level_candidates(&ctx, sf, "boundViolation")
        .pop()
        .expect("bound");
    let wrong_arity = top_level_candidates(&ctx, sf, "wrongArity")
        .pop()
        .expect("wrongArity");
    let named = top_level_candidates(&ctx, sf, "namedMismatch")
        .pop()
        .expect("named");

    // Tier 1: accessible bound violation beats plain mapped mismatch.
    let sel_bound = KotlinSelection::among::<StubWalk>(
        &ctx,
        vec![plain.clone(), bound.clone()],
        &[str_ty],
        &[],
    );
    assert!(sel_bound.applicable().is_empty());
    assert_eq!(
        sel_bound
            .typed_candidate(1)
            .expect("bound")
            .method_name
            .as_str(),
        "boundViolation"
    );

    // Tier 2: inaccessible bound violation beats inaccessible plain mismatch when all are inaccessible.
    let mut inacc_plain = plain.clone();
    inacc_plain.accessible = false;
    let mut inacc_bound = bound.clone();
    inacc_bound.accessible = false;
    let sel_inacc_bound =
        KotlinSelection::among::<StubWalk>(&ctx, vec![inacc_plain, inacc_bound], &[str_ty], &[]);
    assert!(sel_inacc_bound.applicable().is_empty());
    assert_eq!(
        sel_inacc_bound
            .typed_candidate(1)
            .expect("inacc bound")
            .method_name
            .as_str(),
        "boundViolation"
    );

    // Accessible plain mismatch beats inaccessible bound violation because recovery_entries drops inaccessible!
    let mut inacc_bound_only = bound;
    inacc_bound_only.accessible = false;
    let sel_acc_wins = KotlinSelection::among::<StubWalk>(
        &ctx,
        vec![inacc_bound_only, plain.clone()],
        &[str_ty],
        &[],
    );
    assert_eq!(
        sel_acc_wins
            .typed_candidate(1)
            .expect("accessible recovery")
            .method_name
            .as_str(),
        "plainMismatch"
    );

    // Tier 3: plain mapped candidate beats wrong-arity unmapped candidate.
    let sel_mapped =
        KotlinSelection::among::<StubWalk>(&ctx, vec![wrong_arity.clone(), plain], &[str_ty], &[]);
    assert!(sel_mapped.has_mapped_candidate());
    assert_eq!(
        sel_mapped
            .typed_candidate(1)
            .expect("mapped")
            .method_name
            .as_str(),
        "plainMismatch"
    );

    // Tier 4: no mapped candidate (shape error on unknown named arg), arity-matching candidate wins.
    let (named_call, named_args) = find_call(&ctx, "namedMismatch");
    let sel_arity_fallback = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![wrong_arity.clone(), named],
        named_call,
        &[InferTy::Resolved(str_ty)],
        &named_args,
        &[],
    );
    assert!(!sel_arity_fallback.has_mapped_candidate());
    assert_eq!(
        sel_arity_fallback
            .typed_candidate(1)
            .expect("arity fallback")
            .method_name
            .as_str(),
        "namedMismatch"
    );

    // Tier 5: recovery_entries narrowed by accessibility (`entries.len() < candidates.len()`)
    // falls back to `entries.first()` even when arity does not match!
    let mut inacc_wrong = wrong_arity.clone();
    inacc_wrong.accessible = false;
    let sel_narrowed = KotlinSelection::among::<StubWalk>(
        &ctx,
        vec![inacc_wrong, wrong_arity.clone()],
        &[str_ty],
        &[],
    );
    assert!(sel_narrowed.applicable().is_empty());
    assert_eq!(
        sel_narrowed
            .typed_candidate(1)
            .expect("narrowed fallback")
            .method_name
            .as_str(),
        "wrongArity"
    );

    // Tier 6: single wrong-arity candidate with no narrowing returns None.
    let sel_none = KotlinSelection::among::<StubWalk>(&ctx, vec![wrong_arity], &[str_ty], &[]);
    assert!(sel_none.typed_candidate(1).is_none());
}

#[test]
fn recovery_entries_prefers_type_args_fit_before_wrong_count() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun first(x: Int) {}\n\
         fun second(x: Int) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);

    let mut bad_fit = top_level_candidates(&ctx, sf, "first")
        .pop()
        .expect("first");
    bad_fit.type_arg_fit = TypeArgFit::WrongCount;
    let good_fit = top_level_candidates(&ctx, sf, "second")
        .pop()
        .expect("second");

    let sel = KotlinSelection::among::<StubWalk>(&ctx, vec![bad_fit, good_fit], &[str_ty], &[]);
    assert!(sel.applicable().is_empty());
    assert_eq!(
        sel.typed_candidate(1)
            .expect("type_args_fit preferred")
            .method_name
            .as_str(),
        "second"
    );
}

#[test]
fn record_navigation_candidates_inserts_when_ambiguous_skips_empty_and_clears_when_unique() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         interface A\n\
         interface B\n\
         class AB : A, B\n\
         fun f(x: A) {}\n\
         fun f(x: B) {}\n\
         fun g(x: Int) {}\n\
         fun caller(ab: AB) {\n\
             f(ab)\n\
             g(1)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let ab = kt_ty(d, "app", "AB");
    let int_ty = kt_int(d);
    let (f_call, _) = find_call(&ctx, "f");
    let (g_call, _) = find_call(&ctx, "g");

    let f_cands = top_level_candidates(&ctx, sf, "f");
    let f_names: Vec<_> = f_cands.iter().map(|c| c.name.clone()).collect();
    let sel_ambig = KotlinSelection::among::<StubWalk>(&ctx, f_cands, &[ab], &[]);
    assert!(!sel_ambig.is_unique(&ctx));

    // Empty iterator does not insert an entry when not unique.
    sel_ambig.record_navigation_candidates(&mut ctx, f_call, std::iter::empty());
    assert!(!ctx.in_progress.call_candidates.contains_key(&f_call));

    // Non-empty iterator records all names when not unique.
    sel_ambig.record_navigation_candidates(&mut ctx, f_call, f_names.iter().cloned());
    assert_eq!(ctx.in_progress.call_candidates.get(&f_call), Some(&f_names));

    // Pre-populate stale entry for g_call, then unique selection removes it!
    ctx.in_progress
        .call_candidates
        .insert(g_call, f_names.clone());
    let g_cands = top_level_candidates(&ctx, sf, "g");
    let sel_unique = KotlinSelection::among::<StubWalk>(&ctx, g_cands, &[int_ty], &[]);
    assert!(sel_unique.is_unique(&ctx));
    sel_unique.record_navigation_candidates(&mut ctx, g_call, f_names.into_iter());
    assert!(!ctx.in_progress.call_candidates.contains_key(&g_call));
}

#[test]
fn context_parameters_reads_declared_single_multiple_cross_file_and_absent_contexts() {
    let mut db = kotlin_db();
    let (other_sf, _) = db.add_kotlin(
        "package other\n\
         class Logger\n\
         class Config\n\
         context(log: Logger, cfg: Config)\n\
         fun emit(msg: String) {}\n",
    );
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Scope\n\
         context(s: Scope)\n\
         fun localCtx(x: Int) {}\n\
         fun noCtx(x: Int) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let scope_ty = kt_ty(d, "app", "Scope");
    let logger_ty = kt_ty(d, "other", "Logger");
    let config_ty = kt_ty(d, "other", "Config");

    // Same-file single context parameter.
    let local_cands = top_level_candidates(&ctx, sf, "localCtx");
    let local_name = local_cands[0].name.clone();
    let no_ctx_cands = top_level_candidates(&ctx, sf, "noCtx");
    let no_ctx_name = no_ctx_cands[0].name.clone();
    let mut pool = local_cands;
    pool.extend(no_ctx_cands);

    let sel_local = KotlinSelection::among::<StubWalk>(&ctx, pool, &[int_ty], &[]);
    assert_eq!(sel_local.context_parameters(&local_name), &[scope_ty]);
    assert!(sel_local.context_parameters(&no_ctx_name).is_empty());
    assert!(
        sel_local
            .context_parameters(&ResolvedName::Error)
            .is_empty()
    );

    // Cross-file multiple context parameters resolved using the declaring file's imports!
    let cross_cands = top_level_candidates(&ctx, other_sf, "emit");
    let cross_name = cross_cands[0].name.clone();
    let sel_cross = KotlinSelection::among::<StubWalk>(&ctx, cross_cands, &[str_ty], &[]);
    assert_eq!(sel_cross.applicable().len(), 1);
    assert_eq!(
        sel_cross.context_parameters(&cross_name),
        &[logger_ty, config_ty]
    );
}

#[test]
fn applicable_signature_has_error_yields_undecided_via_kotlin_choice() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         interface A\n\
         interface B\n\
         class AB : A, B\n\
         fun ambig(x: A) {}\n\
         fun ambig(x: B) {}\n\
         fun errParam(x: MissingType) {}\n\
         fun errParam(x: Any) {}\n\
         fun MissingRecv.ext(x: Int) {}\n\
         fun Any.ext(x: Int) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let ab = kt_ty(d, "app", "AB");
    let int_ty = kt_int(d);

    // 1. Clean concrete ambiguity -> KotlinChoice::Several.
    let sel_clean = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "ambig"),
        &[ab],
        &[],
    );
    assert!(matches!(
        kotlin_choice(&ctx, &sel_clean, &[InferTy::Resolved(ab)], None),
        KotlinChoice::Several
    ));

    // 2. Ambiguity where one applicable candidate has an Error parameter -> KotlinChoice::Undecided.
    let err_param_cands = top_level_candidates(&ctx, sf, "errParam");
    assert_eq!(err_param_cands.len(), 2);
    let sel_err_param = KotlinSelection::among::<StubWalk>(&ctx, err_param_cands, &[int_ty], &[]);
    assert_eq!(sel_err_param.applicable().len(), 2);
    assert!(!sel_err_param.is_unique(&ctx));
    assert!(matches!(
        kotlin_choice(&ctx, &sel_err_param, &[InferTy::Resolved(int_ty)], None),
        KotlinChoice::Undecided
    ));

    // 3. Ambiguity where one applicable candidate has an unresolved extension receiver -> Undecided.
    let ext_cands = extension_candidates(&ctx, sf, "ext", int_ty);
    assert_eq!(ext_cands.len(), 2);
    let sel_err_ext = KotlinSelection::among::<StubWalk>(&ctx, ext_cands, &[int_ty], &[]);
    assert_eq!(sel_err_ext.applicable().len(), 2);
    assert!(matches!(
        kotlin_choice(
            &ctx,
            &sel_err_ext,
            &[InferTy::Resolved(int_ty)],
            Some(int_ty)
        ),
        KotlinChoice::Undecided
    ));
}
