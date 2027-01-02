// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`settle_for_target`], [`Settled`], [`take_safe_call_receiver`],
//! [`take_receiver_test`], [`settle_receiver`], and [`settle_iterable`].

use smallvec::smallvec;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::unstable_smartcast::{
    Settled, results, settle_for_target, settle_iterable, settle_receiver, take_receiver_test,
    take_safe_call_receiver,
};
use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::context::{SmartcastDemand, UnstableTypeTest};
use vlie_type_model::{InferTy, InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use crate::common::{context_for, find_expr};

use super::{
    find_binding_named, find_call_named, find_lambdas, insert_member_cast, insert_member_type_test,
    insert_pending_local, kt_any, kt_char_seq, kt_db, kt_generic_ty, kt_int, kt_string,
    make_pending_local, member_cast,
};

#[test]
fn settle_for_target_handles_member_cast_declared_narrowed_neither_and_error() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var v: String? = null }\n\
         fun test(h: Holder) { use(h.v) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (_, args) = find_call_named(&ctx, "use");
    let read = args[0];

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_null = kt_string(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let int_nn = kt_int(db.db(), Nullability::NotNull);
    let err_ty = Type::new_error(db.db());

    // 0. Settled -> AsRead.
    assert_eq!(settle_for_target(&mut ctx, read, str_nn), Settled::AsRead);

    // 1. Target accepts declared (Any?) -> drops report, updates expr_ty to declared, returns AsDeclared.
    insert_member_cast(
        &mut ctx,
        read,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "v",
    );
    assert_eq!(
        settle_for_target(&mut ctx, read, any_null),
        Settled::AsDeclared(str_null)
    );
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&read));
    assert_eq!(ctx.expr_ty(read), InferTy::Resolved(str_null));

    // 2. Target accepts narrowed ONLY (String) -> keeps report and narrowed type, returns AsRead.
    insert_member_cast(
        &mut ctx,
        read,
        DiagnosticKind::KCustomGetterSmartcastImpossible,
        str_null,
        str_nn,
        "v",
    );
    assert_eq!(settle_for_target(&mut ctx, read, str_nn), Settled::AsRead);
    assert!(ctx.in_progress.unstable_smartcasts.contains_key(&read));
    assert_eq!(ctx.expr_ty(read), InferTy::Resolved(str_nn));

    // 3. Target accepts NEITHER declared nor narrowed (Int) -> drops report, returns AsDeclared.
    assert_eq!(
        settle_for_target(&mut ctx, read, int_nn),
        Settled::AsDeclared(str_null)
    );
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&read));
    assert_eq!(ctx.expr_ty(read), InferTy::Resolved(str_null));

    // 4. Error target -> `takes(declared)` is true -> drops report, returns AsDeclared.
    insert_member_cast(
        &mut ctx,
        read,
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        str_null,
        str_nn,
        "v",
    );
    assert_eq!(
        settle_for_target(&mut ctx, read, err_ty),
        Settled::AsDeclared(str_null)
    );
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&read));
}

