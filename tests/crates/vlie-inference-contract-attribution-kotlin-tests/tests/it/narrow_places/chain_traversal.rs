// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `receiver_chain_stability` across multi-hop qualified chains,
//! captured/delegated/aliased roots, companion/object classifiers, bare members,
//! and Java/untrackable receivers.

use smol_str::SmolStr;
use vlie_declaration_index::companion_type_id_in;
use vlie_hir_queries::{Expr, NarrowTarget};
use vlie_inference_contract_attribution_kotlin::narrow_places::{
    ChainStability, receiver_chain_stability,
};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability};

use super::receiver_chains::assert_unstable;
use super::{
    StubWalk, attach_implicit_it, binding_named, class_method_context, class_ty,
    find_all_field_accesses, find_all_lambdas, find_all_paths, find_field_access, find_path,
    find_this, kotlin_fixture, kotlin_with_java_fixture, record_field, top_level_fn_context,
};
use crate::common::{member_index_named, resolve_class};

#[test]
fn qualified_chains_report_earliest_unstable_intermediate_and_handle_safe_and_not_null_links() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Delegate { operator fun getValue(t: Any?, p: Any?): Mid = Mid() }\n\
         class Leaf { val stableLeaf: Any? = null; var mutLeaf: Any? = null }\n\
         class Mid { val stableLeafHolder: Leaf = Leaf(); var mutLeafHolder: Leaf = Leaf() }\n\
         class Root {\n\
             val stableMid: Mid = Mid()\n\
             var mutMid: Mid = Mid()\n\
             val delegatedMid: Mid by Delegate()\n\
         }\n\
         fun inspect(r: Root?) {\n\
             val ok1 = r.stableMid.stableLeafHolder.stableLeaf\n\
             val ok2 = r?.stableMid?.stableLeafHolder?.stableLeaf\n\
             val ok3 = r!!.stableMid!!.stableLeafHolder!!.stableLeaf\n\
             val err1 = r.mutMid.stableLeafHolder.stableLeaf\n\
             val err2 = r.delegatedMid.mutLeafHolder.mutLeaf\n\
             val err3 = r.stableMid.mutLeafHolder.mutLeaf\n\
             val err4 = r.stableMid.stableLeafHolder.mutLeaf\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "inspect");
    let root_tid = resolve_class(db.db(), "demo", "Root");
    let mid_tid = resolve_class(db.db(), "demo", "Mid");
    let leaf_tid = resolve_class(db.db(), "demo", "Leaf");
    let root_ty = class_ty(db.db(), "demo", "Root", Nullability::NotNull);
    let mid_ty = class_ty(db.db(), "demo", "Mid", Nullability::NotNull);
    let leaf_ty = class_ty(db.db(), "demo", "Leaf", Nullability::NotNull);

    for r_path in find_all_paths(&ctx, "r") {
        ctx.in_progress
            .record_expr(r_path, InferTy::Resolved(root_ty));
    }
    for access in find_all_field_accesses(&ctx, "stableMid") {
        record_field(&mut ctx, access, root_tid, "stableMid", root_ty);
        ctx.in_progress
            .record_expr(access, InferTy::Resolved(mid_ty));
    }
    for access in find_all_field_accesses(&ctx, "mutMid") {
        record_field(&mut ctx, access, root_tid, "mutMid", root_ty);
        ctx.in_progress
            .record_expr(access, InferTy::Resolved(mid_ty));
    }
    for access in find_all_field_accesses(&ctx, "delegatedMid") {
        record_field(&mut ctx, access, root_tid, "delegatedMid", root_ty);
        ctx.in_progress
            .record_expr(access, InferTy::Resolved(mid_ty));
    }
    for access in find_all_field_accesses(&ctx, "stableLeafHolder") {
        record_field(&mut ctx, access, mid_tid, "stableLeafHolder", mid_ty);
        ctx.in_progress
            .record_expr(access, InferTy::Resolved(leaf_ty));
    }
    for access in find_all_field_accesses(&ctx, "mutLeafHolder") {
        record_field(&mut ctx, access, mid_tid, "mutLeafHolder", mid_ty);
        ctx.in_progress
            .record_expr(access, InferTy::Resolved(leaf_ty));
    }
    let wrappers: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::SafeCall { call, .. } | Expr::NotNullAssert(call) => Some((id, *call)),
            _ => None,
        })
        .collect();
    for (wrapper, inner) in wrappers {
        if let InferTy::Resolved(ty) = ctx.expr_ty(inner) {
            ctx.in_progress.record_expr(wrapper, InferTy::Resolved(ty));
        }
    }

    let stable_leaf_idx = member_index_named(db.db(), leaf_tid, "stableLeaf");
    let mut_leaf_idx = member_index_named(db.db(), leaf_tid, "mutLeaf");
    let stable_leaves = find_all_field_accesses(&ctx, "stableLeaf");
    let mut_leaves = find_all_field_accesses(&ctx, "mutLeaf");
    assert_eq!(stable_leaves.len(), 4);
    assert_eq!(mut_leaves.len(), 3);

    let recv_of = |access| match ctx.bwsm.body.exprs[access] {
        Expr::FieldAccess { receiver, .. } => receiver,
        _ => panic!("expected FieldAccess"),
    };

    // ok1 (plain), ok2 (safe-call), ok3 (not-null assert): all stable.
    for &access in &stable_leaves[..3] {
        assert_eq!(
            receiver_chain_stability::<StubWalk>(
                &ctx,
                recv_of(access),
                leaf_tid,
                stable_leaf_idx,
                &SmolStr::new("stableLeaf"),
            ),
            ChainStability::Stable {
                is_kotlin_property: true,
            }
        );
    }

    // err1: `r.mutMid.stableLeafHolder.stableLeaf` reports `mutMid` (K17001).
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(stable_leaves[3]),
            leaf_tid,
            stable_leaf_idx,
            &SmolStr::new("stableLeaf"),
        ),
        "K17001",
        "mutMid",
    );

    // err2: `r.delegatedMid.mutLeafHolder.mutLeaf` reports earliest unstable `delegatedMid` (K17003).
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(mut_leaves[0]),
            leaf_tid,
            mut_leaf_idx,
            &SmolStr::new("mutLeaf"),
        ),
        "K17003",
        "delegatedMid",
    );

    // err3: `r.stableMid.mutLeafHolder.mutLeaf` reports `mutLeafHolder` (K17001) before `mutLeaf`.
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(mut_leaves[1]),
            leaf_tid,
            mut_leaf_idx,
            &SmolStr::new("mutLeaf"),
        ),
        "K17001",
        "mutLeafHolder",
    );

    // err4: `r.stableMid.stableLeafHolder.mutLeaf` reports leaf `mutLeaf` (K17001).
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(mut_leaves[2]),
            leaf_tid,
            mut_leaf_idx,
            &SmolStr::new("mutLeaf"),
        ),
        "K17001",
        "mutLeaf",
    );
}

