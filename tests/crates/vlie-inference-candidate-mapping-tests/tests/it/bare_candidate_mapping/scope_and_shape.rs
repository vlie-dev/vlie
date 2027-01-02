// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope extension, low-priority callee detection, and candidate shape mapping tests
//! for `vlie_inference_candidate_mapping::bare_candidate_mapping`.

use vlie_hir_queries::{Expr, ExprId, PropertyReceiver};
use vlie_inference_candidate_mapping::bare_candidate_mapping::{
    extend_navigation_candidates, has_low_priority_callee, map_candidate_for_shape,
};
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_inference_receiver_lookup::lexical_receiver_tower::ScopedReceiver;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};

use super::call_expr;
use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    make_candidate, member_index_named, prim_ty, resolve_class,
};

fn call_and_args<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
    name: &str,
    nth: usize,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let calls = find_all_exprs_sorted(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    );
    let call_id = calls[nth];
    let args = match &ctx.bwsm.body.exprs[call_id] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    (call_id, args)
}

#[test]
fn extend_navigation_candidates_collects_remaining_bare_overloads_without_duplicates() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         fun target(a: Int) {}\n\
         fun target(a: String) {}\n\
         class Other\n\
         fun Other.target(a: Int) {}\n\
         class Host {\n\
             fun target(a: Boolean) {}\n\
             fun caller() {\n\
                 target(1)\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 4, 1);
    let call = call_expr(&ctx, "target");
    let host_tid = resolve_class(db.db(), "demo", "Host");
    let member_target = ResolvedName::Member {
        owner: host_tid,
        member_index: member_index_named(db.db(), host_tid, "target"),
    };
    let top_int = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 0,
    };
    let top_str = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    };
    let ext_other = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 3,
    };

    // Seed with the member overload; `extend_navigation_candidates` adds both top-level
    // overloads from the outer layer and skips `Other.target` (unsupplied receiver) and duplicates.
    let mut candidates = vec![member_target.clone()];
    extend_navigation_candidates(&ctx, call, None, "target", &mut candidates);

    assert!(candidates.contains(&member_target));
    assert!(candidates.contains(&top_int));
    assert!(candidates.contains(&top_str));
    assert!(!candidates.contains(&ext_other));
    assert_eq!(candidates.len(), 3);
}

#[test]
fn extend_navigation_candidates_with_receiver_collects_only_fitting_extensions() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         open class Base\n\
         class Sub : Base()\n\
         class Unrelated\n\
         fun Base.op(a: Int) {}\n\
         fun Sub.op(a: String) {}\n\
         fun Unrelated.op(a: Int) {}\n\
         fun op(a: Int) {}\n\
         fun caller(s: Sub) {\n\
             s.op(1)\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 7, 0);
    let call = call_expr(&ctx, "op");
    let recv_expr = match &ctx.bwsm.body.exprs[call] {
        Expr::Call {
            receiver: Some(r), ..
        } => *r,
        _ => unreachable!(),
    };
    let sub_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Sub"),
        &[],
        Nullability::NotNull,
    );
    ctx.in_progress
        .record_expr(recv_expr, InferTy::Resolved(sub_ty));

    let base_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 3,
    };
    let sub_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 4,
    };
    let unrelated_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 5,
    };
    let non_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 6,
    };

    let mut candidates = Vec::new();
    extend_navigation_candidates(&ctx, call, Some(recv_expr), "op", &mut candidates);

    assert!(candidates.contains(&base_ext));
    assert!(candidates.contains(&sub_ext));
    assert!(!candidates.contains(&unrelated_ext));
    assert!(!candidates.contains(&non_ext));
}

