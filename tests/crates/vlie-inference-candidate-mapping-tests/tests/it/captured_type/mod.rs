// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::captured_type`.

mod calls_and_operators;
mod chains;

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_candidate_mapping::captured_type::{
    captured_subjects, is_captured_when_subject,
};
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{Db, TestDb, TypeId};
use vlie_type_model::{CaptureSite, InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted, member_index_named,
    prim_ty, resolve_class,
};

pub(super) fn all_when_scrutinees<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    find_all_exprs_sorted(ctx, |e| matches!(e, Expr::Match { .. }))
        .into_iter()
        .map(|id| match &ctx.bwsm.body.exprs[id] {
            Expr::Match { scrutinee, .. } => *scrutinee,
            _ => unreachable!(),
        })
        .collect()
}

pub(super) fn first_when_scrutinee<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    all_when_scrutinees(ctx)[0]
}

pub(super) fn make_captured<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site: CaptureSite::Receiver,
            siblings: Box::new([]),
        },
        nullability,
    )
}

#[test]
fn is_captured_classifies_invariant_contravariant_covariant_and_out_of_bounds_params() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class InvBox<T>\n\
         class OutBox<out T>\n\
         class InBox<in T>\n\
         fun caller(x: Mode) {\n\
             when (x) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 4, 0);
    let scrutinee = first_when_scrutinee(&ctx);
    let mode_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Mode"),
        &[],
        Nullability::NotNull,
    );
    let inv_tid = resolve_class(db.db(), "demo", "InvBox");
    let out_tid = resolve_class(db.db(), "demo", "OutBox");
    let in_tid = resolve_class(db.db(), "demo", "InBox");

    // Invariant type parameter capture -> true (both NotNull and Nullable).
    let inv_cap = make_captured(db.db(), inv_tid, 0, mode_ty, None, Nullability::NotNull);
    ctx.captured_results.insert(scrutinee, inv_cap);
    assert!(is_captured_when_subject(&ctx, scrutinee));
    assert_eq!(captured_subjects(&ctx), vec![scrutinee]);

    let inv_cap_null = make_captured(db.db(), inv_tid, 0, mode_ty, None, Nullability::Nullable);
    ctx.captured_results.insert(scrutinee, inv_cap_null);
    assert!(is_captured_when_subject(&ctx, scrutinee));

    // Contravariant `in` type parameter capture -> true.
    let in_cap = make_captured(
        db.db(),
        in_tid,
        0,
        mode_ty,
        Some(mode_ty),
        Nullability::NotNull,
    );
    ctx.captured_results.insert(scrutinee, in_cap);
    assert!(is_captured_when_subject(&ctx, scrutinee));

    // Covariant `out` type parameter -> Kotlin doesn't capture `out` params -> false.
    let out_cap = make_captured(db.db(), out_tid, 0, mode_ty, None, Nullability::NotNull);
    ctx.captured_results.insert(scrutinee, out_cap);
    assert!(!is_captured_when_subject(&ctx, scrutinee));
    assert!(captured_subjects(&ctx).is_empty());

    // Out-of-bounds parameter index (`get` returns None -> `is_none_or` is true) -> true.
    let oob_cap = make_captured(db.db(), out_tid, 5, mode_ty, None, Nullability::NotNull);
    ctx.captured_results.insert(scrutinee, oob_cap);
    assert!(is_captured_when_subject(&ctx, scrutinee));
}