#[test]
fn settle_for_target_filters_unstable_type_test_demands_by_target_acceptance() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var a: CharSequence = \"\"; var b: Any? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             var loc: Any? = null\n\
             val f = { loc = 1 }\n\
             use(if (c) h.a else h.b)\n\
             other(loc)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (_, use_args) = find_call_named(&ctx, "use");
    let (_, other_args) = find_call_named(&ctx, "other");
    let branch = use_args[0];
    let loc_read = other_args[0];
    let loc_binding = find_binding_named(&ctx, "loc");

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let cs_nn = kt_char_seq(db.db(), Nullability::NotNull);
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let int_nn = kt_int(db.db(), Nullability::NotNull);

    // 1. Target `CharSequence`: accepts `a`'s declared (`CharSequence`), rejects `b` and `loc` (`Any?`),
    //    accepts `narrowed` (`String`). Only `b` and `loc` should be demanded!
    let cast_a = member_cast(
        &ctx,
        branch,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        cs_nn,
        "String",
        "a",
    );
    let cast_b = member_cast(
        &ctx,
        branch,
        DiagnosticKind::KCrossModulePropertySmartcastImpossible,
        any_null,
        "String",
        "b",
    );
    let pend_loc = make_pending_local(
        &ctx,
        loc_read,
        loc_binding,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    ctx.in_progress
        .record_expr(branch, InferTy::Resolved(any_null));
    ctx.in_progress.unstable_type_tests.insert(
        branch,
        UnstableTypeTest {
            narrowed: str_nn,
            demands: smallvec![
                SmartcastDemand::Member(cast_a),
                SmartcastDemand::Member(cast_b),
                SmartcastDemand::Local(pend_loc),
            ],
        },
    );

    assert_eq!(
        settle_for_target(&mut ctx, branch, cs_nn),
        Settled::Reported
    );
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&branch));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KCrossModulePropertySmartcastImpossible
    );
    assert!(
        ctx.in_progress
            .pending_local_smartcasts
            .contains_key(&loc_read)
    );

    // 2. Target accepts declared (`Any?`) -> removes test, reports nothing, returns AsRead.
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress.pending_local_smartcasts.clear();
    insert_member_type_test(
        &mut ctx,
        branch,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "b",
    );
    assert_eq!(
        settle_for_target(&mut ctx, branch, any_null),
        Settled::AsRead
    );
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&branch));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 3. Target accepts NEITHER declared nor narrowed (`Int`) -> removes test, reports nothing, AsRead.
    insert_member_type_test(
        &mut ctx,
        branch,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "b",
    );
    assert_eq!(settle_for_target(&mut ctx, branch, int_nn), Settled::AsRead);
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&branch));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn settle_for_target_handles_single_and_branching_captured_locals() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(c: Boolean) {\n\
             var x: CharSequence = \"\"\n\
             var y: Any? = null\n\
             val fx = { x = \"a\" }\n\
             val fy = { y = 1 }\n\
             useBoth(if (c) x else y)\n\
             useNull(if (c) x else null)\n\
             useOne(x)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let bx = find_binding_named(&ctx, "x");
    let by = find_binding_named(&ctx, "y");
    let cs_nn = kt_char_seq(db.db(), Nullability::NotNull);
    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let null_ty = Type::new(db.db(), TypeKind::Never, Nullability::Nullable);

    // 1. Branching `if (c) x else y` with target `CharSequence`:
    //    `x` declared `CharSequence` fits target -> settled to declared;
    //    `y` declared `Any?` does NOT fit, narrowed `String` DOES fit -> kept unsuppressed;
    //    returns Settled::AsRead.
    let (_, both_args) = find_call_named(&ctx, "useBoth");
    let leaves = results(&ctx, both_args[0]);
    let rx = leaves
        .iter()
        .copied()
        .find(|&id| ctx.resolve_local(id) == Some(bx))
        .expect("x leaf");
    let ry = leaves
        .iter()
        .copied()
        .find(|&id| ctx.resolve_local(id) == Some(by))
        .expect("y leaf");
    insert_pending_local(
        &mut ctx,
        rx,
        bx,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        cs_nn,
        str_nn,
    );
    insert_pending_local(
        &mut ctx,
        ry,
        by,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );

    assert_eq!(
        settle_for_target(&mut ctx, both_args[0], cs_nn),
        Settled::AsRead
    );
    assert!(ctx.in_progress.pending_local_smartcasts[&rx].suppress_diagnostic);
    assert_eq!(ctx.expr_ty(rx), InferTy::Resolved(cs_nn));
    assert!(!ctx.in_progress.pending_local_smartcasts[&ry].suppress_diagnostic);

    // 2. Branching `if (c) x else null` with target `Any?`:
    //    `x` declared `CharSequence` + `null` -> joined declared is `CharSequence?` -> AsDeclared!
    let (_, null_args) = find_call_named(&ctx, "useNull");
    let null_leaves = results(&ctx, null_args[0]);
    let rx_null = null_leaves
        .iter()
        .copied()
        .find(|&id| ctx.resolve_local(id) == Some(bx))
        .expect("x leaf in null branch");
    let null_leaf = null_leaves
        .iter()
        .copied()
        .find(|&id| id != rx_null)
        .expect("null leaf");
    ctx.in_progress
        .record_expr(null_leaf, InferTy::Resolved(null_ty));
    insert_pending_local(
        &mut ctx,
        rx_null,
        bx,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        cs_nn,
        str_nn,
    );
    assert_eq!(
        settle_for_target(&mut ctx, null_args[0], any_null),
        Settled::AsDeclared(cs_nn.or_null(db.db()))
    );
    assert!(ctx.in_progress.pending_local_smartcasts[&rx_null].suppress_diagnostic);

    // 3. Single local with target `Int` (accepts neither declared nor narrowed) -> AsDeclared!
    let (_, one_args) = find_call_named(&ctx, "useOne");
    let int_nn = kt_int(db.db(), Nullability::NotNull);
    insert_pending_local(
        &mut ctx,
        one_args[0],
        bx,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        cs_nn,
        str_nn,
    );
    assert_eq!(
        settle_for_target(&mut ctx, one_args[0], int_nn),
        Settled::AsDeclared(cs_nn)
    );
    assert!(ctx.in_progress.pending_local_smartcasts[&one_args[0]].suppress_diagnostic);
}