#[test]
fn has_low_priority_callee_checks_direct_and_inherited_members_and_in_scope_declarations() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         open class Base {\n\
             @kotlin.internal.LowPriorityInOverloadResolution\n\
             fun inheritedLow() {}\n\
             fun normal() {}\n\
         }\n\
         class Derived : Base() {\n\
             @kotlin.internal.LowPriorityInOverloadResolution\n\
             fun directLow() {}\n\
         }\n\
         class Plain\n\
         @kotlin.internal.LowPriorityInOverloadResolution\n\
         fun topLevelLow() {}\n\
         fun topLevelNormal() {}\n\
         fun caller() {\n\
             directLow()\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 5, 0);
    let call = call_expr(&ctx, "directLow");
    let derived_tid = resolve_class(db.db(), "demo", "Derived");
    let plain_tid = resolve_class(db.db(), "demo", "Plain");
    let derived_ty = applied_ty(db.db(), derived_tid, &[], Nullability::NotNull);
    let plain_ty = applied_ty(db.db(), plain_tid, &[], Nullability::NotNull);

    let derived_recv = ScopedReceiver {
        id: PropertyReceiver::Dispatch(derived_tid),
        ty: derived_ty,
        resolves_members: false,
        from_body_scope: false,
        smart_cast: false,
    };
    let plain_recv = ScopedReceiver {
        id: PropertyReceiver::Dispatch(plain_tid),
        ty: plain_ty,
        resolves_members: false,
        from_body_scope: false,
        smart_cast: false,
    };

    // Empty receivers list always returns false, even if a low-priority top-level fn is in scope.
    assert!(!has_low_priority_callee(&ctx, call, "topLevelLow", &[]));
    assert!(!has_low_priority_callee(&ctx, call, "directLow", &[]));

    // Direct low-priority member on `Derived`.
    assert!(has_low_priority_callee(
        &ctx,
        call,
        "directLow",
        &[derived_recv]
    ));
    // Inherited low-priority member from `Base`.
    assert!(has_low_priority_callee(
        &ctx,
        call,
        "inheritedLow",
        &[derived_recv]
    ));
    // Normal member on `Base` -> false.
    assert!(!has_low_priority_callee(
        &ctx,
        call,
        "normal",
        &[derived_recv]
    ));

    // Non-empty receiver without low-priority member still finds low-priority top-level function in scope.
    assert!(has_low_priority_callee(
        &ctx,
        call,
        "topLevelLow",
        &[plain_recv]
    ));
    assert!(!has_low_priority_callee(
        &ctx,
        call,
        "topLevelNormal",
        &[plain_recv]
    ));

    // Non-Applied receiver type (e.g. Error) skips member scan, still checks in_scope because non-empty.
    let err_recv = ScopedReceiver {
        id: PropertyReceiver::Dispatch(plain_tid),
        ty: Type::new_error(db.db()),
        resolves_members: false,
        from_body_scope: false,
        smart_cast: false,
    };
    assert!(has_low_priority_callee(
        &ctx,
        call,
        "topLevelLow",
        &[err_recv]
    ));
    assert!(!has_low_priority_callee(
        &ctx,
        call,
        "directLow",
        &[err_recv]
    ));
}