#[test]
fn root_local_delegated_captured_and_aliased_instability_surface_in_chain() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Delegate { operator fun getValue(t: Any?, p: Any?): Box = Box() }\n\
         class Box { val text: Any? = null }\n\
         fun defer(block: () -> Unit) {}\n\
         fun check() {\n\
             val delBox by Delegate()\n\
             var capBox = Box()\n\
             val aliasBox = capBox\n\
             defer { capBox = Box() }\n\
             val a = delBox.text\n\
             val b = capBox.text\n\
             val c = aliasBox.text\n\
             val d = { it.text }\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let box_ty = class_ty(db.db(), "demo", "Box", Nullability::NotNull);
    let text_idx = member_index_named(db.db(), box_tid, "text");

    let cap_b = binding_named(&ctx, "capBox");
    let alias_b = binding_named(&ctx, "aliasBox");
    ctx.refinements
        .alias(&NarrowTarget::Local(alias_b), &NarrowTarget::Local(cap_b));

    let lambdas = find_all_lambdas(&ctx);
    assert_eq!(lambdas.len(), 2);
    let writer_lambda = lambdas[0];
    let it_lambda = lambdas[1];
    attach_implicit_it(&mut ctx, it_lambda, Some(box_ty));

    let text_accesses = find_all_field_accesses(&ctx, "text");
    assert_eq!(text_accesses.len(), 4);
    for &access in &text_accesses {
        record_field(&mut ctx, access, box_tid, "text", box_ty);
    }
    let recv_of = |access| match ctx.bwsm.body.exprs[access] {
        Expr::FieldAccess { receiver, .. } => receiver,
        _ => panic!("expected FieldAccess"),
    };

    // Delegated local root -> K17003 naming `delBox`.
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(text_accesses[0]),
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        "K17003",
        "delBox",
    );

    // Captured reassigned local root -> K17005 naming `capBox`.
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(text_accesses[1]),
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        "K17005",
        "capBox",
    );

    // Stable local alias `aliasBox` whose representative `capBox` is unstable -> K17005 naming `capBox`.
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(text_accesses[2]),
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        "K17005",
        "capBox",
    );

    // Implicit `it` root -> stable.
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(text_accesses[3]),
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );

    // Marking `writer_lambda` in-place makes both `capBox.text` and `aliasBox.text` stable.
    ctx.in_place_closures.insert(writer_lambda);
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(text_accesses[1]),
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(text_accesses[2]),
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
}

