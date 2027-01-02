// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`is_settled`], [`results`], [`settle_in_any_value`],
//! [`settle_in_nullable_value`], and [`report_needed`].

use rustc_hash::FxHashSet;
use smallvec::smallvec;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::unstable_smartcast::{
    is_settled, report_needed, results, settle_in_any_value, settle_in_nullable_value,
};
use vlie_inference_context::context::{SmartcastDemand, UnstableTypeTest};
use vlie_type_model::{InferTy, Nullability};

use crate::common::{context_for, find_expr};

use super::{
    find_binding_named, find_call_named, find_lambdas, find_local_reads_named, insert_member_cast,
    insert_member_type_test, insert_pending_local, kt_any, kt_db, kt_string, make_pending_local,
    member_cast,
};

#[test]
fn is_settled_tracks_all_three_maps_and_is_always_true_for_java() {
    let mut db = kt_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var v: String? = null }\n\
         fun test(h: Holder) {\n\
             var x: String? = null\n\
             val f = { x = null }\n\
             use(h.v)\n\
             use(x)\n\
         }\n",
    );
    let (java_sf, _) = db.add_java("package p;\nclass J { void run(String s) { use(s); } }\n");
    db.seal_workspace();

    let mut ctx = context_for(db.db(), kt_sf, 1, 0);
    assert!(is_settled(&ctx));

    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let str_null = kt_string(db.db(), Nullability::Nullable);
    let member_read = find_expr(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
    let x_reads = find_local_reads_named(&ctx, "x");
    let x_binding = find_binding_named(&ctx, "x");

    // 1. Populated unstable_smartcasts -> not settled.
    for kind in [
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        DiagnosticKind::KCustomGetterSmartcastImpossible,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible,
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        DiagnosticKind::KCrossModulePropertySmartcastImpossible,
    ] {
        insert_member_cast(&mut ctx, member_read, kind, str_null, str_nn, "v");
        assert!(!is_settled(&ctx));
        ctx.in_progress.unstable_smartcasts.clear();
        assert!(is_settled(&ctx));
    }

    // 2. Populated pending_local_smartcasts -> not settled (K17005 and K17006).
    for kind in [
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        DiagnosticKind::KSmartcastImpossibleOnImplicitInvokeReceiver,
    ] {
        insert_pending_local(&mut ctx, x_reads[0], x_binding, kind, str_null, str_nn);
        assert!(!is_settled(&ctx));
        ctx.in_progress.pending_local_smartcasts.clear();
        assert!(is_settled(&ctx));
    }

    // 3. Populated unstable_type_tests -> not settled.
    insert_member_type_test(
        &mut ctx,
        member_read,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "v",
    );
    assert!(!is_settled(&ctx));
    ctx.in_progress.unstable_type_tests.clear();
    assert!(is_settled(&ctx));

    // 4. Java context is ALWAYS settled even if maps contain entries.
    let mut java_ctx = context_for(db.db(), java_sf, 0, 0);
    let (_, java_args) = find_call_named(&java_ctx, "use");
    insert_member_cast(
        &mut java_ctx,
        java_args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "v",
    );
    assert!(is_settled(&java_ctx));
}

