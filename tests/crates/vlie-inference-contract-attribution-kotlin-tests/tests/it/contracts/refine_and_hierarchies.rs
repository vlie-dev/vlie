// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for overload intersection, class hierarchy / override / local-class
//! candidate filtering, and
//! [`vlie_inference_contract_attribution_kotlin::contracts::refine_selected_in_place_lambda_args`].

use vlie_binary_declarations::InvocationKind;
use vlie_declaration_index::source_facade;
use vlie_hir_queries::{Expr, local_class_type_id};
use vlie_inference_contract_attribution_kotlin::contracts::{
    record_in_place_lambda_args, refine_selected_in_place_lambda_args,
};
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, member_index_named, resolve_class,
};
use crate::contracts::{
    add_java_lang_stubs, call_lambda_args, call_single_lambda, context_for_class_member,
    context_for_top_level_named, find_call_named, find_calls_named, member_indices_named,
    top_level_index_named, top_level_indices_named,
};

#[test]
fn overloaded_call_intersects_invocation_kinds_across_all_lattice_pairs() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         fun bothOnce(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun bothOnce(x: String, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun onceAndAtLeast(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun onceAndAtLeast(x: String, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_LEAST_ONCE) }\n\
             f()\n\
         }\n\
         fun atLeastAndOnce(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_LEAST_ONCE) }\n\
             f()\n\
         }\n\
         fun atLeastAndOnce(x: String, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun onceAndAtMost(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun onceAndAtMost(x: String, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_MOST_ONCE) }\n\
         }\n\
         fun atMostAndOnce(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_MOST_ONCE) }\n\
         }\n\
         fun atMostAndOnce(x: String, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun bothAtLeast(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_LEAST_ONCE) }\n\
             f()\n\
         }\n\
         fun bothAtLeast(x: String, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_LEAST_ONCE) }\n\
             f()\n\
         }\n\
         fun bothAtMost(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_MOST_ONCE) }\n\
         }\n\
         fun bothAtMost(x: String, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_MOST_ONCE) }\n\
         }\n\
         fun atLeastAndAtMost(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_LEAST_ONCE) }\n\
             f()\n\
         }\n\
         fun atLeastAndAtMost(x: String, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.AT_MOST_ONCE) }\n\
         }\n\
         fun onceAndUnknown(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun onceAndUnknown(x: String, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.UNKNOWN) }\n\
         }\n\
         fun onceAndInline(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         inline fun onceAndInline(x: String, f: () -> Unit) {\n\
             f()\n\
         }\n\
         fun onceAndEscaping(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun onceAndEscaping(x: String, f: () -> Unit) {}\n\
         fun diffArity(f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun diffArity(x: Int, f: () -> Unit) {}\n\
         fun caller() {\n\
             bothOnce(1) { }\n\
             onceAndAtLeast(1) { }\n\
             atLeastAndOnce(1) { }\n\
             onceAndAtMost(1) { }\n\
             atMostAndOnce(1) { }\n\
             bothAtLeast(1) { }\n\
             bothAtMost(1) { }\n\
             atLeastAndAtMost(1) { }\n\
             onceAndUnknown(1) { }\n\
             onceAndInline(1) { }\n\
             onceAndEscaping(1) { }\n\
             diffArity { }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for_top_level_named(db.db(), sf, "caller");

    let expectations = [
        ("bothOnce", Some(InvocationKind::ExactlyOnce), true),
        ("onceAndAtLeast", Some(InvocationKind::AtLeastOnce), true),
        ("atLeastAndOnce", Some(InvocationKind::AtLeastOnce), true),
        ("onceAndAtMost", Some(InvocationKind::Optional), true),
        ("atMostAndOnce", Some(InvocationKind::Optional), true),
        ("bothAtLeast", Some(InvocationKind::AtLeastOnce), true),
        ("bothAtMost", Some(InvocationKind::Optional), true),
        ("atLeastAndAtMost", None, true),
        ("onceAndUnknown", None, true),
        ("onceAndInline", None, true),
        ("onceAndEscaping", None, false),
        ("diffArity", Some(InvocationKind::ExactlyOnce), true),
    ];

    for (name, expected_kind, expected_in_place) in expectations {
        let call_id = find_call_named(&ctx, name);
        let lam = call_single_lambda(&ctx, call_id);
        record_in_place_lambda_args(&mut ctx, call_id, None);
        assert_eq!(
            ctx.in_place_lambdas.get(&lam).copied(),
            expected_kind,
            "kind mismatch for `{name}`"
        );
        assert_eq!(
            ctx.in_place_closures.contains(&lam),
            expected_in_place,
            "in_place_closures mismatch for `{name}`"
        );
    }
}

#[test]
fn class_hierarchy_inheritance_overrides_private_members_and_overloads() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         open class Base {\n\
             open fun inheritedContract(f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
                 f()\n\
             }\n\
             open fun upgradedInSub(f: () -> Unit) {}\n\
             open fun downgradedInSub(f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
                 f()\n\
             }\n\
             open fun overloaded(x: Int, f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
                 f()\n\
             }\n\
             private fun hiddenInBase(x: Int, f: () -> Unit) {}\n\
         }\n\
         class Sub : Base() {\n\
             override fun upgradedInSub(f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.AT_LEAST_ONCE) }\n\
                 f()\n\
             }\n\
             override fun downgradedInSub(f: () -> Unit) {}\n\
             fun overloaded(x: String, f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.AT_MOST_ONCE) }\n\
             }\n\
             fun hiddenInBase(x: Int, f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
                 f()\n\
             }\n\
             private fun privateSibling(x: String, f: () -> Unit) {}\n\
             fun callInside(s: Sub) {\n\
                 s.privateSibling(\"a\") { }\n\
             }\n\
         }\n\
         open class WithOpen {\n\
             open fun secretClash(f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
                 f()\n\
             }\n\
         }\n\
         class SubWithPrivate : WithOpen() {\n\
             private fun secretClash(f: () -> Unit) {}\n\
             fun insideCall(self: SubWithPrivate) {\n\
                 self.secretClash { }\n\
             }\n\
         }\n\
         fun outside(sub: Sub, subPriv: SubWithPrivate) {\n\
             sub.inheritedContract { }\n\
             sub.upgradedInSub { }\n\
             sub.downgradedInSub { }\n\
             sub.overloaded(1) { }\n\
             sub.hiddenInBase(1) { }\n\
             subPriv.secretClash { }\n\
         }\n",
    );
    db.seal_workspace();

    let sub = resolve_class(db.db(), "demo", "Sub");
    let sub_priv = resolve_class(db.db(), "demo", "SubWithPrivate");
    let sub_ty = InferTy::Resolved(applied_ty(db.db(), sub, &[], Nullability::NotNull));
    let sub_priv_ty = InferTy::Resolved(applied_ty(db.db(), sub_priv, &[], Nullability::NotNull));

    let mut ctx = context_for_top_level_named(db.db(), sf, "outside");

    // Inherited contract without override stays `ExactlyOnce`.
    let inh_call = find_call_named(&ctx, "inheritedContract");
    let inh_lam = call_single_lambda(&ctx, inh_call);
    record_in_place_lambda_args(&mut ctx, inh_call, Some(&sub_ty));
    assert_eq!(
        ctx.in_place_lambdas.get(&inh_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&inh_lam));

    // Subclass override replaces escaping superclass method with `AtLeastOnce`.
    let up_call = find_call_named(&ctx, "upgradedInSub");
    let up_lam = call_single_lambda(&ctx, up_call);
    record_in_place_lambda_args(&mut ctx, up_call, Some(&sub_ty));
    assert_eq!(
        ctx.in_place_lambdas.get(&up_lam),
        Some(&InvocationKind::AtLeastOnce)
    );
    assert!(ctx.in_place_closures.contains(&up_lam));

    // Subclass escaping override replaces superclass `ExactlyOnce` contract.
    let down_call = find_call_named(&ctx, "downgradedInSub");
    let down_lam = call_single_lambda(&ctx, down_call);
    record_in_place_lambda_args(&mut ctx, down_call, Some(&sub_ty));
    assert_eq!(ctx.in_place_lambdas.get(&down_lam), None);
    assert!(!ctx.in_place_closures.contains(&down_lam));

    // Non-overridden superclass overload `overloaded(Int, f)` + subclass `overloaded(String, f)`:
    // `ExactlyOnce` intersected with `Optional` yields `Optional` + `in_place_closures`.
    let ov_call = find_call_named(&ctx, "overloaded");
    let ov_lam = call_single_lambda(&ctx, ov_call);
    record_in_place_lambda_args(&mut ctx, ov_call, Some(&sub_ty));
    assert_eq!(
        ctx.in_place_lambdas.get(&ov_lam),
        Some(&InvocationKind::Optional)
    );
    assert!(ctx.in_place_closures.contains(&ov_lam));

    // Private method in `Base` is NOT inherited, so `Sub.hiddenInBase` keeps `ExactlyOnce`.
    let hid_call = find_call_named(&ctx, "hiddenInBase");
    let hid_lam = call_single_lambda(&ctx, hid_call);
    record_in_place_lambda_args(&mut ctx, hid_call, Some(&sub_ty));
    assert_eq!(
        ctx.in_place_lambdas.get(&hid_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&hid_lam));

    // Outside `SubWithPrivate`, its private `secretClash` is inaccessible, so `WithOpen.secretClash` wins.
    let clash_call = find_call_named(&ctx, "secretClash");
    let clash_lam = call_single_lambda(&ctx, clash_call);
    record_in_place_lambda_args(&mut ctx, clash_call, Some(&sub_priv_ty));
    assert_eq!(
        ctx.in_place_lambdas.get(&clash_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&clash_lam));

    // Inside `SubWithPrivate`, its private `secretClash` is visible and does not override `WithOpen.secretClash`,
    // so both candidates remain and intersection with the escaping private method clears in-place status.
    let mut inside_ctx = context_for_class_member(db.db(), sf, sub_priv, "insideCall");
    let inside_call = find_call_named(&inside_ctx, "secretClash");
    let inside_lam = call_single_lambda(&inside_ctx, inside_call);
    record_in_place_lambda_args(&mut inside_ctx, inside_call, Some(&sub_priv_ty));
    assert_eq!(inside_ctx.in_place_lambdas.get(&inside_lam), None);
    assert!(!inside_ctx.in_place_closures.contains(&inside_lam));
}

