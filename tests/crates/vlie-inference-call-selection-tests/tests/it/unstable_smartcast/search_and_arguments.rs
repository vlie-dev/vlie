// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`searches`], [`search`], [`search_known`], [`declared_members`],
//! and [`settle_arguments`].

use smallvec::smallvec;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_selection::unstable_smartcast::{
    declared_members, results, search, search_known, searches, settle_arguments,
};
use vlie_inference_context::context::{SmartcastDemand, UnstableTypeTest};
use vlie_type_model::{InferTy, Nullability, TypeArg};

use crate::common::{StubWalk, context_for, find_expr};

use super::{
    find_binding_named, find_call_named, find_lambdas, insert_member_cast, insert_member_type_test,
    insert_pending_local, kt_any, kt_char_seq, kt_db, kt_generic_ty, kt_int, kt_string,
    member_cast, top_fn_candidate,
};

#[test]
fn searches_returns_declared_and_narrowed_pairs_for_member_local_and_type_test() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var p: Any? = null; var q: Any? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             var x: CharSequence = \"\"\n\
             var y: Any? = null\n\
             var stable: Any? = null\n\
             val fx = { x = \"a\" }\n\
             val fy = { y = 1 }\n\
             val fs = { stable = 2 }\n\
             callAll(h.p, h.q, if (c) x else y, stable)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let lambdas = find_lambdas(&ctx);
    ctx.in_place_closures.insert(lambdas[2]);

    let (_, args) = find_call_named(&ctx, "callAll");
    assert_eq!(args.len(), 4);

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let cs_nn = kt_char_seq(db.db(), Nullability::NotNull);
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let int_nn = kt_int(db.db(), Nullability::NotNull);

    let arg_tys = [
        InferTy::Resolved(str_nn),
        InferTy::Resolved(any_null),
        InferTy::Resolved(str_nn),
        InferTy::Resolved(int_nn),
    ];

    // Settled -> None.
    assert!(searches(&ctx, &args, &arg_tys).is_none());

    // Arg 0: member unstable_smartcast (Any? -> String).
    insert_member_cast(
        &mut ctx,
        args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    // Arg 1: unstable_type_test (declared Any? from arg_tys, narrowed String from test).
    insert_member_type_test(
        &mut ctx,
        args[1],
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        any_null,
        str_nn,
        "q",
    );
    // Arg 2: branching captured locals `if (c) x else y` -> joined declared Any?, narrowed String.
    let bx = find_binding_named(&ctx, "x");
    let by = find_binding_named(&ctx, "y");
    let leaves = results(&ctx, args[2]);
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
    // Arg 3: stable in-place local -> unchanged in both declared and narrowed.
    let bs = find_binding_named(&ctx, "stable");
    insert_pending_local(
        &mut ctx,
        args[3],
        bs,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        int_nn,
    );

    let [declared, narrowed] = searches(&ctx, &args, &arg_tys).expect("expected two search passes");
    assert_eq!(
        declared,
        vec![
            InferTy::Resolved(any_null),
            InferTy::Resolved(any_null),
            InferTy::Resolved(any_null),
            InferTy::Resolved(int_nn),
        ]
    );
    assert_eq!(
        narrowed,
        vec![
            InferTy::Resolved(str_nn),
            InferTy::Resolved(str_nn),
            InferTy::Resolved(str_nn),
            InferTy::Resolved(int_nn),
        ]
    );
}