#[test]
fn is_captured_inspects_flexible_lower_bound_and_intersection_parts_and_rejects_plain_types() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class InvBox<T>\n\
         class OutBox<out T>\n\
         fun caller(x: Mode) {\n\
             when (x) { else -> {} }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 3, 0);
    let scrutinee = first_when_scrutinee(&ctx);
    let mode_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Mode"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let inv_tid = resolve_class(db.db(), "demo", "InvBox");
    let out_tid = resolve_class(db.db(), "demo", "OutBox");
    let inv_cap = make_captured(db.db(), inv_tid, 0, mode_ty, None, Nullability::NotNull);
    let out_cap = make_captured(db.db(), out_tid, 0, mode_ty, None, Nullability::NotNull);

    // Flexible wrapping a captured lower bound -> true.
    let flex_cap = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: inv_cap,
            upper: inv_cap.with_top_nullability(db.db(), Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    ctx.captured_results.insert(scrutinee, flex_cap);
    assert!(is_captured_when_subject(&ctx, scrutinee));

    // Flexible wrapping a non-captured lower bound -> false.
    let flex_plain = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: mode_ty,
            upper: mode_ty.with_top_nullability(db.db(), Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    ctx.captured_results.insert(scrutinee, flex_plain);
    assert!(!is_captured_when_subject(&ctx, scrutinee));

    // Intersection with one captured part -> true.
    let inter_cap = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([str_ty, inv_cap])),
        Nullability::NotNull,
    );
    ctx.captured_results.insert(scrutinee, inter_cap);
    assert!(is_captured_when_subject(&ctx, scrutinee));

    // Intersection with only covariant/plain parts -> false.
    let inter_plain = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([str_ty, out_cap, mode_ty])),
        Nullability::NotNull,
    );
    ctx.captured_results.insert(scrutinee, inter_plain);
    assert!(!is_captured_when_subject(&ctx, scrutinee));

    // Plain Applied, Primitive, and Error types -> false.
    for plain in [
        mode_ty,
        prim_ty(db.db(), PrimitiveType::Int),
        Type::new_error(db.db()),
    ] {
        ctx.captured_results.insert(scrutinee, plain);
        assert!(!is_captured_when_subject(&ctx, scrutinee));
    }
}

#[test]
fn declared_when_subject_follows_initializer_while_ordinary_local_variable_does_not() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Box<T> {\n\
             fun get(): T = throw Exception()\n\
         }\n\
         fun caller(b: Box<out Mode>) {\n\
             when (val s = b.get()) { else -> {} }\n\
             val approx = b.get()\n\
             when (approx) { else -> {} }\n\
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
    let box_out_mode = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let get_idx = member_index_named(db.db(), box_tid, "get");

    let calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "get"),
    );
    assert_eq!(calls.len(), 2);
    for &call in &calls {
        let recv = match &ctx.bwsm.body.exprs[call] {
            Expr::Call {
                receiver: Some(r), ..
            } => *r,
            _ => unreachable!(),
        };
        ctx.in_progress
            .record_expr(recv, InferTy::Resolved(box_out_mode));
        ctx.in_progress
            .call_resolutions
            .insert(call, Some((box_tid, get_idx)));
    }

    let scrutinees = all_when_scrutinees(&ctx);
    assert_eq!(scrutinees.len(), 2);

    // First `when (val s = b.get())` uses a synthesized LocalRef -> inspects initializer `b.get()` -> captured!
    assert!(is_captured_when_subject(&ctx, scrutinees[0]));
    // Second `val approx = b.get(); when (approx)` uses a source-written LocalRef -> already approximated -> NOT captured!
    assert!(!is_captured_when_subject(&ctx, scrutinees[1]));
    assert_eq!(captured_subjects(&ctx), vec![scrutinees[0]]);
}

#[test]
fn captured_subjects_filters_multiple_when_expressions_in_one_body() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         sealed class Mode\n\
         class Box<T> {\n\
             fun get(): T = throw Exception()\n\
         }\n\
         fun caller(proj: Box<out Mode>, exact: Box<Mode>) {\n\
             when (proj.get()) { else -> {} }\n\
             when (exact.get()) { else -> {} }\n\
             when (val s = proj.get()) { else -> {} }\n\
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
    let box_out = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(mode_ty)],
        Nullability::NotNull,
    );
    let box_exact = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(mode_ty)],
        Nullability::NotNull,
    );
    let get_idx = member_index_named(db.db(), box_tid, "get");

    let calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "get"),
    );
    assert_eq!(calls.len(), 3);
    let recv_tys = [box_out, box_exact, box_out];
    for (&call, ty) in calls.iter().zip(recv_tys) {
        let recv = match &ctx.bwsm.body.exprs[call] {
            Expr::Call {
                receiver: Some(r), ..
            } => *r,
            _ => unreachable!(),
        };
        ctx.in_progress.record_expr(recv, InferTy::Resolved(ty));
        ctx.in_progress
            .call_resolutions
            .insert(call, Some((box_tid, get_idx)));
    }

    let scrutinees = all_when_scrutinees(&ctx);
    let found = captured_subjects(&ctx);
    assert_eq!(found.len(), 2);
    assert!(found.contains(&scrutinees[0]));
    assert!(!found.contains(&scrutinees[1]));
    assert!(found.contains(&scrutinees[2]));
}
