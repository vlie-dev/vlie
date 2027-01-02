// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`take_declared`], [`take_copied`], [`take_asserted`], and [`carry_to`].

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::unstable_smartcast::{
    carry_to, results, take_asserted, take_copied, take_declared,
};
use vlie_inference_context::context::{Expected, SmartcastDemand};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::common::{context_for, find_all_exprs_sorted, find_expr};

use super::{
    find_assignments, find_binding_named, find_call_named, find_lambdas, insert_member_cast,
    insert_member_type_test, insert_pending_local, kt_any, kt_char_seq, kt_db, kt_string,
};

#[test]
fn take_declared_reverts_member_chain_and_records_unstable_type_test() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         annotation class Ann\n\
         class Holder { var p: Any? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             val b = if (c) { val z = 1; @Ann h.p } else null\n\
             other(h.p)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let Expr::If {
        then_branch: outer, ..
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
    let inner = results(&ctx, outer)[0];
    let (_, other_args) = find_call_named(&ctx, "other");
    let plain = other_args[0];

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // Settled -> false.
    assert!(!take_declared(&mut ctx, outer));

    for kind in [
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        DiagnosticKind::KCustomGetterSmartcastImpossible,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible,
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        DiagnosticKind::KCrossModulePropertySmartcastImpossible,
    ] {
        ctx.in_progress
            .record_expr(outer, InferTy::Resolved(str_nn));
        insert_member_cast(&mut ctx, inner, kind, any_null, str_nn, "p");

        // Unrelated expression -> false.
        assert!(!take_declared(&mut ctx, plain));

        // Wrapped member -> true, reverts whole chain, creates UnstableTypeTest on inner.
        assert!(take_declared(&mut ctx, outer));
        assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&inner));
        assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(any_null));
        assert_eq!(ctx.expr_ty(outer), InferTy::Resolved(any_null));

        let test = ctx
            .in_progress
            .unstable_type_tests
            .remove(&inner)
            .expect("expected UnstableTypeTest");
        assert_eq!(test.narrowed, str_nn);
        assert_eq!(test.demands.len(), 1);
        match &test.demands[0] {
            SmartcastDemand::Member(cast) => {
                assert_eq!(cast.declared, any_null);
                assert_eq!(cast.report.kind, kind);
            }
            SmartcastDemand::Local(_) => panic!("expected Member demand"),
        }
    }
}

