// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Array indexing, function/operator `invoke`, extension properties, local value callees,
//! and `bare_receiver` unwrapping tests for `vlie_inference_candidate_mapping::captured_type`.

use vlie_hir_queries::Expr;
use vlie_inference_candidate_mapping::captured_type::is_captured_when_subject;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

use super::{all_when_scrutinees, first_when_scrutinee, make_captured};
use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for, fn_ty, member_index_named, prim_ty,
    resolve_class,
};

#[test]
fn index_on_projected_kotlin_array_and_java_reference_array_captures_element_unlike_primitive_array()
 {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         fun caller(aOut: Array<out Mode>, aStar: Array<*>, aInv: Array<Mode>, jRef: Array<Mode>, jPrim: Array<Int>) {\n\
             when (aOut[0]) { else -> {} }\n\
             when (aStar[0]) { else -> {} }\n\
             when (aInv[0]) { else -> {} }\n\
             when (jRef[0]) { else -> {} }\n\
             when (jPrim[0]) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 1, 0);
    let arr_tid = resolve_class(db.db(), "kotlin", "Array");
    let mode_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Mode"),
        &[],
        Nullability::NotNull,
    );

    let kt_arr_out = applied_ty(
        db.db(),
        arr_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let kt_arr_star = applied_ty(db.db(), arr_tid, &[TypeArg::Star], Nullability::NotNull);
    let kt_arr_inv = applied_ty(
        db.db(),
        arr_tid,
        &[TypeArg::Invariant(mode_ty)],
        Nullability::NotNull,
    );
    let java_ref_arr = array_ty(db.db(), mode_ty);
    let java_prim_arr = array_ty(db.db(), prim_ty(db.db(), PrimitiveType::Int));

    let scrutinees = all_when_scrutinees(&ctx);
    assert_eq!(scrutinees.len(), 5);
    let base_tys = [
        kt_arr_out,
        kt_arr_star,
        kt_arr_inv,
        java_ref_arr,
        java_prim_arr,
    ];
    for (&scrutinee, ty) in scrutinees.iter().zip(base_tys) {
        let Expr::Index { base, .. } = ctx.bwsm.body.exprs[scrutinee] else {
            unreachable!()
        };
        ctx.in_progress.record_expr(base, InferTy::Resolved(ty));
    }

    assert!(is_captured_when_subject(&ctx, scrutinees[0]));
    assert!(is_captured_when_subject(&ctx, scrutinees[1]));
    assert!(!is_captured_when_subject(&ctx, scrutinees[2]));
    // Java reference array becomes `Array<out Mode>` via `bare_receiver`, so its element is captured.
    assert!(is_captured_when_subject(&ctx, scrutinees[3]));
    // Java primitive array is not converted to `Array<out Int>`, so it is not captured.
    assert!(!is_captured_when_subject(&ctx, scrutinees[4]));
}

