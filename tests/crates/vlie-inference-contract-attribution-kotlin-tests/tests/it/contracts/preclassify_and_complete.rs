// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_contract_attribution_kotlin::contracts::preclassify_in_place_closures`]
//! and [`vlie_inference_contract_attribution_kotlin::contracts::complete_lambda_classification`].

use vlie_binary_declarations::InvocationKind;
use vlie_declaration_index::declared_nested_type_id;
use vlie_hir_queries::Expr;
use vlie_inference_context::context::LambdaReceiver;
use vlie_inference_contract_attribution_kotlin::contracts::{
    complete_lambda_classification, preclassify_in_place_closures, record_in_place_lambda_args,
};
use vlie_salsa::TestDb;
use vlie_type_model::Nullability;

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, member_index_named, resolve_class,
};
use crate::contracts::{
    add_java_lang_stubs, bind_local_type, call_single_lambda, context_for_class_member,
    context_for_top_level_named, find_call_named, find_calls_named,
};

#[test]
fn preclassify_is_noop_for_java_and_for_kotlin_without_captured_mutable_locals() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         public class JavaDemo {\n\
             void go(Runnable r) { r.run(); }\n\
             void entry() {\n\
                 int x = 0;\n\
                 go(() -> { int y = x; });\n\
             }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         fun runOnce(f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         fun onlyImmutableVal() {\n\
             val x = 1\n\
             runOnce { val y = x }\n\
         }\n\
         fun unmutatedVar() {\n\
             var x = 1\n\
             x = 2\n\
             runOnce { val y = x }\n\
         }\n",
    );
    db.seal_workspace();

    // Java body: no-op.
    let java_cls = resolve_class(db.db(), "demo", "JavaDemo");
    let entry_idx = member_index_named(db.db(), java_cls, "entry");
    let mut java_ctx = context_for(db.db(), java_sf, 0, entry_idx);
    preclassify_in_place_closures(&mut java_ctx);
    assert!(java_ctx.unclassified_closures.is_empty());
    assert!(java_ctx.in_place_lambdas.is_empty());
    assert!(java_ctx.in_place_closures.is_empty());

    // Kotlin with only immutable `val` captured: `captured_mutable_locals` is empty -> no-op.
    let mut val_ctx = context_for_top_level_named(db.db(), kt_sf, "onlyImmutableVal");
    assert!(val_ctx.captured_mutable_locals.is_empty());
    preclassify_in_place_closures(&mut val_ctx);
    assert!(val_ctx.unclassified_closures.is_empty());
    assert!(val_ctx.in_place_lambdas.is_empty());
    assert!(val_ctx.in_place_closures.is_empty());

    // Kotlin with `var` mutated only outside closures (only read inside lambda) -> no-op.
    let mut read_ctx = context_for_top_level_named(db.db(), kt_sf, "unmutatedVar");
    assert!(read_ctx.captured_mutable_locals.is_empty());
    preclassify_in_place_closures(&mut read_ctx);
    assert!(read_ctx.unclassified_closures.is_empty());
    assert!(read_ctx.in_place_lambdas.is_empty());
    assert!(read_ctx.in_place_closures.is_empty());
}