#[test]
fn companion_object_and_singleton_classifiers_resolve_effective_receiver_type() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         open class CompBase { open val inheritedOpen: Any? = null }\n\
         object Singleton { val ok: Any? = null; var mut: Any? = null }\n\
         class Host {\n\
             companion object : CompBase() {\n\
                 val compVal: Any? = null\n\
                 var compVar: Any? = null\n\
             }\n\
         }\n\
         fun check() {\n\
             val a = Singleton.ok\n\
             val b = Singleton.mut\n\
             val c = Host.compVal\n\
             val d = Host.compVar\n\
             val e = Host.inheritedOpen\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let singleton_tid = resolve_class(db.db(), "demo", "Singleton");
    let singleton_ty = class_ty(db.db(), "demo", "Singleton", Nullability::NotNull);
    let host_tid = resolve_class(db.db(), "demo", "Host");
    let host_ty = class_ty(db.db(), "demo", "Host", Nullability::NotNull);
    let comp_tid = companion_type_id_in(db.db(), ctx.view, host_tid).expect("companion");
    let comp_base_tid = resolve_class(db.db(), "demo", "CompBase");

    for p in find_all_paths(&ctx, "Singleton") {
        ctx.in_progress.record_type_name(p, singleton_tid);
        ctx.in_progress
            .record_expr(p, InferTy::Resolved(singleton_ty));
    }
    for p in find_all_paths(&ctx, "Host") {
        ctx.in_progress.record_type_name(p, host_tid);
        ctx.in_progress.record_expr(p, InferTy::Resolved(host_ty));
    }

    let recv_of = |name: &str| match ctx.bwsm.body.exprs[find_field_access(&ctx, name)] {
        Expr::FieldAccess { receiver, .. } => receiver,
        _ => panic!("expected FieldAccess `{name}`"),
    };

    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of("ok"),
            singleton_tid,
            member_index_named(db.db(), singleton_tid, "ok"),
            &SmolStr::new("ok"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of("mut"),
            singleton_tid,
            member_index_named(db.db(), singleton_tid, "mut"),
            &SmolStr::new("mut"),
        ),
        "K17001",
        "mut",
    );
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of("compVal"),
            comp_tid,
            member_index_named(db.db(), comp_tid, "compVal"),
            &SmolStr::new("compVal"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of("compVar"),
            comp_tid,
            member_index_named(db.db(), comp_tid, "compVar"),
            &SmolStr::new("compVar"),
        ),
        "K17001",
        "compVar",
    );
    // `field_receiver_type` resolves class qualifier `Host` to its final companion object,
    // so `inheritedOpen` from `CompBase` is stable on `Host.inheritedOpen`.
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of("inheritedOpen"),
            comp_base_tid,
            member_index_named(db.db(), comp_base_tid, "inheritedOpen"),
            &SmolStr::new("inheritedOpen"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
}