#[test]
fn explicit_invoke_call_on_function_type_and_flexible_function_returns_captured_result() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Box<T>\n\
         fun caller(fCap: () -> Mode, fFlex: () -> Mode, fPlain: () -> Mode) {\n\
             when (fCap.invoke()) { else -> {} }\n\
             when (fFlex.invoke()) { else -> {} }\n\
             when (fPlain.invoke()) { else -> {} }\n\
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
    let cap_mode = make_captured(db.db(), box_tid, 0, mode_ty, None, Nullability::NotNull);
    let fn_cap = fn_ty(db.db(), None, &[], cap_mode, false);
    let fn_flex = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: fn_cap,
            upper: fn_cap.with_top_nullability(db.db(), Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    let fn_plain = fn_ty(db.db(), None, &[], mode_ty, false);

    let scrutinees = all_when_scrutinees(&ctx);
    assert_eq!(scrutinees.len(), 3);
    for (&scrutinee, ty) in scrutinees.iter().zip([fn_cap, fn_flex, fn_plain]) {
        let Expr::Call {
            receiver: Some(recv),
            ..
        } = ctx.bwsm.body.exprs[scrutinee]
        else {
            unreachable!()
        };
        ctx.in_progress.record_expr(recv, InferTy::Resolved(ty));
    }

    assert!(is_captured_when_subject(&ctx, scrutinees[0]));
    assert!(is_captured_when_subject(&ctx, scrutinees[1]));
    assert!(!is_captured_when_subject(&ctx, scrutinees[2]));
}

#[test]
fn property_call_invokes_function_value_or_operator_invoke_and_preserves_capture() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Invoker<R> {\n\
             operator fun invoke(): R = throw Exception()\n\
         }\n\
         class Box<T>(val fnProp: () -> T, val invProp: Invoker<T>)\n\
         fun caller(b: Box<out Mode>, plain: Box<Mode>) {\n\
             when (b.fnProp()) { else -> {} }\n\
             when (b.invProp()) { else -> {} }\n\
             when (plain.invProp()) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 3, 0);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let inv_tid = resolve_class(db.db(), "demo", "Invoker");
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
    let box_plain = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(mode_ty)],
        Nullability::NotNull,
    );
    let fn_prop_idx = member_index_named(db.db(), box_tid, "fnProp");
    let inv_prop_idx = member_index_named(db.db(), box_tid, "invProp");
    let invoke_idx = member_index_named(db.db(), inv_tid, "invoke");

    let scrutinees = all_when_scrutinees(&ctx);
    assert_eq!(scrutinees.len(), 3);

    // 0: `b.fnProp()` -> `calls_property` is true, `invoked_operators` is None -> `function_result` yields `CAP`!
    if let Expr::Call {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[scrutinees[0]]
    {
        ctx.in_progress.record_expr(r, InferTy::Resolved(box_out));
        ctx.in_progress
            .call_resolutions
            .insert(scrutinees[0], Some((box_tid, fn_prop_idx)));
    }

    // 1: `b.invProp()` -> `calls_property` + `invoked_operators` -> `Invoker<CAP>.invoke()` yields `CAP`!
    if let Expr::Call {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[scrutinees[1]]
    {
        ctx.in_progress.record_expr(r, InferTy::Resolved(box_out));
        ctx.in_progress
            .call_resolutions
            .insert(scrutinees[1], Some((box_tid, inv_prop_idx)));
        ctx.invoked_operators
            .insert(scrutinees[1], (inv_tid, invoke_idx));
    }

    // 2: `plain.invProp()` -> `Invoker<Mode>.invoke()` yields plain `Mode` -> false.
    if let Expr::Call {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[scrutinees[2]]
    {
        ctx.in_progress.record_expr(r, InferTy::Resolved(box_plain));
        ctx.in_progress
            .call_resolutions
            .insert(scrutinees[2], Some((box_tid, inv_prop_idx)));
        ctx.invoked_operators
            .insert(scrutinees[2], (inv_tid, invoke_idx));
    }

    assert!(is_captured_when_subject(&ctx, scrutinees[0]));
    assert!(is_captured_when_subject(&ctx, scrutinees[1]));
    assert!(!is_captured_when_subject(&ctx, scrutinees[2]));
}

#[test]
fn local_value_callee_with_invoked_operator_returns_captured_result() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Invoker<R> {\n\
             operator fun invoke(): R = throw Exception()\n\
         }\n\
         fun caller(invProj: Invoker<out Mode>, invPlain: Invoker<Mode>) {\n\
             when (invProj()) { else -> {} }\n\
             when (invPlain()) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 2, 0);
    let inv_tid = resolve_class(db.db(), "demo", "Invoker");
    let mode_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Mode"),
        &[],
        Nullability::NotNull,
    );
    let inv_out = applied_ty(
        db.db(),
        inv_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let inv_plain = applied_ty(
        db.db(),
        inv_tid,
        &[TypeArg::Invariant(mode_ty)],
        Nullability::NotNull,
    );
    let invoke_idx = member_index_named(db.db(), inv_tid, "invoke");

    let b_proj = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "invProj").then_some(id))
        .expect("expected invProj binding");
    let b_plain = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "invPlain").then_some(id))
        .expect("expected invPlain binding");

    ctx.binding_types.insert(b_proj, InferTy::Resolved(inv_out));
    ctx.binding_types
        .insert(b_plain, InferTy::Resolved(inv_plain));

    let scrutinees = all_when_scrutinees(&ctx);
    assert_eq!(scrutinees.len(), 2);

    ctx.value_callees.insert(scrutinees[0], (ctx.func, b_proj));
    ctx.invoked_operators
        .insert(scrutinees[0], (inv_tid, invoke_idx));
    ctx.value_callees.insert(scrutinees[1], (ctx.func, b_plain));
    ctx.invoked_operators
        .insert(scrutinees[1], (inv_tid, invoke_idx));

    assert!(is_captured_when_subject(&ctx, scrutinees[0]));
    assert!(!is_captured_when_subject(&ctx, scrutinees[1]));
}

