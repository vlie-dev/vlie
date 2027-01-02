// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver-chain, safe-call, smart-cast, supertype, and outer-class capture tests
//! for `vlie_inference_candidate_mapping::captured_type`.

use vlie_hir_queries::Expr;
use vlie_inference_candidate_mapping::captured_type::{
    captured_subjects, is_captured_when_subject,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use super::{all_when_scrutinees, first_when_scrutinee};
use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted, find_expr,
    member_index_named, resolve_class,
};

#[test]
fn field_access_and_call_on_star_and_in_and_out_projections_capture_type() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Box<T>(val value: T) {\n\
             fun read(): T = value\n\
         }\n\
         fun caller(bOut: Box<out Mode>, bStar: Box<*>, bIn: Box<in Mode>, bPlain: Box<Mode>) {\n\
             when (bOut.value) { else -> {} }\n\
             when (bStar.read()) { else -> {} }\n\
             when (bIn.value) { else -> {} }\n\
             when (bPlain.read()) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 2, 0);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let mode_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Mode"),
        &[],
        Nullability::NotNull,
    );
    let val_idx = member_index_named(db.db(), box_tid, "value");
    let read_idx = member_index_named(db.db(), box_tid, "read");

    let box_out = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let box_star = applied_ty(db.db(), box_tid, &[TypeArg::Star], Nullability::NotNull);
    let box_in = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Contravariant(mode_ty)],
        Nullability::NotNull,
    );
    let box_plain = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(mode_ty)],
        Nullability::NotNull,
    );

    let scrutinees = all_when_scrutinees(&ctx);
    assert_eq!(scrutinees.len(), 4);

    // 0: `bOut.value`
    if let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[scrutinees[0]] {
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(box_out));
        ctx.in_progress
            .field_resolutions
            .insert(scrutinees[0], Some((box_tid, val_idx)));
    }
    // 1: `bStar.read()`
    if let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[scrutinees[1]]
    {
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(box_star));
        ctx.in_progress
            .call_resolutions
            .insert(scrutinees[1], Some((box_tid, read_idx)));
    }
    // 2: `bIn.value`
    if let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[scrutinees[2]] {
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(box_in));
        ctx.in_progress
            .field_resolutions
            .insert(scrutinees[2], Some((box_tid, val_idx)));
    }
    // 3: `bPlain.read()`
    if let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[scrutinees[3]]
    {
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(box_plain));
        ctx.in_progress
            .call_resolutions
            .insert(scrutinees[3], Some((box_tid, read_idx)));
    }

    assert!(is_captured_when_subject(&ctx, scrutinees[0]));
    assert!(is_captured_when_subject(&ctx, scrutinees[1]));
    assert!(is_captured_when_subject(&ctx, scrutinees[2]));
    assert!(!is_captured_when_subject(&ctx, scrutinees[3]));
}

#[test]
fn chained_receiver_accesses_propagate_capture_and_smart_cast_stops_chain_walk() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Cell<T>(val elem: T)\n\
         class Outer<U>(val cell: Cell<U>)\n\
         fun caller(o: Outer<out Mode>) {\n\
             when (o.cell.elem) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 3, 0);
    let outer_tid = resolve_class(db.db(), "demo", "Outer");
    let cell_tid = resolve_class(db.db(), "demo", "Cell");
    let mode_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Mode"),
        &[],
        Nullability::NotNull,
    );
    let outer_out = applied_ty(
        db.db(),
        outer_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let cell_mode = applied_ty(
        db.db(),
        cell_tid,
        &[TypeArg::Invariant(mode_ty)],
        Nullability::NotNull,
    );

    let elem_access = first_when_scrutinee(&ctx);
    let Expr::FieldAccess {
        receiver: cell_access,
        ..
    } = ctx.bwsm.body.exprs[elem_access]
    else {
        unreachable!()
    };
    let Expr::FieldAccess {
        receiver: o_ref, ..
    } = ctx.bwsm.body.exprs[cell_access]
    else {
        unreachable!()
    };

    ctx.in_progress
        .record_expr(o_ref, InferTy::Resolved(outer_out));
    ctx.in_progress
        .record_expr(cell_access, InferTy::Resolved(cell_mode));
    ctx.in_progress.field_resolutions.insert(
        cell_access,
        Some((outer_tid, member_index_named(db.db(), outer_tid, "cell"))),
    );
    ctx.in_progress.field_resolutions.insert(
        elem_access,
        Some((cell_tid, member_index_named(db.db(), cell_tid, "elem"))),
    );

    // Without smart cast, the chain walks back to `o: Outer<out Mode>`, yields `Cell<CAP>`,
    // and reading `.elem` returns `CAP` -> captured!
    assert!(is_captured_when_subject(&ctx, elem_access));

    // When `cell_access` is smart-cast to concrete `Cell<Mode>`, chain walk stops at `cell_access`
    // and uses its recorded `Cell<Mode>` -> `.elem` is plain `Mode` -> NOT captured!
    ctx.smart_casts.insert(cell_access);
    assert!(!is_captured_when_subject(&ctx, elem_access));
}