#[test]
fn preclassify_classifies_receiverless_calls_across_contract_inline_escaping_and_unresolved() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         annotation class Mark\n\
         fun runOnce(f: () -> Unit) {\n\
             contract { callsInPlace(f, InvocationKind.EXACTLY_ONCE) }\n\
             f()\n\
         }\n\
         inline fun runInline(f: () -> Unit) { f() }\n\
         fun runEscaping(f: () -> Unit) {}\n\
         fun driver() {\n\
             var count = 0\n\
             runOnce { count = 1 }\n\
             runOnce(@Mark { count = 2 })\n\
             runInline { count = 3 }\n\
             runEscaping { count = 4 }\n\
             unknownHelper { count = 5 }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for_top_level_named(db.db(), sf, "driver");
    assert!(!ctx.captured_mutable_locals.is_empty());

    let once_calls = find_calls_named(&ctx, "runOnce");
    assert_eq!(once_calls.len(), 2);
    let once_lam = call_single_lambda(&ctx, once_calls[0]);
    let annotated_lam = call_single_lambda(&ctx, once_calls[1]);
    let inline_lam = call_single_lambda(&ctx, find_call_named(&ctx, "runInline"));
    let escaping_lam = call_single_lambda(&ctx, find_call_named(&ctx, "runEscaping"));
    let unknown_lam = call_single_lambda(&ctx, find_call_named(&ctx, "unknownHelper"));

    preclassify_in_place_closures(&mut ctx);

    // Every receiverless call completes classification during prepass.
    assert!(ctx.unclassified_closures.is_empty());

    // Contract calls (plain and annotated) get both `ExactlyOnce` and `in_place_closures`.
    assert_eq!(
        ctx.in_place_lambdas.get(&once_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&once_lam));
    assert_eq!(
        ctx.in_place_lambdas.get(&annotated_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&annotated_lam));

    // Inline call without contract gets `in_place_closures` only.
    assert_eq!(ctx.in_place_lambdas.get(&inline_lam), None);
    assert!(ctx.in_place_closures.contains(&inline_lam));

    // Escaping and unresolved calls are in neither map.
    assert_eq!(ctx.in_place_lambdas.get(&escaping_lam), None);
    assert!(!ctx.in_place_closures.contains(&escaping_lam));
    assert_eq!(ctx.in_place_lambdas.get(&unknown_lam), None);
    assert!(!ctx.in_place_closures.contains(&unknown_lam));
}

#[test]
fn preclassify_resolves_bound_local_receivers_and_defers_unbound_or_complex_receivers() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         class Runner {\n\
             fun exec(block: () -> Unit) {\n\
                 contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }\n\
                 block()\n\
             }\n\
             fun escape(block: () -> Unit) {}\n\
         }\n\
         class Holder(val runner: Runner)\n\
         fun makeRunner(): Runner = Runner()\n\
         fun driver(known: Runner, unknown: Runner, holder: Holder) {\n\
             var x = 0\n\
             known.exec { x = 1 }\n\
             known.escape { x = 2 }\n\
             unknown.exec { x = 3 }\n\
             makeRunner().exec { x = 4 }\n\
             holder.runner.exec { x = 5 }\n\
         }\n",
    );
    db.seal_workspace();

    let runner_id = resolve_class(db.db(), "demo", "Runner");
    let runner_ty = applied_ty(db.db(), runner_id, &[], Nullability::NotNull);

    let mut ctx = context_for_top_level_named(db.db(), sf, "driver");
    // Only bind `known`; leave `unknown` unbound to verify deferred classification.
    bind_local_type(&mut ctx, "known", runner_ty);

    let exec_calls = find_calls_named(&ctx, "exec");
    assert_eq!(exec_calls.len(), 4);
    let known_exec_lam = call_single_lambda(&ctx, exec_calls[0]);
    let unknown_exec_lam = call_single_lambda(&ctx, exec_calls[1]);
    let call_recv_lam = call_single_lambda(&ctx, exec_calls[2]);
    let field_recv_lam = call_single_lambda(&ctx, exec_calls[3]);
    let known_escape_lam = call_single_lambda(&ctx, find_call_named(&ctx, "escape"));

    preclassify_in_place_closures(&mut ctx);

    // `known.exec` and `known.escape` were preclassified immediately.
    assert!(!ctx.unclassified_closures.contains(&known_exec_lam));
    assert_eq!(
        ctx.in_place_lambdas.get(&known_exec_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&known_exec_lam));

    assert!(!ctx.unclassified_closures.contains(&known_escape_lam));
    assert_eq!(ctx.in_place_lambdas.get(&known_escape_lam), None);
    assert!(!ctx.in_place_closures.contains(&known_escape_lam));

    // Unbound local, call-result receiver, and field-access receiver stay unclassified.
    for deferred in [unknown_exec_lam, call_recv_lam, field_recv_lam] {
        assert!(
            ctx.unclassified_closures.contains(&deferred),
            "expected {deferred:?} to stay in unclassified_closures"
        );
        assert_eq!(ctx.in_place_lambdas.get(&deferred), None);
        assert!(!ctx.in_place_closures.contains(&deferred));
    }
}

