// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `KotlinSelection` pre-specificity priority filters:
//! callback-shape filtering, accessibility preference,
//! `@LowPriorityInOverloadResolution`, direct vs. adapted callable references,
//! low-priority Java SAM conversions, SAM `compare_converted` fallback, and
//! `@OverloadResolutionByLambdaReturnType`.

use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::context::LambdaValueExits;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::InferTy;

use crate::common::{StubWalk, find_expr, fn_ty, resolve_class};

use super::{
    error_ty, extension_candidates, find_lambda, find_method_ref, kotlin_db,
    kotlin_db_with_annotations, kt_any, kt_int, kt_long, kt_string, kt_unit, member_candidates,
    top_level_candidates, top_level_fn_context,
};

#[test]
fn callback_shapes_fit_prefilter_excludes_mismatched_lambda_arity_and_keeps_all_when_none_match() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun run(f: (Int) -> Int) {}\n\
         fun run(f: (Int, Int) -> Int) {}\n\
         fun runAny(x: Any) {}\n\
         fun caller() {\n\
             run { a, b -> a }\n\
             runAny { a, b, c -> a }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let lambdas = crate::common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 2);
    let two_param_lambda = lambdas[0];
    let three_param_lambda = lambdas[1];
    let err = error_ty(d);

    // 2-param lambda matches only the 2-param callback shape.
    let cands = top_level_candidates(&ctx, sf, "run");
    let second_name = cands[1].name.clone();
    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[err], &[two_param_lambda]);
    assert_eq!(sel.applicable().len(), 1);
    assert_eq!(
        sel.applicable_candidate().expect("two-param").name,
        second_name
    );
    assert!(sel.is_unique(&ctx));

    // When NO candidate matches callback shape (`known_shape == false`), `runAny(Any)` still runs `applies`.
    let sel_any = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "runAny"),
        &[err],
        &[three_param_lambda],
    );
    assert_eq!(sel_any.applicable().len(), 1);
}

#[test]
fn accessible_candidate_beats_more_specific_inaccessible_and_all_inaccessible_are_kept() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun handle(x: String) {}\n\
         fun handle(x: Any) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);

    let mut cands = top_level_candidates(&ctx, sf, "handle");
    assert_eq!(cands.len(), 2);
    let str_name = cands[0].name.clone();
    let any_name = cands[1].name.clone();

    // Mark more-specific `handle(String)` inaccessible: accessible `handle(Any)` wins!
    cands[0].accessible = false;
    let sel_acc = KotlinSelection::among::<StubWalk>(&ctx, cands.clone(), &[str_ty], &[]);
    assert_eq!(sel_acc.applicable().len(), 1);
    assert_eq!(
        sel_acc.applicable_candidate().expect("accessible").name,
        any_name
    );
    assert!(sel_acc.is_unique(&ctx));

    // Mark BOTH inaccessible: neither is dropped, and specificity selects `handle(String)`!
    cands[1].accessible = false;
    let sel_both_inacc = KotlinSelection::among::<StubWalk>(&ctx, cands, &[str_ty], &[]);
    assert_eq!(sel_both_inacc.applicable().len(), 2);
    assert_eq!(
        sel_both_inacc
            .applicable_candidate()
            .expect("specific")
            .name,
        str_name
    );
    assert!(sel_both_inacc.is_unique(&ctx));
}