#[test]
fn results_unwraps_blocks_annotations_and_all_branching_constructs() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         annotation class Ann\n\
         fun test(c: Boolean, k: Int, a: String?, b: String?, d: String?, e: String?) {\n\
             plain(a)\n\
             val blk = if (c) { val z = 1; @Ann b } else d\n\
             ifElse(if (c) a else b)\n\
             ifOnly(if (c) a)\n\
             whenExpr(when (k) { 1 -> a; 2 -> { val z = 1; b }; else -> d })\n\
             tryExpr(try { a } catch (ex: Exception) { b } catch (ex: Throwable) { d })\n\
             elvisExpr(a ?: b)\n\
             nested(if (c) (when (k) { 1 -> { a }; else -> b }) else (try { d } catch (ex: Exception) { e ?: a }))\n\
         }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 1, 0);

    // 1. Plain leaf.
    let (_, args_plain) = find_call_named(&ctx, "plain");
    assert_eq!(results(&ctx, args_plain[0]), vec![args_plain[0]]);

    // 2. Block with tail wrapping `@Ann b` unwraps to innermost `b`.
    let Expr::If {
        then_branch: blk_then,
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
    assert!(matches!(
        ctx.bwsm.body.exprs[blk_then],
        Expr::Block { tail: Some(_), .. }
    ));
    let wrapped_leaves = results(&ctx, blk_then);
    assert_eq!(wrapped_leaves.len(), 1);
    assert_eq!(
        ctx.resolve_local(wrapped_leaves[0]),
        Some(find_binding_named(&ctx, "b"))
    );

    // 3. `if (c) a else b` -> 2 leaves (`a`, `b`).
    let (_, args_if) = find_call_named(&ctx, "ifElse");
    let if_leaves = results(&ctx, args_if[0]);
    assert_eq!(if_leaves.len(), 2);
    let if_bindings: FxHashSet<_> = if_leaves
        .iter()
        .filter_map(|&id| ctx.resolve_local(id))
        .collect();
    assert!(if_bindings.contains(&find_binding_named(&ctx, "a")));
    assert!(if_bindings.contains(&find_binding_named(&ctx, "b")));

    // 4. `if (c) a` (no else branch) -> returns the `If` expression itself.
    let (_, args_if_only) = find_call_named(&ctx, "ifOnly");
    assert_eq!(results(&ctx, args_if_only[0]), vec![args_if_only[0]]);

    // 5. `when` with 3 arms -> 3 leaves (`a`, `b`, `d`).
    let (_, args_when) = find_call_named(&ctx, "whenExpr");
    let when_leaves = results(&ctx, args_when[0]);
    assert_eq!(when_leaves.len(), 3);

    // 6. `try` with 2 catches -> 3 leaves (`a`, `b`, `d`).
    let (_, args_try) = find_call_named(&ctx, "tryExpr");
    let try_leaves = results(&ctx, args_try[0]);
    assert_eq!(try_leaves.len(), 3);

    // 7. Elvis `a ?: b` -> 2 leaves.
    let (_, args_elvis) = find_call_named(&ctx, "elvisExpr");
    let elvis_leaves = results(&ctx, args_elvis[0]);
    assert_eq!(elvis_leaves.len(), 2);

    // 8. Deeply nested mix -> 5 leaves (`a`, `b`, `d`, `e`, `a`).
    let (_, args_nested) = find_call_named(&ctx, "nested");
    let nested_leaves = results(&ctx, args_nested[0]);
    assert_eq!(nested_leaves.len(), 5);
}

#[test]
fn results_keeps_block_without_tail_as_leaf() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test() {\n\
             val x = { val a = 1 }\n\
             use(run { val b = 2 })\n\
         }\n",
    );
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);
    let block_no_tail = find_expr(&ctx, |e| matches!(e, Expr::Block { tail: None, .. }));
    assert_eq!(results(&ctx, block_no_tail), vec![block_no_tail]);
}