#[test]
fn search_prefers_declared_pass_and_falls_back_to_narrowed_only_on_none() {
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
    let arg_tys = [InferTy::Resolved(str_nn)];

    // 1. No unstable smartcast -> closure called once with arg_tys.
    let seen = std::cell::RefCell::new(Vec::new());
    let res = search(&ctx, &args, &arg_tys, |tys| {
        seen.borrow_mut().push(tys.to_vec());
        Some("direct")
    });
    assert_eq!(res, Some("direct"));
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(seen.borrow()[0], vec![InferTy::Resolved(str_nn)]);

    // 2. With unstable smartcast: declared succeeds -> narrowed is NOT tried!
    insert_member_cast(
        &mut ctx,
        args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    let seen_decl = std::cell::RefCell::new(Vec::new());
    let res_decl = search(&ctx, &args, &arg_tys, |tys| {
        seen_decl.borrow_mut().push(tys.to_vec());
        (tys[0] == InferTy::Resolved(any_null)).then_some("declared_hit")
    });
    assert_eq!(res_decl, Some("declared_hit"));
    assert_eq!(seen_decl.borrow().len(), 1);

    // 3. Declared fails, narrowed succeeds -> tries declared then narrowed!
    let seen_both = std::cell::RefCell::new(Vec::new());
    let res_narrow = search(&ctx, &args, &arg_tys, |tys| {
        seen_both.borrow_mut().push(tys.to_vec());
        (tys[0] == InferTy::Resolved(str_nn)).then_some("narrowed_hit")
    });
    assert_eq!(res_narrow, Some("narrowed_hit"));
    assert_eq!(seen_both.borrow().len(), 2);
    assert_eq!(seen_both.borrow()[0], vec![InferTy::Resolved(any_null)]);
    assert_eq!(seen_both.borrow()[1], vec![InferTy::Resolved(str_nn)]);

    // 4. Both fail -> returns None.
    let res_none: Option<&str> = search(&ctx, &args, &arg_tys, |_| None);
    assert_eq!(res_none, None);
}

#[test]
fn search_known_handles_partial_known_args_and_short_circuits_when_unchanged() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder { var p: Any? = null }\n\
         fun test(h: Holder) { f(h.p, 1) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let (_, args) = find_call_named(&ctx, "f");
    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);
    let int_nn = kt_int(db.db(), Nullability::NotNull);

    // 1. Settled -> single call.
    let known = [Some(str_nn), None];
    let calls = std::cell::Cell::new(0usize);
    assert_eq!(
        search_known(&ctx, &args, &known, |k| {
            calls.set(calls.get() + 1);
            assert_eq!(k, &known);
            Some(1)
        }),
        Some(1)
    );
    assert_eq!(calls.get(), 1);

    // 2. Arg 0 is unstable member (`Any?` -> `String`), arg 1 is unknown (`None`):
    //    tries `[Some(Any?), None]` first, then `[Some(String), None]`.
    insert_member_cast(
        &mut ctx,
        args[0],
        DiagnosticKind::KCustomGetterSmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    let passes = std::cell::RefCell::new(Vec::new());
    let hit = search_known(&ctx, &args, &known, |k| {
        passes.borrow_mut().push(k.to_vec());
        (k[0] == Some(str_nn)).then_some("narrowed")
    });
    assert_eq!(hit, Some("narrowed"));
    assert_eq!(
        *passes.borrow(),
        vec![vec![Some(any_null), None], vec![Some(str_nn), None]]
    );

    // 3. When unstable arg 0 is `None` in `known`, `declared == narrowed` -> single call!
    let unknown_first = [None, Some(int_nn)];
    let single_passes = std::cell::Cell::new(0usize);
    let res = search_known(&ctx, &args, &unknown_first, |_| {
        single_passes.set(single_passes.get() + 1);
        None::<()>
    });
    assert_eq!(res, None);
    assert_eq!(single_passes.get(), 1);

    // 4. UnstableTypeTest (where `declared == known` already, while `narrowed != declared`)
    //    must still fall back to the narrowed pass when the declared pass returns None!
    ctx.in_progress.unstable_smartcasts.clear();
    insert_member_type_test(
        &mut ctx,
        args[0],
        DiagnosticKind::KCustomGetterSmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    let tt_known = [Some(any_null), None];
    let tt_passes = std::cell::RefCell::new(Vec::new());
    let tt_hit = search_known(&ctx, &args, &tt_known, |k| {
        tt_passes.borrow_mut().push(k.to_vec());
        (k[0] == Some(str_nn)).then_some("narrowed-type-test")
    });
    assert_eq!(tt_hit, Some("narrowed-type-test"));
    assert_eq!(
        *tt_passes.borrow(),
        vec![vec![Some(any_null), None], vec![Some(str_nn), None]]
    );
}

#[test]
fn declared_members_replaces_only_unstable_member_slots() {
    let mut db = kt_db();
    let (sf, _) = db.add_kotlin(
        "package p\n\
         annotation class Ann\n\
         class Holder { var p: Any? = null; var q: Any? = null }\n\
         fun test(c: Boolean, h: Holder) {\n\
             var x: Any? = null\n\
             val fx = { x = 1 }\n\
             val blk = if (c) { val z = 1; @Ann h.p } else null\n\
             f(h.q, x)\n\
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
    let inner_p = results(&ctx, wrapped_p)[0];
    let (_, f_args) = find_call_named(&ctx, "f");
    let q_read = f_args[0];
    let x_read = f_args[1];
    let bx = find_binding_named(&ctx, "x");

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // Only pending_local + unstable_type_test (no unstable_smartcasts) -> None.
    insert_member_type_test(
        &mut ctx,
        q_read,
        DiagnosticKind::KOpenPropertySmartcastImpossible,
        any_null,
        str_nn,
        "q",
    );
    insert_pending_local(
        &mut ctx,
        x_read,
        bx,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
        any_null,
        str_nn,
    );
    assert_eq!(
        declared_members(
            &ctx,
            &[wrapped_p, q_read, x_read],
            &[None, Some(str_nn), Some(str_nn)]
        ),
        None
    );

    // Adding unstable_smartcast on `inner_p` replaces slot 0 (even when `known[0]` was `None`).
    insert_member_cast(
        &mut ctx,
        inner_p,
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "p",
    );
    assert_eq!(
        declared_members(
            &ctx,
            &[wrapped_p, q_read, x_read],
            &[None, Some(str_nn), Some(str_nn)]
        ),
        Some(vec![Some(any_null), Some(str_nn), Some(str_nn)])
    );
}

#[test]
fn settle_arguments_decides_member_and_local_arguments_left_to_right() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         class Holder { var a: Any? = null; var b: Any? = null }\n\
         fun pair(first: Any?, second: String) {}\n\
         fun test(h: Holder) { pair(h.a, h.b) }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let (call, args) = find_call_named(&ctx, "pair");
    let cand = top_fn_candidate(&ctx, file, 1);

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    insert_member_cast(
        &mut ctx,
        args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        any_null,
        str_nn,
        "a",
    );
    insert_member_cast(
        &mut ctx,
        args[1],
        DiagnosticKind::KCustomGetterSmartcastImpossible,
        any_null,
        str_nn,
        "b",
    );

    let arg_tys = [InferTy::Resolved(str_nn), InferTy::Resolved(str_nn)];
    let settled = settle_arguments::<StubWalk>(&mut ctx, call, &cand, &args, &arg_tys);

    // Arg 0 fits declared `Any?` -> report dropped, reverted to Any?.
    // Arg 1 fits ONLY narrowed `String` -> report kept, remains String.
    assert_eq!(
        settled,
        vec![InferTy::Resolved(any_null), InferTy::Resolved(str_nn)]
    );
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&args[0]));
    assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(any_null));
    assert!(ctx.in_progress.unstable_smartcasts.contains_key(&args[1]));
    assert_eq!(ctx.expr_ty(args[1]), InferTy::Resolved(str_nn));
}