#[test]
fn type_parameter_upper_bound_and_local_class_inheritance_and_overrides() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         open class BaseRunner {\n\
             open fun inherited(f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
                 f()\n\
             }\n\
             open fun overridden(f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
                 f()\n\
             }\n\
         }\n\
         class GenericHost<T : BaseRunner> {\n\
             fun runBound(t: T) {\n\
                 t.inherited { }\n\
             }\n\
         }\n\
         fun localHost() {\n\
             class LocalSub : BaseRunner() {\n\
                 override fun overridden(f: () -> Unit) {}\n\
             }\n\
             val local = LocalSub()\n\
             local.inherited { }\n\
             local.overridden { }\n\
         }\n",
    );
    db.seal_workspace();

    // 1. Type parameter `T : BaseRunner` resolves member classes from upper bound.
    let generic_host = resolve_class(db.db(), "demo", "GenericHost");
    let mut gen_ctx = context_for_class_member(db.db(), sf, generic_host, "runBound");
    let t_param = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: generic_host,
            index: 0,
        },
        Nullability::NotNull,
    );
    let t_infer = InferTy::Resolved(t_param);
    let bound_call = find_call_named(&gen_ctx, "inherited");
    let bound_lam = call_single_lambda(&gen_ctx, bound_call);
    record_in_place_lambda_args(&mut gen_ctx, bound_call, Some(&t_infer));
    assert_eq!(
        gen_ctx.in_place_lambdas.get(&bound_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(gen_ctx.in_place_closures.contains(&bound_lam));

    // 2. Local class inheriting `BaseRunner`: non-overridden method inherits contract,
    //    while overridden method in local class produces Opaque and shadows superclass contract.
    let mut local_ctx = context_for_top_level_named(db.db(), sf, "localHost");
    let local_id = local_class_type_id(db.db(), &local_ctx.bwsm.body, local_ctx.func, 0)
        .expect("LocalSub TypeId");
    let local_ty = InferTy::Resolved(applied_ty(db.db(), local_id, &[], Nullability::NotNull));

    let inh_call = find_call_named(&local_ctx, "inherited");
    let inh_lam = call_single_lambda(&local_ctx, inh_call);
    record_in_place_lambda_args(&mut local_ctx, inh_call, Some(&local_ty));
    assert_eq!(
        local_ctx.in_place_lambdas.get(&inh_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(local_ctx.in_place_closures.contains(&inh_lam));

    let ov_call = find_call_named(&local_ctx, "overridden");
    let ov_lam = call_single_lambda(&local_ctx, ov_call);
    record_in_place_lambda_args(&mut local_ctx, ov_call, Some(&local_ty));
    assert_eq!(local_ctx.in_place_lambdas.get(&ov_lam), None);
    assert!(!local_ctx.in_place_closures.contains(&ov_lam));
}

#[test]
fn refine_selected_upgrades_from_ambiguous_or_escaping_sibling_overloads() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         class Service {\n\
             fun exec(x: Int, f: () -> Unit) {}\n\
             fun exec(x: String, f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
                 f()\n\
             }\n\
             fun multi(x: Int, f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.AT_LEAST_ONCE) }\n\
                 f()\n\
             }\n\
             fun multi(x: String, f: () -> Unit) {\n\
                 contract { callsInPlace(f, InvocationKind.AT_MOST_ONCE) }\n\
             }\n\
             inline fun inl(x: Int, f: () -> Unit) { f() }\n\
             fun inl(x: String, f: () -> Unit) {}\n\
         }\n\
         fun caller(svc: Service) {\n\
             svc.exec(\"ok\") { }\n\
             svc.multi(1) { }\n\
             svc.multi(\"ok\") { }\n\
             svc.inl(1) { }\n\
         }\n",
    );
    db.seal_workspace();

    let svc = resolve_class(db.db(), "demo", "Service");
    let svc_ty = InferTy::Resolved(applied_ty(db.db(), svc, &[], Nullability::NotNull));

    let exec_indices = member_indices_named(db.db(), svc, "exec");
    let multi_indices = member_indices_named(db.db(), svc, "multi");
    let inl_indices = member_indices_named(db.db(), svc, "inl");
    assert_eq!(exec_indices.len(), 2);
    assert_eq!(multi_indices.len(), 2);
    assert_eq!(inl_indices.len(), 2);

    let mut ctx = context_for_top_level_named(db.db(), sf, "caller");

    // 1. `exec`: escaping sibling blocks `record_in_place_lambda_args`; refining to overload 1 unlocks `ExactlyOnce`.
    let exec_call = find_call_named(&ctx, "exec");
    let exec_lam = call_single_lambda(&ctx, exec_call);
    record_in_place_lambda_args(&mut ctx, exec_call, Some(&svc_ty));
    assert_eq!(ctx.in_place_lambdas.get(&exec_lam), None);
    assert!(!ctx.in_place_closures.contains(&exec_lam));

    ctx.unclassified_closures.insert(exec_lam);
    ctx.in_progress
        .call_resolutions
        .insert(exec_call, Some((svc, exec_indices[1])));
    refine_selected_in_place_lambda_args(&mut ctx, exec_call);
    assert!(!ctx.unclassified_closures.contains(&exec_lam));
    assert_eq!(
        ctx.in_place_lambdas.get(&exec_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&exec_lam));

    // 2. `multi`: `AtLeastOnce` vs `Optional` initially produces `None` kind; refining picks each exact kind.
    let multi_calls = find_calls_named(&ctx, "multi");
    assert_eq!(multi_calls.len(), 2);
    let m0_lam = call_single_lambda(&ctx, multi_calls[0]);
    let m1_lam = call_single_lambda(&ctx, multi_calls[1]);

    record_in_place_lambda_args(&mut ctx, multi_calls[0], Some(&svc_ty));
    record_in_place_lambda_args(&mut ctx, multi_calls[1], Some(&svc_ty));
    assert_eq!(ctx.in_place_lambdas.get(&m0_lam), None);
    assert_eq!(ctx.in_place_lambdas.get(&m1_lam), None);
    assert!(ctx.in_place_closures.contains(&m0_lam));
    assert!(ctx.in_place_closures.contains(&m1_lam));

    ctx.in_progress
        .call_resolutions
        .insert(multi_calls[0], Some((svc, multi_indices[0])));
    ctx.in_progress
        .call_resolutions
        .insert(multi_calls[1], Some((svc, multi_indices[1])));
    refine_selected_in_place_lambda_args(&mut ctx, multi_calls[0]);
    refine_selected_in_place_lambda_args(&mut ctx, multi_calls[1]);
    assert_eq!(
        ctx.in_place_lambdas.get(&m0_lam),
        Some(&InvocationKind::AtLeastOnce)
    );
    assert_eq!(
        ctx.in_place_lambdas.get(&m1_lam),
        Some(&InvocationKind::Optional)
    );

    // 3. `inl`: escaping sibling blocks `inline` overload; refining selects inline -> `in_place_closures` only.
    let inl_call = find_call_named(&ctx, "inl");
    let inl_lam = call_single_lambda(&ctx, inl_call);
    record_in_place_lambda_args(&mut ctx, inl_call, Some(&svc_ty));
    assert!(!ctx.in_place_closures.contains(&inl_lam));

    ctx.in_progress
        .call_resolutions
        .insert(inl_call, Some((svc, inl_indices[0])));
    refine_selected_in_place_lambda_args(&mut ctx, inl_call);
    assert_eq!(ctx.in_place_lambdas.get(&inl_lam), None);
    assert!(ctx.in_place_closures.contains(&inl_lam));
}

#[test]
fn refine_selected_can_override_preclassification_downward_and_handles_facades_and_named_args() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (lib_sf, _) = db.add_kotlin(
        "package lib\n\
         import kotlin.contracts.*\n\
         class Box\n\
         fun Box.extWork(a: () -> Unit, b: () -> Unit) {\n\
             contract {\n\
                 callsInPlace(a, InvocationKind.EXACTLY_ONCE)\n\
                 callsInPlace(b, InvocationKind.AT_MOST_ONCE)\n\
             }\n\
             a()\n\
         }\n\
         fun topWork(x: Int, f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun topWork(x: String, f: () -> Unit) {}\n\
         inline fun topNoInline(noinline f: () -> Unit) { f() }\n",
    );
    let (use_sf, _) = db.add_kotlin(
        "package use\n\
         import lib.Box\n\
         import lib.extWork\n\
         import lib.topWork\n\
         import lib.topNoInline\n\
         annotation class Mark\n\
         fun driver(box: Box) {\n\
             box.extWork(b = @Mark { }, a = { })\n\
             topWork(\"str\") { }\n\
             topNoInline { }\n\
         }\n",
    );
    db.seal_workspace();

    let facade = source_facade(db.db(), lib_sf).expect("lib facade");
    let ext_idx = top_level_index_named(db.db(), lib_sf, "extWork");
    let top_indices = top_level_indices_named(db.db(), lib_sf, "topWork");
    let noinline_idx = top_level_index_named(db.db(), lib_sf, "topNoInline");
    assert_eq!(top_indices.len(), 2);

    let mut ctx = context_for_top_level_named(db.db(), use_sf, "driver");

    // 1. File-facade extension function strips synthetic `$this$` param and maps named/annotated args.
    let ext_call = find_call_named(&ctx, "extWork");
    let ext_lams = call_lambda_args(&ctx, ext_call);
    assert_eq!(ext_lams.len(), 2);
    ctx.unclassified_closures.insert(ext_lams[0]);
    ctx.unclassified_closures.insert(ext_lams[1]);
    ctx.in_progress
        .call_resolutions
        .insert(ext_call, Some((facade, ext_idx)));
    refine_selected_in_place_lambda_args(&mut ctx, ext_call);
    assert!(!ctx.unclassified_closures.contains(&ext_lams[0]));
    assert!(!ctx.unclassified_closures.contains(&ext_lams[1]));
    // Arg 0 is `b` (Optional), arg 1 is `a` (ExactlyOnce).
    assert_eq!(
        ctx.in_place_lambdas.get(&ext_lams[0]),
        Some(&InvocationKind::Optional)
    );
    assert_eq!(
        ctx.in_place_lambdas.get(&ext_lams[1]),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&ext_lams[0]));
    assert!(ctx.in_place_closures.contains(&ext_lams[1]));

    // 2. Speculative downgrade: pre-seed `ExactlyOnce` + `in_place_closures`, then refine to escaping overload.
    let top_call = find_call_named(&ctx, "topWork");
    let top_lam = call_single_lambda(&ctx, top_call);
    ctx.in_place_lambdas
        .insert(top_lam, InvocationKind::ExactlyOnce);
    ctx.in_place_closures.insert(top_lam);
    ctx.unclassified_closures.insert(top_lam);
    ctx.in_progress
        .call_resolutions
        .insert(top_call, Some((facade, top_indices[1])));
    refine_selected_in_place_lambda_args(&mut ctx, top_call);
    assert!(!ctx.unclassified_closures.contains(&top_lam));
    assert_eq!(ctx.in_place_lambdas.get(&top_lam), None);
    assert!(!ctx.in_place_closures.contains(&top_lam));

    // 3. Refining to `noinline` clears pre-seeded in-place state.
    let noinline_call = find_call_named(&ctx, "topNoInline");
    let noinline_lam = call_single_lambda(&ctx, noinline_call);
    ctx.in_place_lambdas
        .insert(noinline_lam, InvocationKind::AtLeastOnce);
    ctx.in_place_closures.insert(noinline_lam);
    ctx.in_progress
        .call_resolutions
        .insert(noinline_call, Some((facade, noinline_idx)));
    refine_selected_in_place_lambda_args(&mut ctx, noinline_call);
    assert_eq!(ctx.in_place_lambdas.get(&noinline_lam), None);
    assert!(!ctx.in_place_closures.contains(&noinline_lam));
}