#[test]
fn bare_member_root_and_this_chain_judge_member_property_stability() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box { val text: Any? = null }\n\
         open class Host {\n\
             val stableBox: Box = Box()\n\
             var mutBox: Box = Box()\n\
             open val openBox: Box = Box()\n\
             fun check() {\n\
                 val a = stableBox.text\n\
                 val b = mutBox.text\n\
                 val c = openBox.text\n\
                 val d = this.mutBox.text\n\
                 val e = this.stableBox.text\n\
             }\n\
         }\n",
    );
    let mut ctx = class_method_context(db.db(), sf, "demo", "Host", "check");
    let host_tid = resolve_class(db.db(), "demo", "Host");
    let host_ty = class_ty(db.db(), "demo", "Host", Nullability::NotNull);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let box_ty = class_ty(db.db(), "demo", "Box", Nullability::NotNull);
    let text_idx = member_index_named(db.db(), box_tid, "text");

    let stable_p = find_path(&ctx, "stableBox");
    let mut_p = find_path(&ctx, "mutBox");
    let open_p = find_path(&ctx, "openBox");

    let text_accesses = find_all_field_accesses(&ctx, "text");
    assert_eq!(text_accesses.len(), 5);
    for &access in &text_accesses {
        record_field(&mut ctx, access, box_tid, "text", box_ty);
    }

    // Before `path_resolutions` is filled on bare member roots, stability is Untrackable.
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            stable_p,
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        ChainStability::Untrackable
    );

    ctx.in_progress.path_resolutions.insert(
        stable_p,
        ResolvedName::Member {
            owner: host_tid,
            member_index: member_index_named(db.db(), host_tid, "stableBox"),
        },
    );
    ctx.in_progress.path_resolutions.insert(
        mut_p,
        ResolvedName::Member {
            owner: host_tid,
            member_index: member_index_named(db.db(), host_tid, "mutBox"),
        },
    );
    ctx.in_progress.path_resolutions.insert(
        open_p,
        ResolvedName::Member {
            owner: host_tid,
            member_index: member_index_named(db.db(), host_tid, "openBox"),
        },
    );

    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            stable_p,
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            mut_p,
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        "K17001",
        "mutBox",
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            open_p,
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        "K17004",
        "openBox",
    );

    // `this.mutBox.text` and `this.stableBox.text` walk through the `FieldAccess` intermediate.
    let this_mut = find_field_access(&ctx, "mutBox");
    let this_stable = find_field_access(&ctx, "stableBox");
    record_field(&mut ctx, this_mut, host_tid, "mutBox", host_ty);
    record_field(&mut ctx, this_stable, host_tid, "stableBox", host_ty);

    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            this_mut,
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        "K17001",
        "mutBox",
    );
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            this_stable,
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
}