#[test]
fn settle_arguments_partially_settles_branching_locals_and_filters_type_test_demands() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         class Holder { var a: CharSequence = \"\"; var b: Any? = null }\n\
         fun takeCs(x: CharSequence) {}\n\
         fun test(c: Boolean, h: Holder) {\n\
             var x: CharSequence = \"\"\n\
             var y: Any? = null\n\
             val fx = { x = \"a\" }\n\
             val fy = { y = 1 }\n\
             takeCs(if (c) x else y)\n\
             takeCs(if (c) h.a else h.b)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let cand = top_fn_candidate(&ctx, file, 1);

    let calls = crate::common::find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "takeCs"),
    );
    assert_eq!(calls.len(), 2);
    let args1 = match &ctx.bwsm.body.exprs[calls[0]] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    let args2 = match &ctx.bwsm.body.exprs[calls[1]] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };

    let any_null = kt_any(db.db(), Nullability::Nullable);
    let cs_nn = kt_char_seq(db.db(), Nullability::NotNull);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // 1. Branching locals `if (c) x else y`:
    //    whole declared is `Any?` (does NOT fit `CharSequence`),
    //    individual `x` declared `CharSequence` FITS -> settled,
    //    individual `y` declared `Any?` does NOT fit -> stays unsuppressed!
    let bx = find_binding_named(&ctx, "x");
    let by = find_binding_named(&ctx, "y");
    let leaves = results(&ctx, args1[0]);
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
    ctx.in_progress
        .record_expr(args1[0], InferTy::Resolved(str_nn));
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

    let res1 = settle_arguments::<StubWalk>(
        &mut ctx,
        calls[0],
        &cand,
        &args1,
        &[InferTy::Resolved(str_nn)],
    );
    assert_eq!(res1, vec![InferTy::Resolved(str_nn)]);
    assert!(ctx.in_progress.pending_local_smartcasts[&rx].suppress_diagnostic);
    assert_eq!(ctx.expr_ty(rx), InferTy::Resolved(cs_nn));
    assert!(!ctx.in_progress.pending_local_smartcasts[&ry].suppress_diagnostic);

    // 2. Multi-demand UnstableTypeTest on `if (c) h.a else h.b`:
    //    declared `a` (`CharSequence`) fits `takeCs(CharSequence)` -> filtered out;
    //    declared `b` (`Any?`) does NOT fit -> reported!
    let cast_a = member_cast(
        &ctx,
        args2[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        cs_nn,
        "String",
        "a",
    );
    let cast_b = member_cast(
        &ctx,
        args2[0],
        DiagnosticKind::KCrossModulePropertySmartcastImpossible,
        any_null,
        "String",
        "b",
    );
    ctx.in_progress
        .record_expr(args2[0], InferTy::Resolved(any_null));
    ctx.in_progress.unstable_type_tests.insert(
        args2[0],
        UnstableTypeTest {
            narrowed: str_nn,
            demands: smallvec![
                SmartcastDemand::Member(cast_a),
                SmartcastDemand::Member(cast_b),
            ],
        },
    );

    let res2 = settle_arguments::<StubWalk>(
        &mut ctx,
        calls[1],
        &cand,
        &args2,
        &[InferTy::Resolved(str_nn)],
    );
    assert_eq!(res2, vec![InferTy::Resolved(str_nn)]);
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&args2[0]));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KCrossModulePropertySmartcastImpossible
    );
}

