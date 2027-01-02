// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `taking_receiver_for_use`, `on_receiver_matching_for_use`,
//! `on_receiver_for_use`, `on_implicit_receiver`, and `implicit_receiver_of`.

use vlie_declaration_index::KotlinApiUseSite;
use vlie_hir_queries::Expr;
use vlie_inference_candidate_preparation::extension_property_lookup::{
    implicit_receiver_of, on_implicit_receiver, on_receiver_for_use, on_receiver_matching_for_use,
    taking_receiver_for_use,
};
use vlie_inference_context::context::LambdaReceiver;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use super::{FirstWalk, RejectWalk, configure_api_version, find_path_expr, lambda_scopes_of};
use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, member_index_named, resolve_class,
};

// ── taking_receiver_for_use ────────────────────────────────────────────────

#[test]
fn taking_receiver_for_use_resolves_top_level_subtype_and_generic_extension_properties() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base\n\
         class Sub : Base()\n\
         class Other\n\
         class Box<T>\n\
         val Base.tag: String get() = \"b\"\n\
         val <T> Box<T>.head: T get() = null as T\n\
         fun caller() { tag }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 6, 0);
    let expr = find_path_expr(&ctx, "tag");

    let base_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Base"),
        &[],
        Nullability::NotNull,
    );
    let sub_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Sub"),
        &[],
        Nullability::NotNull,
    );
    let other_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Other"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let box_int = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Box"),
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    let on_base = taking_receiver_for_use::<FirstWalk>(
        &ctx,
        expr,
        "tag",
        base_ty,
        KotlinApiUseSite::Read,
        &|_| true,
    )
    .expect("Base.tag");
    assert_eq!(on_base.ty, str_ty);
    assert_eq!(on_base.receiver, base_ty);
    assert!(on_base.dispatch.is_none());

    let on_sub = taking_receiver_for_use::<FirstWalk>(
        &ctx,
        expr,
        "tag",
        sub_ty,
        KotlinApiUseSite::Read,
        &|_| true,
    )
    .expect("Sub.tag");
    assert_eq!(on_sub.ty, str_ty);
    assert_eq!(on_sub.receiver, sub_ty);

    assert!(
        taking_receiver_for_use::<FirstWalk>(
            &ctx,
            expr,
            "tag",
            other_ty,
            KotlinApiUseSite::Read,
            &|_| true
        )
        .is_none()
    );

    // Generic extension property `val <T> Box<T>.head: T` on `Box<Int>` -> `Int`.
    let on_box = taking_receiver_for_use::<FirstWalk>(
        &ctx,
        expr,
        "head",
        box_int,
        KotlinApiUseSite::Read,
        &|_| true,
    )
    .expect("Box<Int>.head");
    assert_eq!(on_box.ty, int_ty);
    assert_eq!(on_box.receiver, box_int);
    assert!(on_box.dispatch.is_none());

    // `accepts` predicate rejecting all properties yields None.
    assert!(
        taking_receiver_for_use::<FirstWalk>(
            &ctx,
            expr,
            "tag",
            base_ty,
            KotlinApiUseSite::Read,
            &|_| false
        )
        .is_none()
    );

    // Walker returning None from `most_specific_extension_property` yields None.
    assert!(
        taking_receiver_for_use::<RejectWalk>(
            &ctx,
            expr,
            "tag",
            base_ty,
            KotlinApiUseSite::Read,
            &|_| true
        )
        .is_none()
    );
}

#[test]
fn taking_receiver_for_use_resolves_member_extension_with_generic_dispatch_and_visibility() {
    let mut db = TestDb::new();
    let (_other_sf, _) = db.add_kotlin(
        "package demo\n\
         class Target\n\
         private val Target.hiddenExt: Int get() = 1\n",
    );
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Box<T>\n\
         class Host<U> {\n\
             val Box<U>.unpacked: U get() = null as U\n\
             fun probe() { unpacked }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let host_id = resolve_class(db.db(), "demo", "Host");
    let probe_idx = member_index_named(db.db(), host_id, "probe");
    let ctx = context_for(db.db(), sf, 1, probe_idx);
    let expr = find_path_expr(&ctx, "unpacked");

    let host_tp = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: host_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let box_u = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "demo", "Box"),
        &[TypeArg::Invariant(host_tp)],
        Nullability::NotNull,
    );

    let prop = taking_receiver_for_use::<FirstWalk>(
        &ctx,
        expr,
        "unpacked",
        box_u,
        KotlinApiUseSite::Read,
        &|_| true,
    )
    .expect("member extension unpacked");
    assert_eq!(prop.ty, host_tp);
    assert!(matches!(
        prop.dispatch.map(|d| d.kind(ctx.db)),
        Some(TypeKind::Applied { base, .. }) if *base == host_id
    ));

    // Private top-level extension property from another file is invisible.
    let target_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "demo", "Target"),
        &[],
        Nullability::NotNull,
    );
    assert!(
        taking_receiver_for_use::<FirstWalk>(
            &ctx,
            expr,
            "hiddenExt",
            target_ty,
            KotlinApiUseSite::Read,
            &|_| true,
        )
        .is_none()
    );
}

