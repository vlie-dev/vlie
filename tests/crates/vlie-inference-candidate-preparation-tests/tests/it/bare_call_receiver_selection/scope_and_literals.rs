// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `choose_receiver`, `in_scope`, `in_call_scope`, and `literal_receivers`.

use vlie_hir_queries::{Expr, NarrowTarget, Narrowing, PropertyReceiver, ScopeIdx};
use vlie_inference_candidate_preparation::bare_call_receiver_selection::{
    Names, choose_receiver, in_call_scope, in_scope, literal_receivers,
};
use vlie_inference_context::context::{InferenceContext, LambdaReceiver};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted, find_expr,
    member_index_named, resolve_class,
};

fn lambda_scopes_of<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
) -> Vec<ScopeIdx<'db>> {
    let at = ctx.bwsm.scopes.expr_scopes[&expr];
    ctx.bwsm.scopes.lambda_scopes(at).collect()
}

// ── choose_receiver ────────────────────────────────────────────────────────

#[test]
fn choose_receiver_prefers_applicable_plain_then_applicable_ext_then_fallback() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Foo\n\
         class Bar\n\
         fun action(x: Int) {}\n\
         fun Foo.action(x: String) {}\n\
         fun Bar.action(x: Boolean) {}\n\
         fun runWith(f: Bar.() -> Unit) {}\n\
         class Host : Foo() {\n\
             fun caller() {\n\
                 runWith { action(1) }\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let fid = sf.file_id(db.db());
    let bar_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Bar"),
        &[],
        Nullability::NotNull,
    );
    let host_id = resolve_class(db.db(), "", "Host");

    let mut ctx = context_for(db.db(), sf, 6, 0);
    let lam_expr = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let call_expr = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "action"),
    );
    let lam_scope = lambda_scopes_of(&ctx, call_expr)[0];
    ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam_expr,
            ty: bar_ty,
        },
    );

    let r_plain = Reached::declared(ResolvedName::TopLevelFn {
        file: fid,
        item_index: 2,
    });
    let r_foo_ext = Reached::declared(ResolvedName::TopLevelFn {
        file: fid,
        item_index: 3,
    });
    let r_bar_ext = Reached::declared(ResolvedName::TopLevelFn {
        file: fid,
        item_index: 4,
    });

    // 1. Plain applies -> plain wins immediately with `extended: None`.
    let all: Names<'_> = [r_plain.clone(), r_foo_ext.clone(), r_bar_ext.clone()]
        .into_iter()
        .collect();
    let picked_plain = choose_receiver(&ctx, call_expr, all, &|r| r == &r_plain);
    assert!(picked_plain.applicable);
    assert!(picked_plain.extended.is_none());
    assert_eq!(
        picked_plain.names.as_slice(),
        std::slice::from_ref(&r_plain)
    );

    // 2. Plain does NOT apply, inner `Bar` extension applies -> inner `Bar` wins.
    let all: Names<'_> = [r_plain.clone(), r_foo_ext.clone(), r_bar_ext.clone()]
        .into_iter()
        .collect();
    let picked_bar = choose_receiver(&ctx, call_expr, all, &|r| r == &r_bar_ext);
    assert!(picked_bar.applicable);
    assert_eq!(picked_bar.extended, Some(bar_ty));
    assert_eq!(
        picked_bar.names.as_slice(),
        std::slice::from_ref(&r_bar_ext)
    );

    // 3. Plain and inner `Bar` do NOT apply, outer `Host : Foo` extension applies -> outer wins.
    let all: Names<'_> = [r_plain.clone(), r_foo_ext.clone(), r_bar_ext.clone()]
        .into_iter()
        .collect();
    let picked_foo = choose_receiver(&ctx, call_expr, all, &|r| r == &r_foo_ext);
    assert!(picked_foo.applicable);
    assert!(matches!(
        picked_foo.extended.map(|t| t.kind(ctx.db)),
        Some(TypeKind::Applied { base, .. }) if *base == host_id
    ));
    assert_eq!(
        picked_foo.names.as_slice(),
        std::slice::from_ref(&r_foo_ext)
    );

    // 4. Neither plain nor any extension applies, plain non-empty -> falls back to plain.
    let all: Names<'_> = [r_plain.clone(), r_foo_ext.clone(), r_bar_ext.clone()]
        .into_iter()
        .collect();
    let fallback_plain = choose_receiver(&ctx, call_expr, all, &|_| false);
    assert!(fallback_plain.applicable);
    assert!(fallback_plain.extended.is_none());
    assert_eq!(
        fallback_plain.names.as_slice(),
        std::slice::from_ref(&r_plain)
    );

    // 5. Extensions only (plain empty) and none applies -> falls back to innermost fitting receiver (`Bar`).
    let exts_only: Names<'_> = [r_foo_ext.clone(), r_bar_ext.clone()].into_iter().collect();
    let fallback_ext = choose_receiver(&ctx, call_expr, exts_only, &|_| false);
    assert!(fallback_ext.applicable);
    assert_eq!(fallback_ext.extended, Some(bar_ty));
    assert_eq!(
        fallback_ext.names.as_slice(),
        std::slice::from_ref(&r_bar_ext)
    );

    // 6. Plain only (no extensions) returns plain without touching implicit receivers.
    let plain_only: Names<'_> = [r_plain.clone()].into_iter().collect();
    let only_p = choose_receiver(&ctx, call_expr, plain_only, &|_| false);
    assert!(only_p.extended.is_none());
    assert_eq!(only_p.names.as_slice(), &[r_plain]);
}

