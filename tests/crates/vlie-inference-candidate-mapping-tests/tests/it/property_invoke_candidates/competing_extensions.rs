// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `competing_extension_property`.

use std::cell::Cell;

use vlie_declaration_index::source_facade;
use vlie_hir_queries::Expr;
use vlie_inference_candidate_mapping::property_invoke_candidates::competing_extension_property;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::Nullability;

use crate::common::{
    StubWalk, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, member_index_named,
    resolve_class,
};

use super::bind_lambda_receiver_at;

#[test]
fn competing_extension_property_returns_none_when_local_or_captured_competes() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Target\n\
         val Target.go: () -> Int get() = { 1 }\n\
         fun caller(t: Target) { t.go() }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let target = resolve_class(d, "p", "Target");
    let ctx = context_for(d, sf, 2, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .map(|(id, _)| id)
        .expect("parameter binding");
    let target_ty = applied_ty(d, target, &[], Nullability::NotNull);

    assert!(
        competing_extension_property::<StubWalk>(
            &ctx,
            call_expr,
            "go",
            vec![target_ty],
            &[ResolvedName::Local(binding)],
            false,
            &|_, _| true,
        )
        .is_none()
    );
    assert!(
        competing_extension_property::<StubWalk>(
            &ctx,
            call_expr,
            "go",
            vec![target_ty],
            &[ResolvedName::Captured {
                owner: ctx.func,
                binding,
            }],
            false,
            &|_, _| true,
        )
        .is_none()
    );
}

#[test]
fn competing_extension_property_finds_top_level_when_unrestricted_and_passes_flag() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Target\n\
         class Other\n\
         val Target.run: () -> Int get() = { 1 }\n\
         fun caller(t: Target) { t.run() }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let target = resolve_class(d, "p", "Target");
    let other = resolve_class(d, "p", "Other");
    let run_idx = member_index_named(d, facade, "run");
    let ctx = context_for(d, sf, 3, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let target_ty = applied_ty(d, target, &[], Nullability::NotNull);
    let other_ty = applied_ty(d, other, &[], Nullability::NotNull);

    let saw_unrestricted = Cell::new(false);
    let prop = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "run",
        vec![other_ty, target_ty],
        &[],
        false,
        &|_, unrestricted| {
            saw_unrestricted.set(unrestricted);
            true
        },
    )
    .expect("expected top-level extension property on second receiver");
    assert!(saw_unrestricted.get());
    assert_eq!(prop.dispatch, None);
    assert_eq!(prop.receiver, target_ty);
    assert!(matches!(
        prop.name,
        ResolvedName::Member {
            owner,
            member_index,
        } | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } if owner == facade && member_index == run_idx
    ));

    let rejected = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "run",
        vec![target_ty],
        &[],
        false,
        &|_, _| false,
    );
    assert!(rejected.is_none());
}

#[test]
fn competing_extension_property_explicit_value_competing_stays_unrestricted_unlike_function() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Target {\n\
             val act: Int = 1\n\
             fun act(): Int = 2\n\
         }\n\
         val Target.act: () -> Int get() = { 3 }\n\
         fun caller(t: Target) { t.act() }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let target = resolve_class(d, "p", "Target");
    let ctx = context_for(d, sf, 2, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let target_ty = applied_ty(d, target, &[], Nullability::NotNull);

    let act_members: Vec<u32> = vlie_declaration_index::type_decl(d, target)
        .members(d)
        .iter()
        .filter(|m| m.name.as_str() == "act")
        .map(|m| m.member_index)
        .collect();
    assert_eq!(act_members.len(), 2);
    let val_member = ResolvedName::Member {
        owner: target,
        member_index: act_members[0],
    };
    let fn_member = ResolvedName::Member {
        owner: target,
        member_index: act_members[1],
    };

    let saw_unrestricted = Cell::new(false);
    let with_val_competing = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "act",
        vec![target_ty],
        &[val_member],
        false,
        &|_, unrestricted| {
            saw_unrestricted.set(unrestricted);
            true
        },
    );
    assert!(with_val_competing.is_some());
    assert!(saw_unrestricted.get());

    let with_fn_competing = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "act",
        vec![target_ty],
        &[fn_member],
        false,
        &|_, _| true,
    );
    assert!(with_fn_competing.is_none());
}