// ── on_receiver_matching_for_use and on_receiver_for_use ───────────────────

#[test]
fn on_receiver_matching_for_use_handles_error_nullable_direct_and_non_null_recovery() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Item\n\
         val Item.nnProp: Int get() = 1\n\
         val Item?.nullProp: String get() = \"\"\n\
         fun caller() { nnProp }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);
    let expr = find_path_expr(&ctx, "nnProp");

    let item_id = resolve_class(ctx.db, "", "Item");
    let item_nn = applied_ty(ctx.db, item_id, &[], Nullability::NotNull);
    let item_q = applied_ty(ctx.db, item_id, &[], Nullability::Nullable);
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    // Error receiver immediately returns None.
    assert!(
        on_receiver_matching_for_use::<FirstWalk>(
            &ctx,
            expr,
            "nnProp",
            Type::new_error(ctx.db),
            KotlinApiUseSite::Read,
            &|_| true,
        )
        .is_none()
    );

    // `taking_receiver_for_use` rejects nullable receiver for non-null extension...
    assert!(
        taking_receiver_for_use::<FirstWalk>(
            &ctx,
            expr,
            "nnProp",
            item_q,
            KotlinApiUseSite::Read,
            &|_| true,
        )
        .is_none()
    );
    // ...whereas `on_receiver_matching_for_use` recovers by stripping nullability to `Item`.
    let recovered = on_receiver_matching_for_use::<FirstWalk>(
        &ctx,
        expr,
        "nnProp",
        item_q,
        KotlinApiUseSite::Read,
        &|_| true,
    )
    .expect("recovered Item?.nnProp");
    assert_eq!(recovered.ty, int_ty);
    assert_eq!(recovered.receiver, item_nn);

    // Recovery still honors `accepts` predicate.
    assert!(
        on_receiver_matching_for_use::<FirstWalk>(
            &ctx,
            expr,
            "nnProp",
            item_q,
            KotlinApiUseSite::Read,
            &|_| false,
        )
        .is_none()
    );

    // Nullable extension matches directly without stripping nullability.
    let direct_null =
        on_receiver_for_use::<FirstWalk>(&ctx, expr, "nullProp", item_q, KotlinApiUseSite::Read)
            .expect("Item?.nullProp");
    assert_eq!(direct_null.ty, str_ty);
    assert_eq!(direct_null.receiver, item_q);

    // Non-null receiver also matches nullable extension directly.
    let nn_on_null =
        on_receiver_for_use::<FirstWalk>(&ctx, expr, "nullProp", item_nn, KotlinApiUseSite::Read)
            .expect("Item.nullProp");
    assert_eq!(nn_on_null.ty, str_ty);
    assert_eq!(nn_on_null.receiver, item_nn);
}

#[test]
fn on_receiver_and_on_implicit_receiver_observe_since_kotlin_for_read_and_write() {
    let mut db = TestDb::new();
    let (sf, fid) = db.add_kotlin(
        "class Node\n\
         @set:SinceKotlin(\"2.1\")\n\
         var Node.split: Int\n\
             get() = 1\n\
             set(v) {}\n\
         fun Node.useSite() {\n\
             val r = split\n\
             split = 2\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    configure_api_version(&mut db, fid, "2.0");
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let node_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Node"),
        &[],
        Nullability::NotNull,
    );
    let assign_target = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .expect("assignment target");
    let read_expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Path(p)
                if id != assign_target && p.segments.len() == 1 && p.segments[0] == "split" =>
            {
                Some(id)
            }
            _ => None,
        })
        .expect("read expression");

    assert!(
        on_receiver_for_use::<FirstWalk>(&ctx, read_expr, "split", node_ty, KotlinApiUseSite::Read)
            .is_some()
    );
    assert!(
        on_receiver_for_use::<FirstWalk>(
            &ctx,
            read_expr,
            "split",
            node_ty,
            KotlinApiUseSite::Reference,
        )
        .is_some()
    );
    assert!(
        on_receiver_for_use::<FirstWalk>(
            &ctx,
            read_expr,
            "split",
            node_ty,
            KotlinApiUseSite::Write,
        )
        .is_none()
    );

    // `on_implicit_receiver` infers Read on `read_expr` and Write on `assign_target`.
    assert!(on_implicit_receiver::<FirstWalk>(&ctx, read_expr, "split").is_some());
    assert!(on_implicit_receiver::<FirstWalk>(&ctx, assign_target, "split").is_none());
}