#[test]
fn take_safe_call_receiver_reverts_member_local_and_type_test_with_lowering_facts() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         annotation class Ann\n\
         class Holder { var p: Any? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             var x: Any? = null\n\
             var stable: Any? = null\n\
             val fx = { x = 1 }\n\
             val fs = { stable = 2 }\n\
             val bm = if (c) { val z = 1; @Ann h.p } else null\n\
             val bx = if (c) { val z = 1; @Ann x } else null\n\
             stable?.toString()\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    ctx.record_lowering_facts = true;

    let lambdas = find_lambdas(&ctx);
    ctx.in_place_closures.insert(lambdas[1]);

    let ifs = crate::common::find_all_exprs_sorted(&ctx, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: Some(_),
                ..
            }
        )
    });
    assert_eq!(ifs.len(), 2);
    let Expr::If {
        then_branch: outer_m,
        ..
    } = ctx.bwsm.body.exprs[ifs[0]]
    else {
        unreachable!();
    };
    let Expr::If {
        then_branch: outer_x,
        ..
    } = ctx.bwsm.body.exprs[ifs[1]]
    else {
        unreachable!();
    };
    let Expr::SafeCall {
        receiver: safe_stable,
        ..
    } = ctx.bwsm.body.exprs[find_expr(&ctx, |e| matches!(e, Expr::SafeCall { .. }))]
    else {
        unreachable!();
    };

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // 1. Member receiver wrapped in `{ val z = 1; @Ann h.p }`.
    let inner_m = results(&ctx, outer_m)[0];
    ctx.in_progress
        .record_expr(outer_m, InferTy::Resolved(str_nn));
    insert_member_cast(
        &mut ctx,
        inner_m,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    take_safe_call_receiver(&mut ctx, outer_m);
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&inner_m));
    assert!(!ctx.smart_casts.contains(&inner_m));
    assert!(!ctx.smart_cast_declared_types.contains_key(&inner_m));
    assert_eq!(ctx.expr_ty(inner_m), InferTy::Resolved(any_null));
    assert_eq!(ctx.expr_ty(outer_m), InferTy::Resolved(any_null));

    // 2. Unstable captured local receiver wrapped in `{ val z = 1; @Ann x }`.
    let inner_x = results(&ctx, outer_x)[0];
    let bx = find_binding_named(&ctx, "x");
    ctx.in_progress
        .record_expr(outer_x, InferTy::Resolved(str_nn));
    insert_pending_local(
        &mut ctx,
        inner_x,
        bx,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    take_safe_call_receiver(&mut ctx, outer_x);
    assert!(ctx.in_progress.pending_local_smartcasts[&inner_x].suppress_diagnostic);
    assert!(!ctx.smart_casts.contains(&inner_x));
    assert!(!ctx.smart_cast_declared_types.contains_key(&inner_x));
    assert_eq!(ctx.expr_ty(inner_x), InferTy::Resolved(any_null));
    assert_eq!(ctx.expr_ty(outer_x), InferTy::Resolved(any_null));

    // 3. Stable in-place local receiver -> NOT reverted; type test on it IS removed.
    let recv_stable = safe_stable;
    let bs = find_binding_named(&ctx, "stable");
    insert_pending_local(
        &mut ctx,
        recv_stable,
        bs,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    insert_member_type_test(
        &mut ctx,
        recv_stable,
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        any_null,
        str_nn,
        "stable",
    );
    // Restore narrowed expr_ty since insert_member_type_test overwrote it with declared.
    ctx.in_progress
        .record_expr(recv_stable, InferTy::Resolved(str_nn));
    take_safe_call_receiver(&mut ctx, recv_stable);
    assert!(ctx.smart_casts.contains(&recv_stable));
    assert_eq!(ctx.expr_ty(recv_stable), InferTy::Resolved(str_nn));
    assert!(
        !ctx.in_progress
            .unstable_type_tests
            .contains_key(&recv_stable)
    );
}

#[test]
fn take_receiver_test_ignores_null_only_difference_and_takes_class_narrowing() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var p: Any? = null }\n\
         fun test(h: Holder) { h.p.toString() }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let recv = find_expr(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_null = kt_string(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // Absent -> None.
    assert!(take_receiver_test(&mut ctx, recv, any_null).is_none());

    // Null-only difference (`String?` vs `String`) -> None and entry stays in map.
    insert_member_type_test(
        &mut ctx,
        recv,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "p",
    );
    assert!(take_receiver_test(&mut ctx, recv, str_null).is_none());
    assert!(ctx.in_progress.unstable_type_tests.contains_key(&recv));

    // Class narrowing (`Any?` vs `String`) -> removes and returns Some(test).
    let taken = take_receiver_test(&mut ctx, recv, any_null);
    assert!(taken.is_some());
    assert_eq!(taken.expect("expected test").narrowed, str_nn);
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&recv));
}