#[test]
fn preclassify_resolves_plain_this_qualified_this_and_extension_this_receivers() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         class Outer {\n\
             fun runOuter(block: () -> Unit) {\n\
                 contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }\n\
                 block()\n\
             }\n\
             fun selfUse() {\n\
                 var v = 0\n\
                 this.runOuter { v = 1 }\n\
             }\n\
             inner class Inner {\n\
                 fun runInner(block: () -> Unit) {\n\
                     contract { callsInPlace(block, InvocationKind.AT_LEAST_ONCE) }\n\
                     block()\n\
                 }\n\
                 fun qualifiedUse() {\n\
                     var v = 0\n\
                     this.runInner { v = 1 }\n\
                     this@Outer.runOuter { v = 2 }\n\
                 }\n\
             }\n\
         }\n\
         fun Outer.extUse() {\n\
             var v = 0\n\
             this.runOuter { v = 1 }\n\
             this@extUse.runOuter { v = 2 }\n\
         }\n",
    );
    db.seal_workspace();

    let outer = resolve_class(db.db(), "demo", "Outer");
    let inner = declared_nested_type_id(db.db(), outer, "Inner").expect("Inner");

    // 1. Plain `this.runOuter { }` inside `Outer`.
    let mut self_ctx = context_for_class_member(db.db(), sf, outer, "selfUse");
    let self_lam = call_single_lambda(&self_ctx, find_call_named(&self_ctx, "runOuter"));
    preclassify_in_place_closures(&mut self_ctx);
    assert!(self_ctx.unclassified_closures.is_empty());
    assert_eq!(
        self_ctx.in_place_lambdas.get(&self_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(self_ctx.in_place_closures.contains(&self_lam));

    // 2. Both `this.runInner { }` and `this@Outer.runOuter { }` inside `Outer.Inner`.
    let mut inner_ctx = context_for_class_member(db.db(), sf, inner, "qualifiedUse");
    let inner_lam = call_single_lambda(&inner_ctx, find_call_named(&inner_ctx, "runInner"));
    let outer_lam = call_single_lambda(&inner_ctx, find_call_named(&inner_ctx, "runOuter"));
    preclassify_in_place_closures(&mut inner_ctx);
    assert!(inner_ctx.unclassified_closures.is_empty());
    assert_eq!(
        inner_ctx.in_place_lambdas.get(&inner_lam),
        Some(&InvocationKind::AtLeastOnce)
    );
    assert!(inner_ctx.in_place_closures.contains(&inner_lam));
    assert_eq!(
        inner_ctx.in_place_lambdas.get(&outer_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(inner_ctx.in_place_closures.contains(&outer_lam));

    // 3. `this` and `this@extUse` inside top-level extension function `Outer.extUse`.
    let mut ext_ctx = context_for_top_level_named(db.db(), sf, "extUse");
    let ext_calls = find_calls_named(&ext_ctx, "runOuter");
    assert_eq!(ext_calls.len(), 2);
    let lam_plain = call_single_lambda(&ext_ctx, ext_calls[0]);
    let lam_qual = call_single_lambda(&ext_ctx, ext_calls[1]);
    preclassify_in_place_closures(&mut ext_ctx);
    assert!(ext_ctx.unclassified_closures.is_empty());
    for lam in [lam_plain, lam_qual] {
        assert_eq!(
            ext_ctx.in_place_lambdas.get(&lam),
            Some(&InvocationKind::ExactlyOnce)
        );
        assert!(ext_ctx.in_place_closures.contains(&lam));
    }
}

#[test]
fn preclassify_resolves_lambda_receiver_this_when_lambda_scope_is_bound() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         class Scope {\n\
             fun step(block: () -> Unit) {\n\
                 contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }\n\
                 block()\n\
             }\n\
         }\n\
         fun withScope(block: Scope.() -> Unit) {\n\
             contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }\n\
             Scope().block()\n\
         }\n\
         fun driver() {\n\
             var n = 0\n\
             withScope {\n\
                 this.step { n = 1 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let scope_id = resolve_class(db.db(), "demo", "Scope");
    let scope_ty = applied_ty(db.db(), scope_id, &[], Nullability::NotNull);

    let mut ctx = context_for_top_level_named(db.db(), sf, "driver");
    let outer_call = find_call_named(&ctx, "withScope");
    let outer_lam = call_single_lambda(&ctx, outer_call);
    let inner_call = find_call_named(&ctx, "step");
    let inner_lam = call_single_lambda(&ctx, inner_call);

    // Bind the enclosing lambda's receiver scope so `kotlin_this` resolves `this` inside it.
    let this_expr = find_expr(&ctx, |e| matches!(e, Expr::This { .. }));
    let this_scope = ctx.bwsm.scopes.expr_scopes[&this_expr];
    let lam_scope = ctx
        .bwsm
        .scopes
        .lambda_scopes(this_scope)
        .next()
        .expect("enclosing lambda scope");
    ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: outer_lam,
            ty: scope_ty,
        },
    );

    preclassify_in_place_closures(&mut ctx);

    assert!(ctx.unclassified_closures.is_empty());
    assert_eq!(
        ctx.in_place_lambdas.get(&outer_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert_eq!(
        ctx.in_place_lambdas.get(&inner_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&outer_lam));
    assert!(ctx.in_place_closures.contains(&inner_lam));
}

#[test]
fn preclassify_handles_nested_lambdas_loops_non_local_jumps_and_local_fn_mutations() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         inline fun runOnce(block: () -> Unit) {\n\
             contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }\n\
             block()\n\
         }\n\
         inline fun runLoop(block: () -> Unit) {\n\
             contract { callsInPlace(block, InvocationKind.AT_LEAST_ONCE) }\n\
             block()\n\
         }\n\
         fun escape(block: () -> Unit) {}\n\
         fun nestedAndLoops(cond: Boolean) {\n\
             var acc = 0\n\
             runOnce {\n\
                 escape { acc = 1 }\n\
             }\n\
             escape {\n\
                 runOnce { acc = 2 }\n\
             }\n\
             while (cond) {\n\
                 runLoop {\n\
                     acc = 3\n\
                     if (cond) break\n\
                 }\n\
             }\n\
         }\n\
         fun localFnTriggersPreclassify() {\n\
             var flag = 0\n\
             fun mutate() { flag = 1 }\n\
             runOnce { val r = flag }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for_top_level_named(db.db(), sf, "nestedAndLoops");
    assert!(!ctx.captured_mutable_locals.is_empty());

    let once_calls = find_calls_named(&ctx, "runOnce");
    let escape_calls = find_calls_named(&ctx, "escape");
    let loop_call = find_call_named(&ctx, "runLoop");

    assert_eq!(once_calls.len(), 2);
    assert_eq!(escape_calls.len(), 2);

    let outer_once = call_single_lambda(&ctx, once_calls[0]);
    let inner_escape = call_single_lambda(&ctx, escape_calls[0]);
    let outer_escape = call_single_lambda(&ctx, escape_calls[1]);
    let inner_once = call_single_lambda(&ctx, once_calls[1]);
    let loop_lam = call_single_lambda(&ctx, loop_call);

    preclassify_in_place_closures(&mut ctx);

    assert!(ctx.unclassified_closures.is_empty());

    // Outer `runOnce` and inner `runOnce` are each classified independently of their sibling.
    assert_eq!(
        ctx.in_place_lambdas.get(&outer_once),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&outer_once));
    assert_eq!(ctx.in_place_lambdas.get(&inner_escape), None);
    assert!(!ctx.in_place_closures.contains(&inner_escape));

    assert_eq!(ctx.in_place_lambdas.get(&outer_escape), None);
    assert!(!ctx.in_place_closures.contains(&outer_escape));
    assert_eq!(
        ctx.in_place_lambdas.get(&inner_once),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&inner_once));

    // Loop-nested `runLoop` with non-local `break` is still classified `AtLeastOnce`.
    assert_eq!(
        ctx.in_place_lambdas.get(&loop_lam),
        Some(&InvocationKind::AtLeastOnce)
    );
    assert!(ctx.in_place_closures.contains(&loop_lam));

    // Mutation in a local function populates `captured_mutable_locals` so sibling `runOnce` preclassifies.
    let mut local_ctx = context_for_top_level_named(db.db(), sf, "localFnTriggersPreclassify");
    assert!(!local_ctx.captured_mutable_locals.is_empty());
    let sib_lam = call_single_lambda(&local_ctx, find_call_named(&local_ctx, "runOnce"));
    preclassify_in_place_closures(&mut local_ctx);
    assert!(local_ctx.unclassified_closures.is_empty());
    assert_eq!(
        local_ctx.in_place_lambdas.get(&sib_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(local_ctx.in_place_closures.contains(&sib_lam));
}

#[test]
fn complete_lambda_classification_removes_only_matching_direct_and_annotated_lambdas() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         annotation class Mark\n\
         class Runner {\n\
             fun exec(x: Int, a: () -> Unit, b: () -> Unit) {}\n\
         }\n\
         fun makeRunner(): Runner = Runner()\n\
         fun driver() {\n\
             var v = 0\n\
             makeRunner().exec(1, { v = 1 }, @Mark { v = 2 })\n\
             makeRunner().exec(2, { v = 3 }, { v = 4 })\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for_top_level_named(db.db(), sf, "driver");
    let calls = find_calls_named(&ctx, "exec");
    assert_eq!(calls.len(), 2);

    preclassify_in_place_closures(&mut ctx);

    let args0 = match &ctx.bwsm.body.exprs[calls[0]] {
        Expr::Call { args, .. } => args.clone(),
        _ => panic!("expected call 0"),
    };
    let args1 = match &ctx.bwsm.body.exprs[calls[1]] {
        Expr::Call { args, .. } => args.clone(),
        _ => panic!("expected call 1"),
    };
    let lams0 = crate::contracts::call_lambda_args(&ctx, calls[0]);
    let lams1 = crate::contracts::call_lambda_args(&ctx, calls[1]);
    assert_eq!(lams0.len(), 2);
    assert_eq!(lams1.len(), 2);

    // Prepass left all four deferred lambdas in `unclassified_closures`.
    for lam in lams0.iter().chain(lams1.iter()) {
        assert!(ctx.unclassified_closures.contains(lam));
    }

    // Seed an existing `in_place_lambdas` / `in_place_closures` entry on `lams0[0]` to verify preservation.
    ctx.in_place_lambdas
        .insert(lams0[0], InvocationKind::Optional);
    ctx.in_place_closures.insert(lams0[0]);

    // Empty slice is a no-op.
    complete_lambda_classification(&mut ctx, &[]);
    assert_eq!(ctx.unclassified_closures.len(), 4);

    // Completing call 0 removes both its plain and annotated lambdas while ignoring the `Int` arg
    // and leaving call 1's lambdas intact.
    complete_lambda_classification(&mut ctx, &args0);
    assert!(!ctx.unclassified_closures.contains(&lams0[0]));
    assert!(!ctx.unclassified_closures.contains(&lams0[1]));
    assert!(ctx.unclassified_closures.contains(&lams1[0]));
    assert!(ctx.unclassified_closures.contains(&lams1[1]));

    // Previously recorded in-place facts on `lams0[0]` remain untouched.
    assert_eq!(
        ctx.in_place_lambdas.get(&lams0[0]),
        Some(&InvocationKind::Optional)
    );
    assert!(ctx.in_place_closures.contains(&lams0[0]));

    // Completing call 1 drains the remainder.
    complete_lambda_classification(&mut ctx, &args1);
    assert!(ctx.unclassified_closures.is_empty());
}

#[test]
fn enclosing_member_method_resolves_without_explicit_receiver() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         class Worker {\n\
             fun scoped(block: () -> Unit) {\n\
                 contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }\n\
                 block()\n\
             }\n\
             inline fun inlined(block: () -> Unit) {\n\
                 block()\n\
             }\n\
             fun runWork() {\n\
                 scoped { }\n\
                 inlined { }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let worker = resolve_class(db.db(), "demo", "Worker");
    let mut ctx = context_for_class_member(db.db(), sf, worker, "runWork");

    let scoped_call = find_call_named(&ctx, "scoped");
    let scoped_lam = call_single_lambda(&ctx, scoped_call);
    record_in_place_lambda_args(&mut ctx, scoped_call, None);
    assert_eq!(
        ctx.in_place_lambdas.get(&scoped_lam),
        Some(&InvocationKind::ExactlyOnce)
    );
    assert!(ctx.in_place_closures.contains(&scoped_lam));

    let inlined_call = find_call_named(&ctx, "inlined");
    let inlined_lam = call_single_lambda(&ctx, inlined_call);
    record_in_place_lambda_args(&mut ctx, inlined_call, None);
    assert_eq!(ctx.in_place_lambdas.get(&inlined_lam), None);
    assert!(ctx.in_place_closures.contains(&inlined_lam));
}