#[test]
fn low_priority_in_overload_resolution_loses_to_normal_and_competes_when_all_low_priority() {
    let mut db = kotlin_db_with_annotations();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         import kotlin.internal.LowPriorityInOverloadResolution\n\
         @LowPriorityInOverloadResolution\n\
         fun choose(x: String) {}\n\
         fun choose(x: Any) {}\n\
         @kotlin.internal.LowPriorityInOverloadResolution\n\
         fun onlyLow(x: String) {}\n\
         @LowPriorityInOverloadResolution\n\
         fun onlyLow(x: Any) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);

    // Normal `choose(Any)` beats low-priority `choose(String)` despite String <: Any!
    let cands = top_level_candidates(&ctx, sf, "choose");
    let normal_name = cands[1].name.clone();
    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[str_ty], &[]);
    assert_eq!(sel.applicable().len(), 1);
    assert_eq!(
        sel.applicable_candidate().expect("normal").name,
        normal_name
    );
    assert!(sel.is_unique(&ctx));

    // When ALL applicable candidates are low-priority (including FQN annotation), all survive and
    // specificity chooses `onlyLow(String)` over `onlyLow(Any)`.
    let low_cands = top_level_candidates(&ctx, sf, "onlyLow");
    let low_str_name = low_cands[0].name.clone();
    let sel_low = KotlinSelection::among::<StubWalk>(&ctx, low_cands, &[str_ty], &[]);
    assert_eq!(sel_low.applicable().len(), 2);
    assert_eq!(
        sel_low.applicable_candidate().expect("low str").name,
        low_str_name
    );
    assert!(sel_low.is_unique(&ctx));
}

#[test]
fn low_priority_annotation_via_star_import_is_recognized() {
    let mut db = kotlin_db_with_annotations();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         import kotlin.internal.*\n\
         @LowPriorityInOverloadResolution\n\
         fun starLow(x: Int) {}\n\
         fun starLow(x: Number) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);

    let cands = top_level_candidates(&ctx, sf, "starLow");
    let normal_name = cands[1].name.clone();
    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[int_ty], &[]);
    assert_eq!(sel.applicable().len(), 1);
    assert_eq!(
        sel.applicable_candidate().expect("normal").name,
        normal_name
    );
}

#[test]
fn direct_callable_reference_beats_adapted_and_all_adapted_competes_by_specificity() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun step(x: Int, delta: Int = 1): Int = x\n\
         fun callRef(f: (Int) -> Unit) {}\n\
         fun callRef(f: (Int, Int) -> Int) {}\n\
         fun bothAdapted(f: (Int) -> Any) {}\n\
         fun bothAdapted(f: (Int) -> Int) {}\n\
         fun caller() {\n\
             callRef(::step)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let ref_expr = find_method_ref(&ctx, "step");
    let err = error_ty(d);

    // Direct `(Int, Int) -> Int` beats adapted `(Int) -> Unit` (defaults + Unit coercion).
    let cands = top_level_candidates(&ctx, sf, "callRef");
    let direct_name = cands[1].name.clone();
    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[err], &[ref_expr]);
    assert_eq!(sel.applicable().len(), 1);
    assert_eq!(
        sel.applicable_candidate().expect("direct").name,
        direct_name
    );
    assert!(sel.is_unique(&ctx));

    // When BOTH candidates require adaptation (omitted default arg), neither is filtered out
    // and specificity prefers `(Int) -> Int` over `(Int) -> Any`!
    let adapted_cands = top_level_candidates(&ctx, sf, "bothAdapted");
    let int_ret_name = adapted_cands[1].name.clone();
    let sel_adapted = KotlinSelection::among::<StubWalk>(&ctx, adapted_cands, &[err], &[ref_expr]);
    assert_eq!(sel_adapted.applicable().len(), 2);
    assert_eq!(
        sel_adapted
            .applicable_candidate()
            .expect("more specific adapted")
            .name,
        int_ret_name
    );
    assert!(sel_adapted.is_unique(&ctx));
}