#[test]
fn generic_extension_property_captures_explicit_and_implicit_projected_receivers() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Box<T>(val raw: T)\n\
         val <T> Box<T>.extVal: T get() = raw\n\
         fun caller(bOut: Box<out Mode>, bPlain: Box<Mode>) {\n\
             when (bOut.extVal) { else -> {} }\n\
             when (bPlain.extVal) { else -> {} }\n\
         }\n\
         fun Box<out Mode>.useImplicit() {\n\
             when (extVal) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let facade_tid =
        vlie_declaration_index::source_facade(db.db(), sf).expect("expected Kotlin file facade");
    let ext_idx = member_index_named(db.db(), facade_tid, "extVal");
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
    let box_plain = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(mode_ty)],
        Nullability::NotNull,
    );

    // Explicit receiver `bOut.extVal` vs `bPlain.extVal`.
    let mut ctx = context_for(db.db(), sf, 3, 0);
    let scrutinees = all_when_scrutinees(&ctx);
    assert_eq!(scrutinees.len(), 2);
    for (&scrutinee, ty) in scrutinees.iter().zip([box_out, box_plain]) {
        if let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[scrutinee] {
            ctx.in_progress.record_expr(receiver, InferTy::Resolved(ty));
        }
        ctx.in_progress.path_resolutions.insert(
            scrutinee,
            ResolvedName::Extension {
                receiver: facade_tid,
                member_index: ext_idx,
            },
        );
    }
    assert!(is_captured_when_subject(&ctx, scrutinees[0]));
    assert!(!is_captured_when_subject(&ctx, scrutinees[1]));

    // Implicit receiver inside `fun Box<out Mode>.useImplicit()` for bare `extVal`.
    let mut imp_ctx = context_for(db.db(), sf, 4, 0);
    let imp_scrutinee = first_when_scrutinee(&imp_ctx);
    imp_ctx.in_progress.path_resolutions.insert(
        imp_scrutinee,
        ResolvedName::Extension {
            receiver: facade_tid,
            member_index: ext_idx,
        },
    );
    assert!(is_captured_when_subject(&imp_ctx, imp_scrutinee));
}

#[test]
fn bare_receiver_unwraps_captured_upper_bound_and_terminates_on_cyclic_capture() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Box<T> {\n\
             fun get(): T = throw Exception()\n\
         }\n\
         class Holder<H>\n\
         fun caller(x: Box<out Mode>) {\n\
             when (x.get()) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 3, 0);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let holder_tid = resolve_class(db.db(), "demo", "Holder");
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
    let get_idx = member_index_named(db.db(), box_tid, "get");

    let scrutinee = first_when_scrutinee(&ctx);
    let Expr::Call {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[scrutinee]
    else {
        unreachable!()
    };
    ctx.in_progress
        .call_resolutions
        .insert(scrutinee, Some((box_tid, get_idx)));

    // Receiver is a `Captured` type whose upper bound is `Box<out Mode>`: `bare_receiver` unwraps
    // the capture to `Box<out Mode>`, then `.get()` returns captured `Mode` -> true!
    let cap_of_box = make_captured(db.db(), holder_tid, 0, box_out, None, Nullability::NotNull);
    ctx.in_progress
        .record_expr(recv, InferTy::Resolved(cap_of_box));
    assert!(is_captured_when_subject(&ctx, scrutinee));

    // Cyclic self-bounded capture (`upper` = self placeholder) must terminate safely without looping.
    let self_placeholder = Type::capture_self_placeholder(db.db(), holder_tid, 0);
    let cyclic_cap = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: holder_tid,
            index: 0,
            upper: self_placeholder,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    ctx.in_progress
        .record_expr(recv, InferTy::Resolved(cyclic_cap));
    assert!(!is_captured_when_subject(&ctx, scrutinee));

    // Relocated two-node mutually bounded sibling-capture cycle (`A -> B -> A`):
    // verify both sibling links before traversal and ensure `bare_receiver` terminates cleanly.
    let p0 = Type::capture_self_placeholder(db.db(), holder_tid, 0);
    let p1 = Type::capture_self_placeholder(db.db(), holder_tid, 1);
    let cap_a = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: holder_tid,
            index: 0,
            upper: p1,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::new([CaptureBounds {
                index: 1,
                upper: p0,
                lower: None,
            }]),
        },
        Nullability::NotNull,
    );
    let cap_b = cap_a
        .captured_upper(db.db())
        .expect("mutually bounded capture A must step to sibling B");
    assert_ne!(cap_b, cap_a);
    assert_eq!(cap_b.captured_upper(db.db()), Some(cap_a));
    ctx.in_progress.record_expr(recv, InferTy::Resolved(cap_a));
    assert!(!is_captured_when_subject(&ctx, scrutinee));
}
