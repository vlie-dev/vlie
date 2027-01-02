// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case tests for `unstable_smartcast`: Java no-ops, `K17006` implicit
//! invoke receivers, `Local` demands in `carry_to`/`settle_arguments`,
//! `record_lowering_facts == false`, `Error`-typed reads, and `search_known`
//! with `unstable_type_tests`.

use smallvec::smallvec;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::unstable_smartcast::{
    Settled, carry_to, declared_members, search_known, searches, settle_arguments,
    settle_for_target, settle_in_any_value, settle_in_nullable_value, settle_iterable,
    settle_receiver, take_asserted, take_copied, take_declared, take_safe_call_receiver,
};
use vlie_inference_context::context::{SmartcastDemand, UnstableTypeTest};
use vlie_type_model::{InferTy, Nullability, Type};

use crate::common::{StubWalk, context_for};

use super::{
    find_binding_named, find_call_named, insert_member_cast, insert_member_type_test,
    insert_pending_local, kt_any, kt_db, kt_int, kt_string, make_pending_local, top_fn_candidate,
};

#[test]
fn java_context_is_a_no_op_across_all_unstable_smartcast_entry_points() {
    let mut db = kt_db();
    let (java_sf, _) = db.add_java("package p;\nclass J { void run(Object x) { use(x); } }\n");
    db.seal_workspace();
    let mut ctx = context_for(db.db(), java_sf, 0, 0);
    let (_, args) = find_call_named(&ctx, "use");
    let arg = args[0];

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    insert_member_cast(
        &mut ctx,
        arg,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "x",
    );
    insert_member_type_test(
        &mut ctx,
        arg,
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        any_null,
        str_nn,
        "x",
    );

    settle_in_any_value(&mut ctx, arg);
    settle_in_nullable_value(&mut ctx, arg);
    take_safe_call_receiver(&mut ctx, arg);
    settle_iterable(&mut ctx, arg);
    take_asserted(&mut ctx, arg);
    carry_to(&mut ctx, arg, [arg], true);
    assert!(!take_declared(&mut ctx, arg));
    assert_eq!(take_copied(&mut ctx, arg), None);
    assert_eq!(settle_for_target(&mut ctx, arg, any_null), Settled::AsRead);
    assert!(searches(&ctx, &[arg], &[InferTy::Resolved(str_nn)]).is_none());
    assert!(declared_members(&ctx, &[arg], &[Some(str_nn)]).is_none());

    let mut receiver_called = false;
    settle_receiver(&mut ctx, arg, |_, _| {
        receiver_called = true;
        true
    });
    assert!(!receiver_called);

    let known_calls = std::cell::Cell::new(0usize);
    let known_res = search_known(&ctx, &[arg], &[Some(str_nn)], |k| {
        known_calls.set(known_calls.get() + 1);
        assert_eq!(k, &[Some(str_nn)]);
        Some("java")
    });
    assert_eq!(known_res, Some("java"));
    assert_eq!(known_calls.get(), 1);

    // None of the maps were mutated by Java no-ops.
    assert!(ctx.in_progress.unstable_smartcasts.contains_key(&arg));
    assert!(ctx.in_progress.unstable_type_tests.contains_key(&arg));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn settle_arguments_handles_local_demand_neither_fit_and_short_arg_tys() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         fun takeStr(s: String) {}\n\
         fun takeInt(n: Int) {}\n\
         fun takeTwo(a: String, b: String) {}\n\
         fun test() {\n\
             var x: Any? = null\n\
             val f = { x = 1 }\n\
             takeStr(x)\n\
             takeInt(x)\n\
             takeTwo(x, x)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 3, 0);
    let cand_str = top_fn_candidate(&ctx, file, 0);
    let cand_int = top_fn_candidate(&ctx, file, 1);
    let cand_two = top_fn_candidate(&ctx, file, 2);
    let bx = find_binding_named(&ctx, "x");

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // 1. Local demand inside `UnstableTypeTest`: `takeStr(x)` rejects `Any?` and accepts `String` ->
    //    re-inserts local demand into `pending_local_smartcasts`!
    let (call_str, args_str) = find_call_named(&ctx, "takeStr");
    let pend = make_pending_local(
        &ctx,
        args_str[0],
        bx,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    ctx.in_progress
        .record_expr(args_str[0], InferTy::Resolved(any_null));
    ctx.in_progress.unstable_type_tests.insert(
        args_str[0],
        UnstableTypeTest {
            narrowed: str_nn,
            demands: smallvec![SmartcastDemand::Local(pend)],
        },
    );
    let res_str = settle_arguments::<StubWalk>(
        &mut ctx,
        call_str,
        &cand_str,
        &args_str,
        &[InferTy::Resolved(any_null)],
    );
    assert_eq!(res_str, vec![InferTy::Resolved(str_nn)]);
    assert!(
        !ctx.in_progress
            .unstable_type_tests
            .contains_key(&args_str[0])
    );
    assert!(
        ctx.in_progress
            .pending_local_smartcasts
            .contains_key(&args_str[0])
    );

    // 2. Candidate `takeInt(x)` accepts NEITHER `Any?` nor `String` -> test is NOT reported!
    let (call_int, args_int) = find_call_named(&ctx, "takeInt");
    insert_member_type_test(
        &mut ctx,
        args_int[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "x",
    );
    let res_int = settle_arguments::<StubWalk>(
        &mut ctx,
        call_int,
        &cand_int,
        &args_int,
        &[InferTy::Resolved(any_null)],
    );
    assert_eq!(res_int, vec![InferTy::Resolved(str_nn)]);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(
        ctx.in_progress
            .unstable_type_tests
            .contains_key(&args_int[0])
    );

    // 3. `arg_tys` shorter than `args` -> safely iterates only `arg_tys.len()` without panicking.
    let (call_two, args_two) = find_call_named(&ctx, "takeTwo");
    assert_eq!(args_two.len(), 2);
    let res_short = settle_arguments::<StubWalk>(
        &mut ctx,
        call_two,
        &cand_two,
        &args_two,
        &[InferTy::Resolved(str_nn)],
    );
    assert_eq!(res_short, vec![InferTy::Resolved(str_nn)]);
}

#[test]
fn carry_to_applies_non_null_to_local_demand_and_handles_when_and_try() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var a: Any? = null; var b: Any? = null }\n\
         fun test(k: Int, h: Holder, fb: String) {\n\
             var x: Any? = null\n\
             val fx = { x = 1 }\n\
             useElvis(x ?: fb)\n\
             useWhen(when (k) { 1 -> h.a; 2 -> h.b; else -> fb })\n\
             useTry(try { h.a } catch (e: Exception) { fb })\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let bx = find_binding_named(&ctx, "x");
    let any_null = kt_any(db.db(), Nullability::Nullable);
    let any_nn = kt_any(db.db(), Nullability::NotNull);
    let str_null = kt_string(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // 1. Elvis with `SmartcastDemand::Local` at index 0 -> both declared and narrowed become non-null!
    let (_, elvis_args) = find_call_named(&ctx, "useElvis");
    let elvis_expr = elvis_args[0];
    let Expr::Elvis {
        expr: lhs,
        fallback: rhs,
    } = ctx.bwsm.body.exprs[elvis_expr]
    else {
        unreachable!();
    };
    let pend = make_pending_local(
        &ctx,
        lhs,
        bx,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_null,
    );
    ctx.in_progress
        .record_expr(elvis_expr, InferTy::Resolved(any_nn));
    ctx.in_progress.record_expr(rhs, InferTy::Resolved(str_nn));
    ctx.in_progress.unstable_type_tests.insert(
        lhs,
        UnstableTypeTest {
            narrowed: str_null,
            demands: smallvec![SmartcastDemand::Local(pend)],
        },
    );
    carry_to(&mut ctx, elvis_expr, [lhs, rhs], true);
    let carried = ctx
        .in_progress
        .unstable_type_tests
        .get(&elvis_expr)
        .expect("expected carried elvis test");
    assert_eq!(carried.narrowed, str_nn);
    match &carried.demands[0] {
        SmartcastDemand::Local(loc) => {
            assert_eq!(loc.declared, any_nn);
            assert_eq!(loc.narrowed, str_nn);
        }
        SmartcastDemand::Member(_) => panic!("expected Local demand"),
    }

    // 2. `when` with 3 arms carrying 2 member tests + 1 plain arm.
    let (_, when_args) = find_call_named(&ctx, "useWhen");
    let when_expr = when_args[0];
    let arm_bodies: Vec<_> = match &ctx.bwsm.body.exprs[when_expr] {
        Expr::Match { arms, .. } => arms.iter().map(|a| a.body).collect(),
        _ => unreachable!(),
    };
    assert_eq!(arm_bodies.len(), 3);
    ctx.in_progress
        .record_expr(when_expr, InferTy::Resolved(any_null));
    insert_member_type_test(
        &mut ctx,
        arm_bodies[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "a",
    );
    insert_member_type_test(
        &mut ctx,
        arm_bodies[1],
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        any_null,
        str_nn,
        "b",
    );
    ctx.in_progress
        .record_expr(arm_bodies[2], InferTy::Resolved(str_nn));
    carry_to(&mut ctx, when_expr, arm_bodies, false);
    let carried_when = ctx
        .in_progress
        .unstable_type_tests
        .get(&when_expr)
        .expect("expected carried when test");
    assert_eq!(carried_when.narrowed, str_nn);
    assert_eq!(carried_when.demands.len(), 2);

    // 3. `try`/`catch` carrying test from try body block.
    let (_, try_args) = find_call_named(&ctx, "useTry");
    let try_expr = try_args[0];
    let (try_body, catch_body) = match &ctx.bwsm.body.exprs[try_expr] {
        Expr::Try { body, catches, .. } => (*body, catches[0].body),
        _ => unreachable!(),
    };
    let inner_try = vlie_inference_call_selection::unstable_smartcast::results(&ctx, try_body)[0];
    ctx.in_progress
        .record_expr(try_expr, InferTy::Resolved(any_null));
    insert_member_type_test(
        &mut ctx,
        inner_try,
        DiagnosticKind::KCustomGetterSmartcastImpossible,
        any_null,
        str_nn,
        "a",
    );
    ctx.in_progress
        .record_expr(catch_body, InferTy::Resolved(str_nn));
    carry_to(&mut ctx, try_expr, [try_body, catch_body], false);
    let carried_try = ctx
        .in_progress
        .unstable_type_tests
        .get(&try_expr)
        .expect("expected carried try test");
    assert_eq!(carried_try.narrowed, str_nn);
    assert_eq!(carried_try.demands.len(), 1);
}

#[test]
fn safe_call_and_target_preserve_k17006_lowering_flag_false_and_error_read() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var p: Any? = null }\n\
         fun test(h: Holder) {\n\
             var inv: Any? = null\n\
             val f = { inv = 1 }\n\
             h.p?.toString()\n\
             inv?.toString()\n\
             use(h.p)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    // `record_lowering_facts` defaults to `false`.
    assert!(!ctx.record_lowering_facts);

    let safe_receivers: Vec<_> =
        crate::common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::SafeCall { .. }))
            .into_iter()
            .map(|sc| match ctx.bwsm.body.exprs[sc] {
                Expr::SafeCall { receiver, .. } => receiver,
                _ => unreachable!(),
            })
            .collect();
    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let err_ty = Type::new_error(db.db());

    // 1. With `record_lowering_facts == false`, pre-existing `smart_cast_declared_types` entry is untouched.
    let recv_m = safe_receivers[0];
    insert_member_cast(
        &mut ctx,
        recv_m,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    ctx.smart_cast_declared_types
        .insert(recv_m, (any_null, str_nn));
    take_safe_call_receiver(&mut ctx, recv_m);
    assert!(!ctx.smart_casts.contains(&recv_m));
    assert!(ctx.smart_cast_declared_types.contains_key(&recv_m));

    // 2. K17006 (`KSmartcastImpossibleOnImplicitInvokeReceiver`) is NOT treated as `waiting_local`:
    //    `take_safe_call_receiver` leaves `pending_local_smartcasts` unsuppressed and `settle_for_target`
    //    returns `Settled::AsRead` without suppressing.
    let recv_inv = safe_receivers[1];
    let b_inv = find_binding_named(&ctx, "inv");
    insert_pending_local(
        &mut ctx,
        recv_inv,
        b_inv,
        DiagnosticKind::KSmartcastImpossibleOnImplicitInvokeReceiver,
        any_null,
        str_nn,
    );
    take_safe_call_receiver(&mut ctx, recv_inv);
    assert!(!ctx.in_progress.pending_local_smartcasts[&recv_inv].suppress_diagnostic);
    assert_eq!(
        settle_for_target(&mut ctx, recv_inv, any_null),
        Settled::AsRead
    );
    assert!(!ctx.in_progress.pending_local_smartcasts[&recv_inv].suppress_diagnostic);

    // 3. `settle_for_target` on member whose recorded `expr_ty` is `Error` with target `String`
    //    (`!takes(declared) && takes(Error)` is true) -> keeps report, returns `Settled::AsRead`.
    let (_, use_args) = find_call_named(&ctx, "use");
    insert_member_cast(
        &mut ctx,
        use_args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        err_ty,
        "p",
    );
    assert_eq!(
        settle_for_target(&mut ctx, use_args[0], str_nn),
        Settled::AsRead
    );
    assert!(
        ctx.in_progress
            .unstable_smartcasts
            .contains_key(&use_args[0])
    );
}

#[test]
fn search_known_short_circuits_when_declared_succeeds_and_respects_none_slots() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var p: Any? = null }\n\
         fun test(h: Holder) { f(h.p) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (_, args) = find_call_named(&ctx, "f");
    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    insert_member_cast(
        &mut ctx,
        args[0],
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );

    // When `known` carries `Some(String)` != `Some(Any?)`, declared succeeds on the first
    // pass and does not invoke the narrowed pass.
    let passes_hit = std::cell::RefCell::new(Vec::new());
    let res_hit = search_known(&ctx, &args, &[Some(str_nn)], |k| {
        passes_hit.borrow_mut().push(k.to_vec());
        Some(kt_int(db.db(), Nullability::NotNull))
    });
    assert_eq!(res_hit, Some(kt_int(db.db(), Nullability::NotNull)));
    assert_eq!(*passes_hit.borrow(), vec![vec![Some(any_null)]]);

    // When `known` has `None` at the unstable slot, no declared/narrowed split applies.
    let passes_none = std::cell::Cell::new(0usize);
    let res_none = search_known(&ctx, &args, &[None], |k| {
        passes_none.set(passes_none.get() + 1);
        assert_eq!(k, &[None]);
        None::<()>
    });
    assert_eq!(res_none, None);
    assert_eq!(passes_none.get(), 1);
}