#[test]
fn kotlin_java_sam_has_low_priority_against_kotlin_fn_and_java_method_but_not_java_override() {
    let mut db = kotlin_db();
    db.add_java(
        "package jpkg;\n\
         public class JRunner {\n\
             public void exec(Runnable r) {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun execKt(r: java.lang.Runnable) {}\n\
         fun execKt(f: () -> Unit) {}\n\
         fun String.extExec(r: java.lang.Runnable) {}\n\
         fun String.extExec(f: () -> Unit) {}\n\
         class KtSub : jpkg.JRunner() {\n\
             override fun exec(r: java.lang.Runnable) {}\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let unit = kt_unit(d);
    let str_ty = kt_string(d);
    let fn_unit = fn_ty(d, None, &[], unit, false);

    // 1. Kotlin top-level Java SAM loses to Kotlin function type `() -> Unit`.
    let cands = top_level_candidates(&ctx, sf, "execKt");
    let fn_cand_name = cands[1].name.clone();
    let sel_top = KotlinSelection::among::<StubWalk>(&ctx, cands.clone(), &[fn_unit], &[]);
    assert_eq!(sel_top.applicable().len(), 1);
    assert_eq!(
        sel_top.applicable_candidate().expect("fn").name,
        fn_cand_name
    );
    assert!(sel_top.is_unique(&ctx));

    // 2. Kotlin extension Java SAM loses to Kotlin extension function type `() -> Unit`.
    let ext_cands = extension_candidates(&ctx, sf, "extExec", str_ty);
    let ext_fn_name = ext_cands[1].name.clone();
    let sel_ext = KotlinSelection::among::<StubWalk>(&ctx, ext_cands, &[fn_unit], &[]);
    assert_eq!(sel_ext.applicable().len(), 1);
    assert_eq!(
        sel_ext.applicable_candidate().expect("ext fn").name,
        ext_fn_name
    );

    // 3. Kotlin top-level Java SAM loses to Java method taking Java SAM!
    let jrunner_tid = resolve_class(d, "jpkg", "JRunner");
    let j_cand = member_candidates(&ctx, jrunner_tid, "exec", None)
        .pop()
        .expect("JRunner.exec");
    let j_name = j_cand.name.clone();
    let kt_sam_cand = cands[0].clone();
    let sel_java_wins = KotlinSelection::among::<StubWalk>(
        &ctx,
        vec![kt_sam_cand.clone(), j_cand],
        &[fn_unit],
        &[],
    );
    assert_eq!(sel_java_wins.applicable().len(), 1);
    assert_eq!(
        sel_java_wins.applicable_candidate().expect("java").name,
        j_name
    );

    // 4. Kotlin override of Java method (`KtSub.exec`) does NOT have low-priority SAM conversion,
    // so it beats a Kotlin top-level Java SAM function!
    let ktsub_tid = resolve_class(d, "app", "KtSub");
    let override_cand = member_candidates(&ctx, ktsub_tid, "exec", None)
        .pop()
        .expect("KtSub.exec");
    let override_name = override_cand.name.clone();
    let sel_override_wins =
        KotlinSelection::among::<StubWalk>(&ctx, vec![kt_sam_cand, override_cand], &[fn_unit], &[]);
    assert_eq!(sel_override_wins.applicable().len(), 1);
    assert_eq!(
        sel_override_wins
            .applicable_candidate()
            .expect("override")
            .name,
        override_name
    );
}

#[test]
fn kotlin_fun_interface_sam_fallback_prefers_direct_function_type_and_compares_converted() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun interface ActionA { fun go() }\n\
         fun interface ActionB { fun go() }\n\
         fun interface ConsumeAny { fun accept(x: Any) }\n\
         fun interface ConsumeStr { fun accept(x: String) }\n\
         fun runDirectVsSam(a: ActionA) {}\n\
         fun runDirectVsSam(f: () -> Unit) {}\n\
         fun runSamVsSam(a: ActionA) {}\n\
         fun runSamVsSam(b: ActionB) {}\n\
         fun runSamSpec(a: ConsumeAny) {}\n\
         fun runSamSpec(s: ConsumeStr) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let unit = kt_unit(d);
    let any_ty = kt_any(d);
    let fn_unit = fn_ty(d, None, &[], unit, false);
    let fn_any = fn_ty(d, None, &[any_ty], unit, false);

    // 1. Kotlin `fun interface` SAM vs direct `() -> Unit`: equal converted signature triggers
    // `compare_converted` fallback which drops SAM and uniquely selects direct `() -> Unit`!
    let direct_vs_sam = top_level_candidates(&ctx, sf, "runDirectVsSam");
    let direct_name = direct_vs_sam[1].name.clone();
    let sel_direct = KotlinSelection::among::<StubWalk>(&ctx, direct_vs_sam, &[fn_unit], &[]);
    assert_eq!(sel_direct.applicable().len(), 1);
    assert_eq!(
        sel_direct.applicable_candidate().expect("direct").name,
        direct_name
    );
    assert!(sel_direct.is_unique(&ctx));

    // 2. Two Kotlin `fun interface` SAM overloads with identical converted signatures:
    // neither is direct, so fallback resets compare_converted=false and remains ambiguous!
    let sam_vs_sam = top_level_candidates(&ctx, sf, "runSamVsSam");
    let sel_ambig = KotlinSelection::among::<StubWalk>(&ctx, sam_vs_sam, &[fn_unit], &[]);
    assert_eq!(sel_ambig.applicable().len(), 2);
    assert!(!sel_ambig.is_unique(&ctx));

    // 3. Two Kotlin `fun interface` SAM overloads with different parameter types:
    // converted signatures are `(Any) -> Unit` and `(String) -> Unit`.
    // By contravariance `(Any) -> Unit <: (String) -> Unit`, so `ConsumeAny` is more specific!
    let sam_spec = top_level_candidates(&ctx, sf, "runSamSpec");
    let consume_any_name = sam_spec[0].name.clone();
    let sel_spec = KotlinSelection::among::<StubWalk>(&ctx, sam_spec, &[fn_any], &[]);
    assert_eq!(sel_spec.applicable().len(), 2);
    assert_eq!(
        sel_spec
            .applicable_candidate()
            .expect("contravariant sam")
            .name,
        consume_any_name
    );
    assert!(sel_spec.is_unique(&ctx));
}