// ── on_implicit_receiver and implicit_receiver_of ──────────────────────────

#[test]
fn on_implicit_receiver_picks_innermost_fitting_receiver_and_skips_unfitting_inner() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Outer\n\
         class Inner\n\
         class Other\n\
         val Outer.shared: String get() = \"o\"\n\
         val Inner.shared: Int get() = 1\n\
         val Outer.outerOnly: Boolean get() = true\n\
         fun runInner(f: Inner.() -> Unit) {}\n\
         fun Outer.caller() {\n\
             runInner { shared }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let outer_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Outer"),
        &[],
        Nullability::NotNull,
    );
    let inner_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Inner"),
        &[],
        Nullability::NotNull,
    );
    let other_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Other"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let bool_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );

    let mut ctx = context_for(db.db(), sf, 7, 0);
    let lam = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let expr = find_path_expr(&ctx, "shared");
    let lam_scope = lambda_scopes_of(&ctx, expr)[0];
    ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam,
            ty: inner_ty,
        },
    );

    // Inner `Inner.shared` beats outer `Outer.shared`.
    let picked = on_implicit_receiver::<FirstWalk>(&ctx, expr, "shared").expect("Inner.shared");
    assert_eq!(picked.ty, int_ty);
    assert_eq!(picked.receiver, inner_ty);

    // `outerOnly` skips non-matching inner `Inner` and finds outer `Outer`.
    let outer_prop =
        on_implicit_receiver::<FirstWalk>(&ctx, expr, "outerOnly").expect("Outer.outerOnly");
    assert_eq!(outer_prop.ty, bool_ty);
    assert_eq!(outer_prop.receiver, outer_ty);

    // Missing property name returns None immediately.
    assert!(on_implicit_receiver::<FirstWalk>(&ctx, expr, "noSuch").is_none());

    // Swapping inner receiver to `Other` makes `shared` fall out to `Outer.shared`.
    ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam,
            ty: other_ty,
        },
    );
    let fell_out = on_implicit_receiver::<FirstWalk>(&ctx, expr, "shared").expect("Outer.shared");
    assert_eq!(fell_out.receiver, outer_ty);
}

#[test]
fn implicit_receiver_of_resolves_top_level_and_dispatched_member_extension_properties() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Target\n\
         class Other\n\
         val Target.topExt: Int get() = 1\n\
         fun withTarget(f: Target.() -> Unit) {}\n\
         class Host<T> {\n\
             val Target.memberExt: T get() = null as T\n\
             val plainProp: Int = 0\n\
             fun run() {\n\
                 withTarget { memberExt }\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let host_id = resolve_class(db.db(), "", "Host");
    let target_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Target"),
        &[],
        Nullability::NotNull,
    );
    let other_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Other"),
        &[],
        Nullability::NotNull,
    );
    let member_ext_idx = member_index_named(db.db(), host_id, "memberExt");
    let plain_idx = member_index_named(db.db(), host_id, "plainProp");
    let run_idx = member_index_named(db.db(), host_id, "run");

    let mut ctx = context_for(db.db(), sf, 4, run_idx);
    let lam = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let expr = find_path_expr(&ctx, "memberExt");
    let lam_scope = lambda_scopes_of(&ctx, expr)[0];
    ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam,
            ty: target_ty,
        },
    );

    let member_ext_name = ResolvedName::Member {
        owner: host_id,
        member_index: member_ext_idx,
    };
    assert_eq!(
        implicit_receiver_of(&ctx, expr, &member_ext_name),
        Some(target_ty),
    );

    // Extension variant form also works.
    let ext_variant = ResolvedName::Extension {
        receiver: host_id,
        member_index: member_ext_idx,
    };
    assert_eq!(
        implicit_receiver_of(&ctx, expr, &ext_variant),
        Some(target_ty),
    );

    // Plain (non-extension) property and Error return None.
    let plain_name = ResolvedName::Member {
        owner: host_id,
        member_index: plain_idx,
    };
    assert!(implicit_receiver_of(&ctx, expr, &plain_name).is_none());
    assert!(implicit_receiver_of(&ctx, expr, &ResolvedName::Error).is_none());

    // When lambda receiver is unrelated `Other`, `memberExt` has no fitting implicit receiver.
    ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam,
            ty: other_ty,
        },
    );
    assert!(implicit_receiver_of(&ctx, expr, &member_ext_name).is_none());
}