#[test]
fn map_candidate_for_shape_projects_kotlin_named_default_and_vararg_arguments() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         fun configure(a: Int, b: String = \"\", c: Boolean = false) {}\n\
         fun collect(head: Int, vararg tail: String) {}\n\
         fun caller() {\n\
             configure(c = true, a = 1)\n\
             configure(1)\n\
             configure(unknown = 1)\n\
             configure(1, \"x\", true, 99)\n\
             collect(1)\n\
             collect(1, \"a\", \"b\")\n\
             collect()\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let bool_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let cfg_name = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 0,
    };
    let cfg_cand =
        Candidate::of(&ctx, &cfg_name, Site::Declared).expect("expected configure candidate");

    // Reordered named arguments with omitted default `b`: params projected to `[Boolean, Int]`.
    let (c0, a0) = call_and_args(&ctx, "configure", 0);
    let mapped0 = map_candidate_for_shape(&ctx, c0, &a0, cfg_cand.clone())
        .expect("expected reordered named args to map");
    assert_eq!(mapped0.params, vec![bool_ty, int_ty]);
    assert_eq!(
        mapped0.kotlin_mapping.as_ref().map(|m| m.omitted_defaults),
        Some(1)
    );

    // Omitting both defaults `b` and `c`.
    let (c1, a1) = call_and_args(&ctx, "configure", 1);
    let mapped1 = map_candidate_for_shape(&ctx, c1, &a1, cfg_cand.clone())
        .expect("expected omitted defaults to map");
    assert_eq!(mapped1.params, vec![int_ty]);
    assert_eq!(
        mapped1.kotlin_mapping.as_ref().map(|m| m.omitted_defaults),
        Some(2)
    );

    // Unknown named argument -> None.
    let (c2, a2) = call_and_args(&ctx, "configure", 2);
    assert!(map_candidate_for_shape(&ctx, c2, &a2, cfg_cand.clone()).is_none());

    // Too many positional arguments -> None.
    let (c3, a3) = call_and_args(&ctx, "configure", 3);
    assert!(map_candidate_for_shape(&ctx, c3, &a3, cfg_cand).is_none());

    let col_name = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    };
    let col_cand =
        Candidate::of(&ctx, &col_name, Site::Declared).expect("expected collect candidate");

    // Vararg with 0 tail args -> maps to `[Int]`.
    let (v0, va0) = call_and_args(&ctx, "collect", 0);
    let vm0 = map_candidate_for_shape(&ctx, v0, &va0, col_cand.clone())
        .expect("expected 0 vararg elements to map");
    assert_eq!(vm0.params, vec![int_ty]);

    // Vararg with 2 tail args -> maps to `[Int, String, String]`.
    let (v1, va1) = call_and_args(&ctx, "collect", 1);
    let vm1 = map_candidate_for_shape(&ctx, v1, &va1, col_cand.clone())
        .expect("expected 2 vararg elements to map");
    assert_eq!(vm1.params, vec![int_ty, str_ty, str_ty]);

    // Missing required `head` -> None.
    let (v2, va2) = call_and_args(&ctx, "collect", 2);
    assert!(map_candidate_for_shape(&ctx, v2, &va2, col_cand).is_none());
}

#[test]
fn map_candidate_for_shape_falls_back_to_arity_for_java_and_unmapped_kotlin_candidates() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         public class JCaller {\n\
             void run() {\n\
                 foo(1, 2);\n\
                 foo(1);\n\
             }\n\
             void foo(int a, int b) {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package demo\n\
         fun kCaller() {\n\
             dyn(1, 2)\n\
             dyn(1)\n\
         }\n",
    );
    db.seal_workspace();

    let int_ty = prim_ty(db.db(), PrimitiveType::Int);

    // Java context bypasses Kotlin argument mapping and checks `takes_arity` directly.
    let j_ctx = context_for(db.db(), java_sf, 0, 0);
    let (jc0, ja0) = call_and_args(&j_ctx, "foo", 0);
    let (jc1, ja1) = call_and_args(&j_ctx, "foo", 1);
    let fixed_cand = make_candidate(ResolvedName::Error, "foo", vec![int_ty, int_ty], int_ty);
    assert!(map_candidate_for_shape(&j_ctx, jc0, &ja0, fixed_cand.clone()).is_some());
    assert!(map_candidate_for_shape(&j_ctx, jc1, &ja1, fixed_cand).is_none());

    let mut vararg_cand = make_candidate(ResolvedName::Error, "foo", vec![int_ty, int_ty], int_ty);
    vararg_cand.varargs = true;
    assert!(map_candidate_for_shape(&j_ctx, jc0, &ja0, vararg_cand.clone()).is_some());
    assert!(map_candidate_for_shape(&j_ctx, jc1, &ja1, vararg_cand).is_some());

    // Kotlin context with unmapped candidate (no declaration params) falls back to `takes_arity`.
    let k_ctx = context_for(db.db(), kt_sf, 0, 0);
    let (kc0, ka0) = call_and_args(&k_ctx, "dyn", 0);
    let (kc1, ka1) = call_and_args(&k_ctx, "dyn", 1);
    let unmapped = make_candidate(ResolvedName::Error, "dyn", vec![int_ty, int_ty], int_ty);
    let res = map_candidate_for_shape(&k_ctx, kc0, &ka0, unmapped.clone());
    assert!(res.is_some());
    assert!(res.expect("expected Some").kotlin_mapping.is_none());
    assert!(map_candidate_for_shape(&k_ctx, kc1, &ka1, unmapped).is_none());
}