#[test]
fn settle_in_any_value_clears_member_and_type_test_through_wrappers_and_keeps_unrelated() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         annotation class Ann\n\
         class Holder { var a: String? = null; var b: String? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             val blk = if (c) { val z = 1; @Ann h.a } else h.b\n\
             other(h.b)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let Expr::If {
        then_branch: wrapped_a,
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
    let inner_a = results(&ctx, wrapped_a)[0];
    let read_b = other_args[0];

    let str_null = kt_string(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    for kind in [
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        DiagnosticKind::KCustomGetterSmartcastImpossible,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible,
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        DiagnosticKind::KCrossModulePropertySmartcastImpossible,
    ] {
        insert_member_cast(&mut ctx, inner_a, kind, str_null, str_nn, "a");
        insert_member_cast(&mut ctx, read_b, kind, str_null, str_nn, "b");
        insert_member_type_test(&mut ctx, inner_a, kind, str_null, str_nn, "a");
        insert_member_type_test(&mut ctx, read_b, kind, str_null, str_nn, "b");

        settle_in_any_value(&mut ctx, wrapped_a);

        assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&inner_a));
        assert!(!ctx.in_progress.unstable_type_tests.contains_key(&inner_a));
        assert!(ctx.in_progress.unstable_smartcasts.contains_key(&read_b));
        assert!(ctx.in_progress.unstable_type_tests.contains_key(&read_b));
    }
}