#[test]
fn competing_extension_property_rejects_nullable_property_value_only_when_competing() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Target {\n\
             val invokeMe: Int = 0\n\
         }\n\
         val Target.invokeMe: (() -> Int)? get() = null\n\
         fun caller(t: Target) { t.invokeMe() }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let target = resolve_class(d, "p", "Target");
    let prop_idx = member_index_named(d, target, "invokeMe");
    let ctx = context_for(d, sf, 2, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let target_ty = applied_ty(d, target, &[], Nullability::NotNull);

    let unrestricted = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "invokeMe",
        vec![target_ty],
        &[],
        false,
        &|_, _| true,
    );
    assert!(unrestricted.is_some());

    let competing_val = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "invokeMe",
        vec![target_ty],
        &[ResolvedName::Member {
            owner: target,
            member_index: prop_idx,
        }],
        false,
        &|_, _| true,
    );
    assert!(competing_val.is_none());
}

#[test]
fn competing_extension_property_handles_nullable_dispatch_and_non_null_dispatch_flag() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Target\n\
         class Scope {\n\
             val Target.fire: () -> Int get() = { 1 }\n\
         }\n\
         class Outer {\n\
             fun fire(): Int = 2\n\
             fun caller(t: Target) {\n\
                 val f = { t.fire() }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let target = resolve_class(d, "p", "Target");
    let scope = resolve_class(d, "p", "Scope");
    let outer = resolve_class(d, "p", "Outer");
    let outer_fire = member_index_named(d, outer, "fire");
    let caller_idx = member_index_named(d, outer, "caller");
    let mut ctx = context_for(d, sf, 2, caller_idx);
    let nullable_scope = applied_ty(d, scope, &[], Nullability::Nullable);
    bind_lambda_receiver_at(&mut ctx, 0, nullable_scope);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let target_ty = applied_ty(d, target, &[], Nullability::NotNull);

    let allowed = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "fire",
        vec![target_ty],
        &[],
        false,
        &|_, _| true,
    );
    assert!(allowed.is_some());

    let rejected_flag = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "fire",
        vec![target_ty],
        &[],
        true,
        &|_, _| true,
    );
    assert!(rejected_flag.is_none());

    let rejected_competing = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "fire",
        vec![target_ty],
        &[ResolvedName::Member {
            owner: outer,
            member_index: outer_fire,
        }],
        false,
        &|_, _| true,
    );
    assert!(rejected_competing.is_none());
}

#[test]
fn competing_extension_property_nearer_dispatch_beats_outer_competing_function() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Target\n\
         class InnerScope {\n\
             val Target.action: () -> Int get() = { 1 }\n\
         }\n\
         class Outer {\n\
             fun action(): Int = 2\n\
             fun caller(t: Target) {\n\
                 val f = { action() }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let target = resolve_class(d, "p", "Target");
    let inner_scope = resolve_class(d, "p", "InnerScope");
    let outer = resolve_class(d, "p", "Outer");
    let outer_action = member_index_named(d, outer, "action");
    let caller_idx = member_index_named(d, outer, "caller");
    let mut ctx = context_for(d, sf, 2, caller_idx);
    let inner_scope_ty = applied_ty(d, inner_scope, &[], Nullability::NotNull);
    bind_lambda_receiver_at(&mut ctx, 0, inner_scope_ty);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let target_ty = applied_ty(d, target, &[], Nullability::NotNull);

    let saw_unrestricted = Cell::new(true);
    let chosen = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "action",
        vec![target_ty],
        &[ResolvedName::Member {
            owner: outer,
            member_index: outer_action,
        }],
        false,
        &|_, unrestricted| {
            saw_unrestricted.set(unrestricted);
            true
        },
    )
    .expect("nearer dispatch extension property should beat outer competing method");
    assert!(!saw_unrestricted.get());
    assert_eq!(chosen.dispatch, Some(inner_scope_ty));
}

#[test]
fn competing_extension_property_nullable_receiver_recovers_only_without_competition() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Target {\n\
             val exec: Int = 0\n\
         }\n\
         val Target.exec: () -> Int get() = { 1 }\n\
         fun caller(t: Target?) { t.exec() }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let target = resolve_class(d, "p", "Target");
    let prop_idx = member_index_named(d, target, "exec");
    let ctx = context_for(d, sf, 2, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let nullable_target = applied_ty(d, target, &[], Nullability::Nullable);

    let recovered = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "exec",
        vec![nullable_target],
        &[],
        false,
        &|_, _| true,
    );
    assert!(recovered.is_some());

    let rejected = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "exec",
        vec![nullable_target],
        &[ResolvedName::Member {
            owner: target,
            member_index: prop_idx,
        }],
        false,
        &|_, _| true,
    );
    assert!(rejected.is_none());
}