#[test]
fn settle_receiver_handles_member_local_wrappers_and_pcla_semi_fix() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         annotation class Ann\n\
         class Holder { var p: Any? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             var x: Any? = null\n\
             val f = { x = 1 }\n\
             val bm = if (c) { val z = 1; @Ann h.p } else null\n\
             x.toString()\n\
             build().toString()\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let Expr::If {
        then_branch: outer_m,
        ..
    } = ctx.bwsm.body.exprs[find_expr(&ctx, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: Some(_),
                ..
            }
        )
    })]
    else {
        unreachable!();
    };
    let calls = crate::common::find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "toString"),
    );
    assert_eq!(calls.len(), 2);
    let recv_of = |c| match ctx.bwsm.body.exprs[c] {
        Expr::Call {
            receiver: Some(r), ..
        } => r,
        _ => unreachable!(),
    };
    let inner_m = results(&ctx, outer_m)[0];
    let recv_x = recv_of(calls[0]);
    let recv_pcla = recv_of(calls[1]);

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let bx = find_binding_named(&ctx, "x");

    // 1. Member receiver: `takes` returns false -> kept narrowed & report stays.
    ctx.in_progress
        .record_expr(outer_m, InferTy::Resolved(str_nn));
    insert_member_cast(
        &mut ctx,
        inner_m,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    settle_receiver(&mut ctx, outer_m, |_, declared| {
        assert_eq!(declared, any_null);
        false
    });
    assert!(ctx.in_progress.unstable_smartcasts.contains_key(&inner_m));
    assert_eq!(ctx.expr_ty(inner_m), InferTy::Resolved(str_nn));

    // 2. Member receiver: `takes` returns true -> report dropped, entire chain reverted to declared.
    settle_receiver(&mut ctx, outer_m, |_, _| true);
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&inner_m));
    assert_eq!(ctx.expr_ty(inner_m), InferTy::Resolved(any_null));
    assert_eq!(ctx.expr_ty(outer_m), InferTy::Resolved(any_null));

    // 3. Unstable captured local receiver: `takes` false -> unsuppressed; `takes` true -> suppressed,
    //    but local KEEPS its narrowed type!
    insert_pending_local(
        &mut ctx,
        recv_x,
        bx,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    settle_receiver(&mut ctx, recv_x, |_, _| false);
    assert!(!ctx.in_progress.pending_local_smartcasts[&recv_x].suppress_diagnostic);

    settle_receiver(&mut ctx, recv_x, |_, declared| {
        assert_eq!(declared, any_null);
        true
    });
    assert!(ctx.in_progress.pending_local_smartcasts[&recv_x].suppress_diagnostic);
    assert_eq!(ctx.expr_ty(recv_x), InferTy::Resolved(str_nn));

    // 4. PCLA receiver semi-fixation runs even when smartcasts are settled.
    let var_id = ctx.pcla.variable(recv_pcla, 0);
    let var_ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: var_id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    ctx.in_progress
        .record_expr(recv_pcla, InferTy::Resolved(var_ty));
    ctx.pcla.record(
        db.db(),
        var_id,
        Bound::lower(str_nn, BoundSource::Argument(0)),
        recv_pcla,
    );
    settle_receiver(&mut ctx, recv_pcla, |_, _| false);
    assert_eq!(ctx.expr_ty(recv_pcla), InferTy::Resolved(str_nn));
}

#[test]
fn settle_iterable_drops_null_only_member_cast_and_keeps_class_narrowing() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         annotation class Ann\n\
         class Holder { var xs: List<Int>? = null; var any: Any? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             val b = if (c) { val z = 1; @Ann h.xs } else null\n\
             other(h.any)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let Expr::If {
        then_branch: wrapped_xs,
        ..
    } = ctx.bwsm.body.exprs[find_expr(&ctx, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: Some(_),
                ..
            }
        )
    })]
    else {
        unreachable!();
    };
    let (_, other_args) = find_call_named(&ctx, "other");
    let inner_xs = results(&ctx, wrapped_xs)[0];
    let read_any = other_args[0];

    let int_nn = kt_int(db.db(), Nullability::NotNull);
    let list_nn = kt_generic_ty(
        db.db(),
        "kotlin.collections",
        "List",
        &[TypeArg::Invariant(int_nn)],
        Nullability::NotNull,
    );
    let list_null = list_nn.or_null(db.db());
    let any_null = kt_any(db.db(), Nullability::Nullable);

    // 1. Null-only narrowing (`List<Int>?` -> `List<Int>`) -> removed!
    insert_member_cast(
        &mut ctx,
        inner_xs,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        list_null,
        list_nn,
        "xs",
    );
    settle_iterable(&mut ctx, wrapped_xs);
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&inner_xs));

    // 2. Class narrowing (`Any?` -> `List<Int>`) -> kept!
    insert_member_cast(
        &mut ctx,
        read_any,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        list_nn,
        "any",
    );
    settle_iterable(&mut ctx, read_any);
    assert!(ctx.in_progress.unstable_smartcasts.contains_key(&read_any));
}