#[test]
fn java_fields_getters_missing_resolutions_and_non_place_receivers() {
    let (db, _java_sf, kt_sf) = kotlin_with_java_fixture(
        "package interop;\n\
         public class JavaHolder {\n\
             public String rawField;\n\
             public String getLabel() { return null; }\n\
             public JavaHolder next;\n\
         }\n",
        "package app\n\
         import interop.JavaHolder\n\
         class Box { val text: Any? = null }\n\
         fun makeBox(): Box = Box()\n\
         class KtChild : JavaHolder() {\n\
             fun check(j: JavaHolder, anyVal: Any?) {\n\
                 val a = this.rawField\n\
                 val b = j.rawField\n\
                 val c = j.label\n\
                 val d = j.next.rawField\n\
                 val e = makeBox().text\n\
                 val f = (anyVal as? Box)?.text\n\
                 val g = next.rawField\n\
             }\n\
         }\n",
    );
    let mut ctx = class_method_context(db.db(), kt_sf, "app", "KtChild", "check");
    let java_tid = resolve_class(db.db(), "interop", "JavaHolder");
    let java_ty = class_ty(db.db(), "interop", "JavaHolder", Nullability::NotNull);
    let child_ty = class_ty(db.db(), "app", "KtChild", Nullability::NotNull);
    let box_tid = resolve_class(db.db(), "app", "Box");
    let box_ty = class_ty(db.db(), "app", "Box", Nullability::NotNull);

    let raw_idx = member_index_named(db.db(), java_tid, "rawField");
    let getter_idx = member_index_named(db.db(), java_tid, "getLabel");
    let next_idx = member_index_named(db.db(), java_tid, "next");
    let text_idx = member_index_named(db.db(), box_tid, "text");

    let this_expr = find_this(&ctx, None);
    ctx.in_progress
        .record_expr(this_expr, InferTy::Resolved(child_ty));

    // Plain Java field directly on `this` -> Stable { is_kotlin_property: false }.
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            this_expr,
            java_tid,
            raw_idx,
            &SmolStr::new("rawField"),
        ),
        ChainStability::Stable {
            is_kotlin_property: false,
        }
    );

    // Java field and Java getter on non-`this` local receiver -> Untrackable.
    let j_paths = find_all_paths(&ctx, "j");
    assert_eq!(j_paths.len(), 3);
    for &p in &j_paths {
        ctx.in_progress.record_expr(p, InferTy::Resolved(java_ty));
    }
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            j_paths[0],
            java_tid,
            raw_idx,
            &SmolStr::new("rawField"),
        ),
        ChainStability::Untrackable
    );
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            j_paths[1],
            java_tid,
            getter_idx,
            &SmolStr::new("label"),
        ),
        ChainStability::Untrackable
    );

    // Intermediate `j.next` without `field_resolutions`, and with Java field resolution -> Untrackable.
    let next_access = find_field_access(&ctx, "next");
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            next_access,
            java_tid,
            raw_idx,
            &SmolStr::new("rawField"),
        ),
        ChainStability::Untrackable
    );
    record_field(&mut ctx, next_access, java_tid, "next", java_ty);
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            next_access,
            java_tid,
            raw_idx,
            &SmolStr::new("rawField"),
        ),
        ChainStability::Untrackable
    );

    // Call receiver `makeBox().text` and safe-cast receiver `(anyVal as? Box)?.text` -> Untrackable.
    let text_accesses = find_all_field_accesses(&ctx, "text");
    assert_eq!(text_accesses.len(), 2);
    for &access in &text_accesses {
        record_field(&mut ctx, access, box_tid, "text", box_ty);
    }
    let recv_of = |access| match ctx.bwsm.body.exprs[access] {
        Expr::FieldAccess { receiver, .. } => receiver,
        _ => panic!("expected FieldAccess"),
    };
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(text_accesses[0]),
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        ChainStability::Untrackable
    );
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            recv_of(text_accesses[1]),
            box_tid,
            text_idx,
            &SmolStr::new("text"),
        ),
        ChainStability::Untrackable
    );

    // Bare Java field root `next.rawField` -> Untrackable even with `path_resolutions`.
    let next_path = find_path(&ctx, "next");
    ctx.in_progress.path_resolutions.insert(
        next_path,
        ResolvedName::Member {
            owner: java_tid,
            member_index: next_idx,
        },
    );
    ctx.in_progress
        .record_expr(next_path, InferTy::Resolved(java_ty));
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            next_path,
            java_tid,
            raw_idx,
            &SmolStr::new("rawField"),
        ),
        ChainStability::Untrackable
    );
}