#[test]
fn take_copied_handles_member_escaping_local_type_preserving_alias_and_in_place_local() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var p: Any? = null }\n\
         fun test(h: Holder) {\n\
             var breaking: Any? = null\n\
             var preserving: Any = \"init\"\n\
             var inPlace: Any? = null\n\
             val fBreak = { breaking = 1 }\n\
             val fPreserve = { preserving = \"stillStr\" }\n\
             val fInPlace = { inPlace = 2 }\n\
             useMember(h.p)\n\
             useBreak(breaking)\n\
             usePreserve(preserving)\n\
             useInPlace(inPlace)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let lambdas = find_lambdas(&ctx);
    assert_eq!(lambdas.len(), 3);
    ctx.in_place_closures.insert(lambdas[2]);

    // Record that `preserving = "stillStr"` writes a `String`, preserving the narrowing!
    let assigns = find_assignments(&ctx);
    assert_eq!(assigns.len(), 3);
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let any_nn = kt_any(db.db(), Nullability::NotNull);
    let any_null = kt_any(db.db(), Nullability::Nullable);
    ctx.record_assignment_value(assigns[1], Some(InferTy::Resolved(str_nn)));

    // 1. Member cast -> delegates to take_declared and returns declared type.
    let (_, m_args) = find_call_named(&ctx, "useMember");
    insert_member_cast(
        &mut ctx,
        m_args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    assert_eq!(
        take_copied(&mut ctx, m_args[0]),
        Some(InferTy::Resolved(any_null))
    );
    assert!(ctx.in_progress.unstable_type_tests.contains_key(&m_args[0]));

    // 2. Escaping breaking local -> suppresses diagnostic, removes smart_cast, returns declared.
    let (_, b_args) = find_call_named(&ctx, "useBreak");
    let b_binding = find_binding_named(&ctx, "breaking");
    insert_pending_local(
        &mut ctx,
        b_args[0],
        b_binding,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    assert_eq!(
        take_copied(&mut ctx, b_args[0]),
        Some(InferTy::Resolved(any_null))
    );
    assert!(ctx.in_progress.pending_local_smartcasts[&b_args[0]].suppress_diagnostic);
    assert!(!ctx.smart_casts.contains(&b_args[0]));
    assert_eq!(ctx.expr_ty(b_args[0]), InferTy::Resolved(any_null));

    // 3. Type-preserving escaping local (`preserving = "stillStr"`):
    //    `local_declared_type` is None (write preserves String), BUT `aliased_declared_type`
    //    checks identity (`narrowed: None`) -> returns Some(Any), reverts & drops smart_cast!
    let (_, p_args) = find_call_named(&ctx, "usePreserve");
    let p_binding = find_binding_named(&ctx, "preserving");
    insert_pending_local(
        &mut ctx,
        p_args[0],
        p_binding,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_nn,
        str_nn,
    );
    assert_eq!(
        take_copied(&mut ctx, p_args[0]),
        Some(InferTy::Resolved(any_nn))
    );
    assert!(ctx.in_progress.pending_local_smartcasts[&p_args[0]].suppress_diagnostic);
    assert!(!ctx.smart_casts.contains(&p_args[0]));
    assert_eq!(ctx.expr_ty(p_args[0]), InferTy::Resolved(any_nn));

    // 4. In-place closure local -> stable for aliasing too -> returns None!
    let (_, ip_args) = find_call_named(&ctx, "useInPlace");
    let ip_binding = find_binding_named(&ctx, "inPlace");
    insert_pending_local(
        &mut ctx,
        ip_args[0],
        ip_binding,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    assert_eq!(take_copied(&mut ctx, ip_args[0]), None);
    assert!(ctx.smart_casts.contains(&ip_args[0]));
    assert_eq!(ctx.expr_ty(ip_args[0]), InferTy::Resolved(str_nn));
}

#[test]
fn take_copied_joins_declared_types_for_branching_captured_locals_and_null() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(c: Boolean) {\n\
             var x: CharSequence = \"\"\n\
             var y: String = \"\"\n\
             val fx = { x = \"a\" }\n\
             val fy = { y = \"b\" }\n\
             copyBoth(if (c) x else y)\n\
             copyNull(if (c) x else null)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let bx = find_binding_named(&ctx, "x");
    let by = find_binding_named(&ctx, "y");
    let cs_nn = kt_char_seq(db.db(), Nullability::NotNull);
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let null_ty = Type::new(db.db(), TypeKind::Never, Nullability::Nullable);

    // 1. `if (c) x else y` -> joined declared of CharSequence and String is CharSequence.
    let (_, both_args) = find_call_named(&ctx, "copyBoth");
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
        str_nn,
        str_nn,
    );
    assert_eq!(
        take_copied(&mut ctx, both_args[0]),
        Some(InferTy::Resolved(cs_nn))
    );
    assert!(ctx.in_progress.pending_local_smartcasts[&rx].suppress_diagnostic);
    assert!(ctx.in_progress.pending_local_smartcasts[&ry].suppress_diagnostic);
    assert!(!ctx.smart_casts.contains(&rx));
    assert!(!ctx.smart_casts.contains(&ry));
    assert_eq!(ctx.expr_ty(both_args[0]), InferTy::Resolved(cs_nn));

    // 2. `if (c) x else null` -> joined declared is CharSequence?.
    let (_, null_args) = find_call_named(&ctx, "copyNull");
    let null_leaves = results(&ctx, null_args[0]);
    let rx2 = null_leaves
        .iter()
        .copied()
        .find(|&id| ctx.resolve_local(id) == Some(bx))
        .expect("x leaf");
    let nl = null_leaves
        .iter()
        .copied()
        .find(|&id| id != rx2)
        .expect("null leaf");
    ctx.in_progress.record_expr(nl, InferTy::Resolved(null_ty));
    insert_pending_local(
        &mut ctx,
        rx2,
        bx,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        cs_nn,
        str_nn,
    );
    assert_eq!(
        take_copied(&mut ctx, null_args[0]),
        Some(InferTy::Resolved(cs_nn.or_null(db.db())))
    );
    assert_eq!(
        ctx.expr_ty(null_args[0]),
        InferTy::Resolved(cs_nn.or_null(db.db()))
    );
}

#[test]
fn take_asserted_handles_member_known_escaping_local_and_unclassified_closure_paths() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var p: Any? = null }\n\
         fun test(h: Holder) {\n\
             var a: Any? = null\n\
             var b: Any? = null\n\
             var c: Any? = null\n\
             var d: String? = null\n\
             val fa = { a = 1 }\n\
             val fb = { b = 2 }\n\
             val fc = { c = 3 }\n\
             val fd = { d = null }\n\
             h.p!!\n\
             a!!\n\
             b!!\n\
             c!!\n\
             d!!\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let lambdas = find_lambdas(&ctx);
    assert_eq!(lambdas.len(), 4);
    // `fb` and `fc` are still unclassified; `fa` is known escaping; `fd` is in-place.
    ctx.unclassified_closures.insert(lambdas[1]);
    ctx.unclassified_closures.insert(lambdas[2]);
    ctx.in_place_closures.insert(lambdas[3]);

    let asserts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::NotNullAssert(_)));
    assert_eq!(asserts.len(), 5);
    let operand_of = |a| match ctx.bwsm.body.exprs[a] {
        Expr::NotNullAssert(inner) => inner,
        _ => unreachable!(),
    };
    let op_member = operand_of(asserts[0]);
    let op_a = operand_of(asserts[1]);
    let op_b = operand_of(asserts[2]);
    let op_c = operand_of(asserts[3]);
    let op_d = operand_of(asserts[4]);

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let any_nn = kt_any(db.db(), Nullability::NotNull);
    let str_null = kt_string(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // 1. Member `h.p!!` -> delegates to `take_declared`: reverts to Any? and inserts UnstableTypeTest.
    insert_member_cast(
        &mut ctx,
        op_member,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    take_asserted(&mut ctx, op_member);
    assert_eq!(ctx.expr_ty(op_member), InferTy::Resolved(any_null));
    assert!(ctx.in_progress.unstable_type_tests.contains_key(&op_member));

    // 2. Known-escaping local `a!!`: `is_broken` with `unclassified_closures` is TRUE ->
    //    drops pending_local, does NOT create UnstableTypeTest, clears smart_casts, reverts to Any?.
    let ba = find_binding_named(&ctx, "a");
    insert_pending_local(
        &mut ctx,
        op_a,
        ba,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    take_asserted(&mut ctx, op_a);
    assert!(!ctx.in_progress.pending_local_smartcasts.contains_key(&op_a));
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&op_a));
    assert!(!ctx.smart_casts.contains(&op_a));
    assert_eq!(ctx.expr_ty(op_a), InferTy::Resolved(any_null));

    // 3. Unclassified closure `b!!` WITH expected type `String` (demands narrowed non-null):
    //    re-inserts non-null pending_local (`declared = Any`, `narrowed = String`) and returns early!
    let bb = find_binding_named(&ctx, "b");
    insert_pending_local(
        &mut ctx,
        op_b,
        bb,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(str_nn)));
    take_asserted(&mut ctx, op_b);
    ctx.pop_expected();
    let re_inserted = ctx
        .in_progress
        .pending_local_smartcasts
        .get(&op_b)
        .expect("expected non-null pending_local re-inserted");
    assert_eq!(re_inserted.declared, any_nn);
    assert_eq!(re_inserted.narrowed, str_nn);
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&op_b));
    assert!(ctx.smart_casts.contains(&op_b));

    // 4. Unclassified closure `c!!` WITH expected type `Any` (accepts non-null declared) or no expected:
    //    inserts UnstableTypeTest, clears smart_casts, reverts to Any?.
    let bc = find_binding_named(&ctx, "c");
    insert_pending_local(
        &mut ctx,
        op_c,
        bc,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(any_nn)));
    take_asserted(&mut ctx, op_c);
    ctx.pop_expected();
    assert!(!ctx.in_progress.pending_local_smartcasts.contains_key(&op_c));
    assert!(ctx.in_progress.unstable_type_tests.contains_key(&op_c));
    assert!(!ctx.smart_casts.contains(&op_c));
    assert_eq!(ctx.expr_ty(op_c), InferTy::Resolved(any_null));

    // 5. In-place closure `d!!` -> `local_declared_type` is None -> falls through to `settle_in_nullable_value`.
    let bd = find_binding_named(&ctx, "d");
    insert_pending_local(
        &mut ctx,
        op_d,
        bd,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        str_null,
        str_nn,
    );
    take_asserted(&mut ctx, op_d);
    assert!(ctx.smart_casts.contains(&op_d));
    assert_eq!(ctx.expr_ty(op_d), InferTy::Resolved(str_nn));
}