#[test]
fn refine_selected_early_return_guards_preserve_existing_state() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (kt_sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         class Target {\n\
             val prop: Int = 1\n\
             fun twoArgs(a: Int, b: () -> Unit) {\n\
                 contract { callsInPlace(b, InvocationKind.EXACTLY_ONCE) }\n\
                 b()\n\
             }\n\
         }\n\
         fun host(t: Target) {\n\
             class Local {\n\
                 fun run(f: () -> Unit) { f() }\n\
             }\n\
             t.twoArgs(1) { }\n\
             noLambdas(1)\n\
         }\n\
         fun noLambdas(x: Int) {}\n",
    );
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         public class JavaGuard {\n\
             void accept(Runnable r) { r.run(); }\n\
             void entry() { accept(() -> {}); }\n\
         }\n",
    );
    db.seal_workspace();

    let target = resolve_class(db.db(), "demo", "Target");
    let prop_idx = member_index_named(db.db(), target, "prop");
    let two_args_idx = member_index_named(db.db(), target, "twoArgs");

    let mut ctx = context_for_top_level_named(db.db(), kt_sf, "host");
    let call_id = find_call_named(&ctx, "twoArgs");
    let lam = call_single_lambda(&ctx, call_id);
    let local_id = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0).expect("Local TypeId");

    // Seed sentinel values to prove every guard exits without mutating maps.
    ctx.unclassified_closures.insert(lam);
    ctx.in_place_lambdas.insert(lam, InvocationKind::Optional);
    ctx.in_place_closures.insert(lam);

    // 1. No `call_resolutions` entry -> no-op.
    refine_selected_in_place_lambda_args(&mut ctx, call_id);
    assert!(ctx.unclassified_closures.contains(&lam));
    assert_eq!(
        ctx.in_place_lambdas.get(&lam),
        Some(&InvocationKind::Optional)
    );

    // 2. `call_resolutions` has `None` -> no-op.
    ctx.in_progress.call_resolutions.insert(call_id, None);
    refine_selected_in_place_lambda_args(&mut ctx, call_id);
    assert!(ctx.unclassified_closures.contains(&lam));

    // 3. `owner` is a local class (`is_local_or_anonymous`) -> no-op.
    ctx.in_progress
        .call_resolutions
        .insert(call_id, Some((local_id, 0)));
    refine_selected_in_place_lambda_args(&mut ctx, call_id);
    assert!(ctx.unclassified_closures.contains(&lam));

    // 4. Out-of-bounds `member_index` -> no-op.
    ctx.in_progress
        .call_resolutions
        .insert(call_id, Some((target, 999)));
    refine_selected_in_place_lambda_args(&mut ctx, call_id);
    assert!(ctx.unclassified_closures.contains(&lam));

    // 5. Selected member is a property (not a method) -> `match_member_candidate` returns None -> no-op.
    ctx.in_progress
        .call_resolutions
        .insert(call_id, Some((target, prop_idx)));
    refine_selected_in_place_lambda_args(&mut ctx, call_id);
    assert!(ctx.unclassified_closures.contains(&lam));

    // 6. Non-call ExprId and call with no lambda arguments -> no-op.
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    ctx.in_progress
        .call_resolutions
        .insert(lit, Some((target, two_args_idx)));
    refine_selected_in_place_lambda_args(&mut ctx, lit);
    let no_lam_call = find_call_named(&ctx, "noLambdas");
    ctx.in_progress
        .call_resolutions
        .insert(no_lam_call, Some((target, two_args_idx)));
    refine_selected_in_place_lambda_args(&mut ctx, no_lam_call);
    assert!(ctx.unclassified_closures.contains(&lam));

    // 7. Java context -> immediate no-op even with a valid resolution recorded.
    let java_cls = resolve_class(db.db(), "demo", "JavaGuard");
    let accept_idx = member_index_named(db.db(), java_cls, "accept");
    let entry_idx = member_index_named(db.db(), java_cls, "entry");
    let mut java_ctx = context_for(db.db(), java_sf, 0, entry_idx);
    let java_call = find_call_named(&java_ctx, "accept");
    let java_lam = call_single_lambda(&java_ctx, java_call);
    java_ctx.unclassified_closures.insert(java_lam);
    java_ctx
        .in_progress
        .call_resolutions
        .insert(java_call, Some((java_cls, accept_idx)));
    refine_selected_in_place_lambda_args(&mut java_ctx, java_call);
    assert!(java_ctx.unclassified_closures.contains(&java_lam));
    assert!(java_ctx.in_place_lambdas.is_empty());
    assert!(java_ctx.in_place_closures.is_empty());
}