#[test]
fn safe_call_and_annotated_wrappers_and_mid_chain_captured_results_are_unwrapped() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Box<T> {\n\
             fun get(): T = throw Exception()\n\
         }\n\
         class Wrap<T> {\n\
             fun box(): Box<T> = Box()\n\
         }\n\
         fun caller(b: Box<out Mode>?, w: Wrap<out Mode>) {\n\
             when (b?.get()) { else -> {} }\n\
             when (@Suppress(\"X\") b?.get()) { else -> {} }\n\
             when (w.box().get()) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 3, 0);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let mode_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Mode"),
        &[],
        Nullability::NotNull,
    );
    let box_out_null = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::Nullable,
    );
    let box_out_nn = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let get_idx = member_index_named(db.db(), box_tid, "get");

    let get_calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "get"),
    );
    assert_eq!(get_calls.len(), 3);

    // Calls 0 and 1: `b?.get()` and `@Suppress("X") b?.get()`
    for &call in &get_calls[..2] {
        let Expr::Call {
            receiver: Some(recv),
            ..
        } = ctx.bwsm.body.exprs[call]
        else {
            unreachable!()
        };
        ctx.in_progress
            .record_expr(recv, InferTy::Resolved(box_out_null));
        ctx.in_progress
            .call_resolutions
            .insert(call, Some((box_tid, get_idx)));
    }

    // Call 2: `w.box().get()` where `w.box()` has a mid-chain entry in `ctx.captured_results`.
    let box_call = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "box"),
    );
    ctx.captured_results.insert(box_call, box_out_nn);
    ctx.in_progress
        .call_resolutions
        .insert(get_calls[2], Some((box_tid, get_idx)));

    let scrutinees = all_when_scrutinees(&ctx);
    assert!(is_captured_when_subject(&ctx, scrutinees[0]));
    assert!(is_captured_when_subject(&ctx, scrutinees[1]));
    assert!(is_captured_when_subject(&ctx, scrutinees[2]));
    assert_eq!(captured_subjects(&ctx).len(), 3);
}

#[test]
fn substitute_captured_resolves_supertype_member_and_outer_enclosing_class_type_param() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         open class Base<T> {\n\
             fun get(): T = throw Exception()\n\
         }\n\
         class Sub<U> : Base<U>()\n\
         class Outer<K> {\n\
             inner class Inner {\n\
                 fun outerKey(): K = throw Exception()\n\
             }\n\
         }\n\
         fun caller(s: Sub<out Mode>, inner: Outer<out Mode>.Inner) {\n\
             when (s.get()) { else -> {} }\n\
             when (inner.outerKey()) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 4, 0);
    let base_tid = resolve_class(db.db(), "demo", "Base");
    let sub_tid = resolve_class(db.db(), "demo", "Sub");
    let outer_tid = resolve_class(db.db(), "demo", "Outer");
    let inner_tid = vlie_declaration_index::declared_nested_type_id(db.db(), outer_tid, "Inner")
        .expect("expected Outer.Inner");
    let mode_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Mode"),
        &[],
        Nullability::NotNull,
    );

    let sub_out = applied_ty(
        db.db(),
        sub_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let outer_out = applied_ty(
        db.db(),
        outer_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let inner_with_outer = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_tid,
            args: Box::new([]),
            outer: Some(outer_out),
        },
        Nullability::NotNull,
    );

    let scrutinees = all_when_scrutinees(&ctx);
    assert_eq!(scrutinees.len(), 2);

    // 0: `s.get()` where `get` is declared on supertype `Base<T>` and receiver is `Sub<out Mode>`.
    if let Expr::Call {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[scrutinees[0]]
    {
        ctx.in_progress
            .record_expr(recv, InferTy::Resolved(sub_out));
        ctx.in_progress.call_resolutions.insert(
            scrutinees[0],
            Some((base_tid, member_index_named(db.db(), base_tid, "get"))),
        );
    }

    // 1: `inner.outerKey()` where `Inner` has `outer: Some(Outer<out Mode>)`.
    if let Expr::Call {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[scrutinees[1]]
    {
        ctx.in_progress
            .record_expr(recv, InferTy::Resolved(inner_with_outer));
        ctx.in_progress.call_resolutions.insert(
            scrutinees[1],
            Some((
                inner_tid,
                member_index_named(db.db(), inner_tid, "outerKey"),
            )),
        );
    }

    assert!(is_captured_when_subject(&ctx, scrutinees[0]));
    assert!(is_captured_when_subject(&ctx, scrutinees[1]));
}

#[test]
fn path_expression_uses_dispatch_receiver_type_and_ignores_non_member_resolutions() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Box<T>(val item: T)\n\
         fun helper(): Int = 1\n\
         fun caller() {\n\
             when (item) { else -> {} }\n\
             when (helper) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 3, 0);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let mode_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Mode"),
        &[],
        Nullability::NotNull,
    );
    let box_out = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let scrutinees = all_when_scrutinees(&ctx);
    assert_eq!(scrutinees.len(), 2);

    // `Expr::Path` resolved to `ResolvedName::Member` with `dispatch_receiver_types` -> captured!
    ctx.in_progress.path_resolutions.insert(
        scrutinees[0],
        ResolvedName::Member {
            owner: box_tid,
            member_index: member_index_named(db.db(), box_tid, "item"),
        },
    );
    ctx.in_progress
        .dispatch_receiver_types
        .insert(scrutinees[0], box_out);
    assert!(is_captured_when_subject(&ctx, scrutinees[0]));

    // `Expr::Path` resolved to `ResolvedName::TopLevelFn` -> `member_of` returns None -> false.
    ctx.in_progress.path_resolutions.insert(
        scrutinees[1],
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        },
    );
    assert!(!is_captured_when_subject(&ctx, scrutinees[1]));
}