#[test]
fn carry_to_combines_branch_tests_strips_elvis_lhs_and_clears_stale_entries() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var a: Any? = null; var b: Any? = null }\n\
         fun test(c: Boolean, h: Holder, fallback: String) {\n\
             useIf(if (c) h.a else h.b)\n\
             useElvis(h.a ?: fallback)\n\
             useElvisRhs(fallback ?: h.b)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let any_null = kt_any(db.db(), Nullability::Nullable);
    let any_nn = kt_any(db.db(), Nullability::NotNull);
    let str_null = kt_string(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // 1. `if (c) h.a else h.b` where both branches carry UnstableTypeTest -> combined demands!
    let (_, if_args) = find_call_named(&ctx, "useIf");
    let if_expr = if_args[0];
    let Expr::If {
        then_branch: then_b,
        else_branch: Some(else_b),
        ..
    } = ctx.bwsm.body.exprs[if_expr]
    else {
        unreachable!();
    };
    ctx.in_progress
        .record_expr(if_expr, InferTy::Resolved(any_null));
    insert_member_type_test(
        &mut ctx,
        then_b,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "a",
    );
    insert_member_type_test(
        &mut ctx,
        else_b,
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        any_null,
        str_nn,
        "b",
    );
    carry_to(&mut ctx, if_expr, [then_b, else_b], false);
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&then_b));
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&else_b));
    let carried = ctx
        .in_progress
        .unstable_type_tests
        .get(&if_expr)
        .expect("expected carried UnstableTypeTest on if");
    assert_eq!(carried.narrowed, str_nn);
    assert_eq!(carried.demands.len(), 2);

    // Re-running carry_to when branches no longer have tests clears stale entry on `if_expr`.
    carry_to(&mut ctx, if_expr, [then_b, else_b], false);
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&if_expr));

    // 2. Elvis `h.a ?: fallback` with `without_null = true`:
    //    LHS demand gets `.non_null()` (Any? -> Any) and LHS narrowed `String?` is stripped to `String`!
    let (_, elvis_args) = find_call_named(&ctx, "useElvis");
    let elvis_expr = elvis_args[0];
    let Expr::Elvis {
        expr: lhs,
        fallback: rhs,
    } = ctx.bwsm.body.exprs[elvis_expr]
    else {
        unreachable!();
    };
    ctx.in_progress
        .record_expr(elvis_expr, InferTy::Resolved(any_nn));
    ctx.in_progress.record_expr(rhs, InferTy::Resolved(str_nn));
    insert_member_type_test(
        &mut ctx,
        lhs,
        DiagnosticKind::KCustomGetterSmartcastImpossible,
        any_null,
        str_null,
        "a",
    );
    carry_to(&mut ctx, elvis_expr, [lhs, rhs], true);
    let carried_elvis = ctx
        .in_progress
        .unstable_type_tests
        .get(&elvis_expr)
        .expect("expected carried test on elvis");
    assert_eq!(carried_elvis.narrowed, str_nn);
    assert_eq!(carried_elvis.demands.len(), 1);
    assert_eq!(carried_elvis.demands[0].declared(), any_nn);

    // 3. Elvis `fallback ?: h.b` (`without_null = true`):
    //    LHS is plain nullable `String?` (stripped to `String`), RHS is UnstableTypeTest (`Any?` -> `String?`).
    //    RHS is index 1 so its demand keeps `Any?` and narrowed keeps `String?` -> joined `String?`!
    let (_, elvis_rhs_args) = find_call_named(&ctx, "useElvisRhs");
    let elvis_rhs = elvis_rhs_args[0];
    let Expr::Elvis {
        expr: lhs2,
        fallback: rhs2,
    } = ctx.bwsm.body.exprs[elvis_rhs]
    else {
        unreachable!();
    };
    ctx.in_progress
        .record_expr(elvis_rhs, InferTy::Resolved(any_null));
    ctx.in_progress
        .record_expr(lhs2, InferTy::Resolved(str_null));
    insert_member_type_test(
        &mut ctx,
        rhs2,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible,
        any_null,
        str_null,
        "b",
    );
    carry_to(&mut ctx, elvis_rhs, [lhs2, rhs2], true);
    let carried_rhs = ctx
        .in_progress
        .unstable_type_tests
        .get(&elvis_rhs)
        .expect("expected carried test on elvis_rhs");
    assert_eq!(carried_rhs.narrowed, str_null);
    assert_eq!(carried_rhs.demands[0].declared(), any_null);

    // 4. When expr_ty(expr) ALREADY equals narrowed, carry_to does NOT insert!
    ctx.in_progress
        .record_expr(if_expr, InferTy::Resolved(str_nn));
    insert_member_type_test(
        &mut ctx,
        then_b,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "a",
    );
    ctx.in_progress
        .record_expr(else_b, InferTy::Resolved(str_nn));
    carry_to(&mut ctx, if_expr, [then_b, else_b], false);
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&if_expr));
}