#[test]
fn settle_arguments_respects_explicit_type_args_named_defaults_and_extension_constraints() {
    let mut db = kt_db();
    let (sf, file) = db.add_kotlin(
        "package p\n\
         class Holder { var p: String? = null }\n\
         class Box<T>\n\
         fun <T> id(x: T) {}\n\
         fun named(a: Int = 0, b: String?) {}\n\
         fun <T> Box<T>.put(x: T) {}\n\
         fun test(h: Holder, bStr: Box<String>, bNull: Box<String?>) {\n\
             id<String?>(h.p)\n\
             id<String>(h.p)\n\
             named(b = h.p)\n\
             bNull.put(h.p)\n\
             bStr.put(h.p)\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 5, 0);
    let id_cand = top_fn_candidate(&ctx, file, 2);
    let named_cand = top_fn_candidate(&ctx, file, 3);
    let put_cand_base = top_fn_candidate(&ctx, file, 4);

    let str_null = kt_string(db.db(), Nullability::Nullable);
    let str_nn = kt_string(db.db(), Nullability::NotNull);

    // 1. Explicit type arguments: `id<String?>(h.p)` accepts declared `String?`,
    //    while `id<String>(h.p)` requires narrowed `String`!
    let id_calls = crate::common::find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "id"),
    );
    assert_eq!(id_calls.len(), 2);
    let id_null_args = match &ctx.bwsm.body.exprs[id_calls[0]] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    let id_nn_args = match &ctx.bwsm.body.exprs[id_calls[1]] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    insert_member_cast(
        &mut ctx,
        id_null_args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "p",
    );
    let res_id_null = settle_arguments::<StubWalk>(
        &mut ctx,
        id_calls[0],
        &id_cand,
        &id_null_args,
        &[InferTy::Resolved(str_nn)],
    );
    assert_eq!(res_id_null, vec![InferTy::Resolved(str_null)]);
    assert!(
        !ctx.in_progress
            .unstable_smartcasts
            .contains_key(&id_null_args[0])
    );

    insert_member_cast(
        &mut ctx,
        id_nn_args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "p",
    );
    let res_id_nn = settle_arguments::<StubWalk>(
        &mut ctx,
        id_calls[1],
        &id_cand,
        &id_nn_args,
        &[InferTy::Resolved(str_nn)],
    );
    assert_eq!(res_id_nn, vec![InferTy::Resolved(str_nn)]);
    assert!(
        ctx.in_progress
            .unstable_smartcasts
            .contains_key(&id_nn_args[0])
    );

    // 2. Named argument + omitted default: `named(b = h.p)` maps `b: String?`, accepts declared!
    let (named_call, named_args) = find_call_named(&ctx, "named");
    insert_member_cast(
        &mut ctx,
        named_args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "p",
    );
    let res_named = settle_arguments::<StubWalk>(
        &mut ctx,
        named_call,
        &named_cand,
        &named_args,
        &[InferTy::Resolved(str_nn)],
    );
    assert_eq!(res_named, vec![InferTy::Resolved(str_null)]);
    assert!(
        !ctx.in_progress
            .unstable_smartcasts
            .contains_key(&named_args[0])
    );

    // 3. Generic extension `Box<T>.put(x: T)` with `extension_constraint`:
    //    `bNull.put(h.p)` on `Box<String?>` takes declared `String?`;
    //    `bStr.put(h.p)` on `Box<String>` requires narrowed `String`!
    let put_calls = crate::common::find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "put"),
    );
    assert_eq!(put_calls.len(), 2);
    let box_str_null = kt_generic_ty(
        db.db(),
        "p",
        "Box",
        &[TypeArg::Invariant(str_null)],
        Nullability::NotNull,
    );
    let box_str_nn = kt_generic_ty(
        db.db(),
        "p",
        "Box",
        &[TypeArg::Invariant(str_nn)],
        Nullability::NotNull,
    );

    let put_null_args = match &ctx.bwsm.body.exprs[put_calls[0]] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    let put_nn_args = match &ctx.bwsm.body.exprs[put_calls[1]] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    insert_member_cast(
        &mut ctx,
        put_null_args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "p",
    );
    let mut put_null_cand = put_cand_base.clone();
    put_null_cand.called_on = Some(box_str_null);
    let res_put_null = settle_arguments::<StubWalk>(
        &mut ctx,
        put_calls[0],
        &put_null_cand,
        &put_null_args,
        &[InferTy::Resolved(str_nn)],
    );
    assert_eq!(res_put_null, vec![InferTy::Resolved(str_null)]);
    assert!(
        !ctx.in_progress
            .unstable_smartcasts
            .contains_key(&put_null_args[0])
    );

    insert_member_cast(
        &mut ctx,
        put_nn_args[0],
        DiagnosticKind::KMutablePropertySmartcastImpossible,
        str_null,
        str_nn,
        "p",
    );
    let mut put_nn_cand = put_cand_base;
    put_nn_cand.called_on = Some(box_str_nn);
    let res_put_nn = settle_arguments::<StubWalk>(
        &mut ctx,
        put_calls[1],
        &put_nn_cand,
        &put_nn_args,
        &[InferTy::Resolved(str_nn)],
    );
    assert_eq!(res_put_nn, vec![InferTy::Resolved(str_nn)]);
    assert!(
        ctx.in_progress
            .unstable_smartcasts
            .contains_key(&put_nn_args[0])
    );
}