#[test]
fn choose_receiver_with_unfitting_extensions_only_returns_empty_names() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Ghost\n\
         fun Ghost.haunt() {}\n\
         fun topCaller() { haunt() }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let r_ghost = Reached::declared(ResolvedName::TopLevelFn {
        file: sf.file_id(ctx.db),
        item_index: 1,
    });
    let names: Names<'_> = [r_ghost].into_iter().collect();

    let result = choose_receiver(&ctx, call_expr, names, &|_| true);
    assert!(result.applicable);
    assert!(result.extended.is_none());
    assert!(result.names.is_empty());
}

// ── in_scope and in_call_scope ─────────────────────────────────────────────

#[test]
fn in_scope_respects_lexical_layers_and_accepts_predicate() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun ping(a: String) {}\n\
         class Host {\n\
             fun ping(a: Int) {}\n\
             fun caller() { ping(1) }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let host_id = resolve_class(db.db(), "", "Host");
    let ping_idx = member_index_named(db.db(), host_id, "ping");
    let caller_idx = member_index_named(db.db(), host_id, "caller");
    let ctx = context_for(db.db(), sf, 1, caller_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let member_ping = ResolvedName::Member {
        owner: host_id,
        member_index: ping_idx,
    };
    let top_ping = ResolvedName::TopLevelFn {
        file: sf.file_id(ctx.db),
        item_index: 0,
    };

    // Accepting everything stops at the nearest layer (Host.ping).
    let nearest = in_scope(&ctx, call_expr, "ping", &|_| true);
    assert_eq!(nearest.len(), 1);
    assert_eq!(nearest[0].name, member_ping);

    // Rejecting Host.ping walks outward to top-level `ping`.
    let outer = in_scope(&ctx, call_expr, "ping", &|r| r.name != member_ping);
    assert_eq!(outer.len(), 1);
    assert_eq!(outer[0].name, top_ping);

    // Rejecting all or searching missing name returns empty.
    assert!(in_scope(&ctx, call_expr, "ping", &|_| false).is_empty());
    assert!(in_scope(&ctx, call_expr, "missing", &|_| true).is_empty());
}

#[test]
fn in_call_scope_resolves_both_functions_and_constructors_across_scopes() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Widget(val x: Int)\n\
         fun helper(x: String) {}\n\
         class Host {\n\
             fun helper(x: Int) {}\n\
             fun build() {\n\
                 Widget(1)\n\
                 helper(1)\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let widget_id = resolve_class(db.db(), "", "Widget");
    let host_id = resolve_class(db.db(), "", "Host");
    let helper_idx = member_index_named(db.db(), host_id, "helper");
    let build_idx = member_index_named(db.db(), host_id, "build");
    let ctx = context_for(db.db(), sf, 2, build_idx);

    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 2);

    // Namespace::Both finds class `Widget` (constructor call target), whereas in_scope (Value) does not.
    let widget_call = ReceiverCall {
        expr_id: calls[0],
        method_name: "Widget",
        args: &[],
        arg_tys: &[],
        type_args: &[],
        pass: Pass::Final,
    };
    let widget_found = in_call_scope(&ctx, &widget_call, &|_| true);
    assert!(
        widget_found
            .iter()
            .any(|r| matches!(r.name, ResolvedName::Type(id) if id == widget_id)),
        "expected Widget type in call scope, got {widget_found:?}",
    );
    assert!(in_scope(&ctx, calls[0], "Widget", &|_| true).is_empty());

    // Applicability predicate skips Host.helper and falls outward to top-level helper.
    let helper_call = ReceiverCall {
        expr_id: calls[1],
        method_name: "helper",
        args: &[],
        arg_tys: &[],
        type_args: &[],
        pass: Pass::Final,
    };
    let member_helper = ResolvedName::Member {
        owner: host_id,
        member_index: helper_idx,
    };
    let top_helper = ResolvedName::TopLevelFn {
        file: sf.file_id(ctx.db),
        item_index: 1,
    };
    let near = in_call_scope(&ctx, &helper_call, &|_| true);
    assert_eq!(near.len(), 1);
    assert_eq!(near[0].name, member_helper);

    let far = in_call_scope(&ctx, &helper_call, &|r| r.name != member_helper);
    assert_eq!(far.len(), 1);
    assert_eq!(far[0].name, top_helper);

    // Unknown name returns empty.
    let missing = ReceiverCall {
        expr_id: calls[1],
        method_name: "nonexistent",
        args: &[],
        arg_tys: &[],
        type_args: &[],
        pass: Pass::Final,
    };
    assert!(in_call_scope(&ctx, &missing, &|_| true).is_empty());
}

// ── literal_receivers ──────────────────────────────────────────────────────

#[test]
fn literal_receivers_are_suppressed_by_accepted_local_but_not_rejected_local_or_top_level() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Outer\n\
         class Inner\n\
         fun globalFn() {}\n\
         fun withOuter(f: Outer.() -> Unit) {}\n\
         fun withInner(f: Inner.() -> Unit) {}\n\
         fun caller() {\n\
             fun localFn() {}\n\
             withOuter {\n\
                 withInner {\n\
                     localFn()\n\
                 }\n\
             }\n\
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

    let mut ctx = context_for(db.db(), sf, 5, 0);
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    // `localFn` plus the two receiver lambdas (`withOuter`, `withInner`).
    assert_eq!(lambdas.len(), 3);
    let call_expr = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "localFn"),
    );

    // Without lambda receiver scopes populated, literal_receivers is empty.
    assert!(literal_receivers(&ctx, call_expr, "localFn", &|_| true).is_empty());

    let scopes = lambda_scopes_of(&ctx, call_expr);
    assert_eq!(scopes.len(), 2);
    // scopes[0] is innermost (`Inner`), scopes[1] is outer (`Outer`).
    ctx.lambda_receiver_scopes.insert(
        scopes[0],
        LambdaReceiver {
            lambda: lambdas[2],
            ty: inner_ty,
        },
    );
    ctx.lambda_receiver_scopes.insert(
        scopes[1],
        LambdaReceiver {
            lambda: lambdas[1],
            ty: outer_ty,
        },
    );

    // Accepted local function shadows all literal receivers -> returns empty.
    assert!(literal_receivers(&ctx, call_expr, "localFn", &|_| true).is_empty());

    // Rejected local function does NOT shadow literal receivers -> returns [Inner, Outer].
    let when_rejected = literal_receivers(&ctx, call_expr, "localFn", &|_| false);
    assert_eq!(when_rejected.len(), 2);
    assert_eq!(when_rejected[0].ty, inner_ty);
    assert_eq!(when_rejected[1].ty, outer_ty);

    // Top-level (non-local) function does NOT suppress literal receivers even when accepted.
    let for_global = literal_receivers(&ctx, call_expr, "globalFn", &|_| true);
    assert_eq!(for_global.len(), 2);
    assert_eq!(for_global[0].ty, inner_ty);
    assert_eq!(for_global[1].ty, outer_ty);

    // Name not declared locally keeps both literal receivers in innermost-first order.
    let for_other = literal_receivers(&ctx, call_expr, "unknownName", &|_| true);
    assert_eq!(for_other.len(), 2);
    assert_eq!(for_other[0].ty, inner_ty);
    assert_eq!(for_other[1].ty, outer_ty);
}

#[test]
fn literal_receivers_include_smart_cast_enclosing_class_receiver() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base {\n\
             fun caller() { probe() }\n\
         }\n\
         class Sub : Base()\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let base_id = resolve_class(db.db(), "", "Base");
    let sub_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Sub"),
        &[],
        Nullability::NotNull,
    );
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    // Without smart cast, enclosing class dispatch receiver is not a literal receiver.
    assert!(literal_receivers(&ctx, call_expr, "probe", &|_| true).is_empty());

    // Narrowing `this` (`Dispatch(Base)`) to `Sub` surfaces it in `literal_receivers`.
    ctx.refinements.narrow_target(
        &NarrowTarget::Receiver(PropertyReceiver::Dispatch(base_id)),
        Narrowing::IsType(sub_ty),
    );
    let narrowed = literal_receivers(&ctx, call_expr, "probe", &|_| true);
    assert_eq!(narrowed.len(), 1);
    assert_eq!(narrowed[0].ty, sub_ty);
    assert!(narrowed[0].smart_cast);
}