#[test]
fn settle_in_any_value_suppresses_unstable_captured_locals_across_branches_not_k17006_or_in_place()
{
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun test(c: Boolean) {\n\
             var x: Any? = null\n\
             var y: Any? = null\n\
             var z: Any? = null\n\
             val escapeX = { x = 1 }\n\
             val escapeY = { y = 2 }\n\
             val inPlaceZ = { z = 3 }\n\
             use(if (c) x else y)\n\
             invokeUse(x)\n\
             stableUse(z)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let lambdas = find_lambdas(&ctx);
    assert_eq!(lambdas.len(), 3);
    // Mark `inPlaceZ` (third lambda) as running in place.
    ctx.in_place_closures.insert(lambdas[2]);

    let x_binding = find_binding_named(&ctx, "x");
    let y_binding = find_binding_named(&ctx, "y");
    let z_binding = find_binding_named(&ctx, "z");

    let (_, use_args) = find_call_named(&ctx, "use");
    let (_, invoke_args) = find_call_named(&ctx, "invokeUse");
    let (_, stable_args) = find_call_named(&ctx, "stableUse");

    let branch_leaves = results(&ctx, use_args[0]);
    let x_branch = branch_leaves
        .iter()
        .copied()
        .find(|&id| ctx.resolve_local(id) == Some(x_binding))
        .expect("expected x leaf in if");
    let y_branch = branch_leaves
        .iter()
        .copied()
        .find(|&id| ctx.resolve_local(id) == Some(y_binding))
        .expect("expected y leaf in if");
    let x_invoke = invoke_args[0];
    let z_stable = stable_args[0];

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    insert_pending_local(
        &mut ctx,
        x_branch,
        x_binding,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    insert_pending_local(
        &mut ctx,
        y_branch,
        y_binding,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    insert_pending_local(
        &mut ctx,
        x_invoke,
        x_binding,
        DiagnosticKind::KSmartcastImpossibleOnImplicitInvokeReceiver,
        any_null,
        str_nn,
    );
    insert_pending_local(
        &mut ctx,
        z_stable,
        z_binding,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );

    // Settling the branching `if (c) x else y` suppresses BOTH x_branch and y_branch.
    settle_in_any_value(&mut ctx, use_args[0]);
    assert!(ctx.in_progress.pending_local_smartcasts[&x_branch].suppress_diagnostic);
    assert!(ctx.in_progress.pending_local_smartcasts[&y_branch].suppress_diagnostic);

    // Settling K17006 leaves suppress_diagnostic false (not a K17005 waiting local).
    settle_in_any_value(&mut ctx, x_invoke);
    assert!(!ctx.in_progress.pending_local_smartcasts[&x_invoke].suppress_diagnostic);

    // Settling stable in-place local leaves suppress_diagnostic false (local_declared_type is None).
    settle_in_any_value(&mut ctx, z_stable);
    assert!(!ctx.in_progress.pending_local_smartcasts[&z_stable].suppress_diagnostic);
}

#[test]
fn settle_in_nullable_value_distinguishes_null_only_vs_class_narrowing_and_preserves_type_tests() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var p: String? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             var nullOnly: String? = null\n\
             var classNarrow: Any? = null\n\
             val f1 = { nullOnly = null }\n\
             val f2 = { classNarrow = 1 }\n\
             useBranch(if (c) nullOnly else classNarrow)\n\
             useMember(h.p)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let b_null = find_binding_named(&ctx, "nullOnly");
    let b_class = find_binding_named(&ctx, "classNarrow");
    let (_, branch_args) = find_call_named(&ctx, "useBranch");
    let (_, member_args) = find_call_named(&ctx, "useMember");

    let leaves = results(&ctx, branch_args[0]);
    let read_null = leaves
        .iter()
        .copied()
        .find(|&id| ctx.resolve_local(id) == Some(b_null))
        .expect("expected nullOnly leaf");
    let read_class = leaves
        .iter()
        .copied()
        .find(|&id| ctx.resolve_local(id) == Some(b_class))
        .expect("expected classNarrow leaf");
    let read_member = member_args[0];

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_null = kt_string(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    insert_pending_local(
        &mut ctx,
        read_null,
        b_null,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        str_null,
        str_nn,
    );
    insert_pending_local(
        &mut ctx,
        read_class,
        b_class,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    insert_member_cast(
        &mut ctx,
        read_member,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "p",
    );
    insert_member_type_test(
        &mut ctx,
        read_member,
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );

    settle_in_nullable_value(&mut ctx, branch_args[0]);
    assert!(
        ctx.in_progress.pending_local_smartcasts[&read_null].suppress_diagnostic,
        "null-only local smartcast should be suppressed"
    );
    assert!(
        !ctx.in_progress.pending_local_smartcasts[&read_class].suppress_diagnostic,
        "class-narrowing local smartcast must NOT be suppressed"
    );

    settle_in_nullable_value(&mut ctx, read_member);
    assert!(
        !ctx.in_progress
            .unstable_smartcasts
            .contains_key(&read_member),
        "member unstable_smartcast should be dropped"
    );
    assert!(
        ctx.in_progress
            .unstable_type_tests
            .contains_key(&read_member),
        "settle_in_nullable_value must keep unstable_type_tests intact"
    );
}

#[test]
fn report_needed_flushes_member_and_local_demands_through_wrappers_and_ignores_missing() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         annotation class Ann\n\
         class Holder { var p: Any? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             var x: Any? = null\n\
             val f = { x = 1 }\n\
             val blk = if (c) { val z = 1; @Ann h.p } else null\n\
             other(x)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let Expr::If {
        then_branch: wrapped_p,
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
    let inner_p = results(&ctx, wrapped_p)[0];
    let x_read = other_args[0];
    let x_binding = find_binding_named(&ctx, "x");

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // No-op when settled.
    report_needed(&mut ctx, wrapped_p);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Build an UnstableTypeTest carrying BOTH a member demand (K17003) and a local demand (K17005).
    let m_cast = member_cast(
        &ctx,
        inner_p,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible,
        any_null,
        "String",
        "p",
    );
    let l_pending = make_pending_local(
        &ctx,
        x_read,
        x_binding,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    ctx.in_progress
        .record_expr(inner_p, InferTy::Resolved(any_null));
    ctx.in_progress.unstable_type_tests.insert(
        inner_p,
        UnstableTypeTest {
            narrowed: str_nn,
            demands: smallvec![
                SmartcastDemand::Member(m_cast),
                SmartcastDemand::Local(l_pending),
            ],
        },
    );

    // Calling report_needed on unrelated expr does nothing.
    report_needed(&mut ctx, x_read);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(ctx.in_progress.unstable_type_tests.contains_key(&inner_p));

    // Calling report_needed on wrapped `{ val z = 1; @Ann h.p }` flushes both demands.
    report_needed(&mut ctx, wrapped_p);
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&inner_p));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible
    );
    assert!(
        ctx.in_progress
            .pending_local_smartcasts
            .contains_key(&x_read)
    );
}