#[test]
fn all_low_priority_java_sam_overloads_are_retained_when_none_is_preferred() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun accept(c: java.util.function.Consumer<Any>) {}\n\
         fun accept(c: java.util.function.Consumer<String>) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let any_ty = kt_any(d);
    let unit = kt_unit(d);
    let fn_any = fn_ty(d, None, &[any_ty], unit, false);

    // Both are Kotlin top-level functions requiring Java SAM conversion: neither is dropped,
    // and converted-parameter specificity picks `Consumer<Any>` (`(Any) -> Unit <: (String) -> Unit`).
    let cands = top_level_candidates(&ctx, sf, "accept");
    let consumer_any_name = cands[0].name.clone();
    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[fn_any], &[]);
    assert_eq!(sel.applicable().len(), 2);
    assert_eq!(
        sel.applicable_candidate().expect("consumer any").name,
        consumer_any_name
    );
    assert!(sel.is_unique(&ctx));
}

#[test]
fn overload_resolution_by_lambda_return_type_selects_matching_return_overload() {
    let mut db = kotlin_db_with_annotations();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun selectByRet(f: () -> String) {}\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun selectByRet(f: () -> Long) {}\n\
         fun caller() {\n\
             selectByRet { 7 }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let lambda_expr = find_lambda(&ctx);
    let lit_expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let int_ty = kt_int(d);
    let lambda_int_fn = fn_ty(d, None, &[], int_ty, false);

    ctx.in_progress.record_expr(lit_expr, InferTy::IntLiteral);
    ctx.lambda_value_exits.insert(
        lambda_expr,
        LambdaValueExits {
            returns: Vec::new(),
            tails: vec![lit_expr],
            frame_target: None,
        },
    );

    let cands = top_level_candidates(&ctx, sf, "selectByRet");
    let long_name = cands[1].name.clone();
    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[lambda_int_fn], &[lambda_expr]);
    assert_eq!(sel.applicable().len(), 1);
    assert_eq!(sel.applicable_candidate().expect("long").name, long_name);
    assert!(sel.is_unique(&ctx));
}

#[test]
fn kotlin_constructor_with_java_sam_has_low_priority_against_direct_function_type() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Task {\n\
             constructor(r: java.lang.Runnable)\n\
             constructor(f: () -> Unit)\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let task_tid = resolve_class(d, "app", "Task");
    let unit = kt_unit(d);
    let fn_unit = fn_ty(d, None, &[], unit, false);

    let ctor_cands = member_candidates(&ctx, task_tid, vlie_item_tree::CONSTRUCTOR_NAME, None);
    assert_eq!(ctor_cands.len(), 2);
    let fn_ctor_name = ctor_cands[1].name.clone();
    let sel = KotlinSelection::among::<StubWalk>(&ctx, ctor_cands, &[fn_unit], &[]);
    assert_eq!(sel.applicable().len(), 1);
    assert_eq!(
        sel.applicable_candidate().expect("fn ctor").name,
        fn_ctor_name
    );
    assert!(sel.is_unique(&ctx));
}

#[test]
fn kotlin_sam_candidate_with_error_resolved_name_gets_low_priority() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun direct(f: () -> Unit) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let unit = kt_unit(d);
    let runnable = super::kt_ty(d, "java.lang", "Runnable");
    let fn_unit = fn_ty(d, None, &[], unit, false);

    // Candidate with ResolvedName::Error has `called_member == None`, so Java SAM gets low priority.
    let synthetic_sam =
        crate::common::make_candidate(ResolvedName::Error, "direct", vec![runnable], unit);
    let direct_cand = top_level_candidates(&ctx, sf, "direct")
        .pop()
        .expect("direct");
    let direct_name = direct_cand.name.clone();

    let sel =
        KotlinSelection::among::<StubWalk>(&ctx, vec![synthetic_sam, direct_cand], &[fn_unit], &[]);
    assert_eq!(sel.applicable().len(), 1);
    assert_eq!(
        sel.applicable_candidate().expect("direct").name,
        direct_name
    );
}

#[test]
fn annotated_numeric_lambda_return_overloads_distinguish_subtyping_and_ambiguity() {
    let mut db = kotlin_db_with_annotations();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun numRet(f: () -> Long) {}\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun numRet(f: () -> Int) {}\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun subRet(f: () -> Number) {}\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun subRet(f: () -> Int) {}\n\
         fun caller() {\n\
             numRet { 1 }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let lambda_expr = find_lambda(&ctx);
    let lit_expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let int_ty = kt_int(d);
    let long_ty = kt_long(d);
    let lambda_int_fn = fn_ty(d, None, &[], int_ty, false);

    ctx.in_progress.record_expr(lit_expr, InferTy::IntLiteral);
    ctx.lambda_value_exits.insert(
        lambda_expr,
        LambdaValueExits {
            returns: Vec::new(),
            tails: vec![lit_expr],
            frame_target: None,
        },
    );

    // Both `() -> Long` (adapted) and `() -> Int` (direct) apply, and neither function type is a
    // subtype of the other, so `numRet { 1 }` is ambiguous between them.
    let cands = top_level_candidates(&ctx, sf, "numRet");
    let sel = KotlinSelection::among::<StubWalk>(&ctx, cands, &[lambda_int_fn], &[lambda_expr]);
    assert_eq!(sel.applicable().len(), 2);
    assert!(!sel.is_unique(&ctx));

    // Between `() -> Number` and `() -> Int`, `() -> Int <: () -> Number` selects `() -> Int`.
    let sub_cands = top_level_candidates(&ctx, sf, "subRet");
    let sub_int_name = sub_cands[1].name.clone();
    let sel_sub =
        KotlinSelection::among::<StubWalk>(&ctx, sub_cands, &[lambda_int_fn], &[lambda_expr]);
    assert_eq!(sel_sub.applicable().len(), 2);
    assert_eq!(
        sel_sub.applicable_candidate().expect("int").name,
        sub_int_name
    );
    assert!(sel_sub.is_unique(&ctx));

    // Explicit `() -> Long` lambda (non-literal) matches only `() -> Long`.
    let lambda_long_fn = fn_ty(d, None, &[], long_ty, false);
    let cands2 = top_level_candidates(&ctx, sf, "numRet");
    let long_name = cands2[0].name.clone();
    let sel_long = KotlinSelection::among::<StubWalk>(&ctx, cands2, &[lambda_long_fn], &[]);
    assert_eq!(sel_long.applicable().len(), 1);
    assert_eq!(
        sel_long.applicable_candidate().expect("long").name,
        long_name
    );
}
