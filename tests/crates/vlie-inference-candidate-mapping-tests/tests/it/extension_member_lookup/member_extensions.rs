// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `all_member_extensions` and signature deduplication.

use vlie_core::KotlinVersion;
use vlie_declaration_index::KotlinApiUseSite;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, FunctionLoc, InnerClass, InnerMember, InnerStep};
use vlie_inference_candidate_mapping::extension_member_lookup::all_member_extensions;
use vlie_inference_receiver_lookup::call_site::ReceiverAccess;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, member_index_named,
    member_indices_named, resolve_class,
};

use super::{bind_first_lambda_receiver, context_for_loc, set_kotlin_version};

#[test]
fn all_member_extensions_finds_member_extension_functions_and_skips_plain_methods() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Host {\n\
             fun String.tag(): Int = 1\n\
             fun tag(): Int = 2\n\
             fun use(s: String) { s.tag() }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host = resolve_class(d, "p", "Host");
    let use_idx = member_index_named(d, host, "use");
    let ctx = context_for(d, sf, 0, use_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let found = all_member_extensions(&ctx, call_expr, "tag", ReceiverAccess::Call);
    assert_eq!(found.len(), 1);
    let tag_indices = member_indices_named(d, host, "tag");
    assert_eq!(tag_indices.len(), 2);
    assert_eq!(
        found[0],
        ResolvedName::Member {
            owner: host,
            member_index: tag_indices[0],
        }
    );
}

#[test]
fn all_member_extensions_returns_empty_in_top_level_function_without_receivers() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun String.ext(): Int = 1\n\
         fun caller(s: String) { s.ext() }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = context_for(d, sf, 1, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let found = all_member_extensions(&ctx, call_expr, "ext", ReceiverAccess::Call);
    assert!(found.is_empty());
    let prop_found = all_member_extensions(
        &ctx,
        call_expr,
        "ext",
        ReceiverAccess::Property(KotlinApiUseSite::Read),
    );
    assert!(prop_found.is_empty());
}

#[test]
fn all_member_extensions_deduplicates_overridden_member_extension_keeping_subclass() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class Base {\n\
             open fun String.fmt(x: Int): String = this\n\
         }\n\
         class Sub : Base() {\n\
             override fun String.fmt(x: Int): String = this\n\
             fun run(s: String) { s.fmt(1) }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let sub = resolve_class(d, "p", "Sub");
    let sub_fmt = member_index_named(d, sub, "fmt");
    let run_idx = member_index_named(d, sub, "run");
    let ctx = context_for(d, sf, 1, run_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let found = all_member_extensions(&ctx, call_expr, "fmt", ReceiverAccess::Call);
    assert_eq!(
        found,
        vec![ResolvedName::Member {
            owner: sub,
            member_index: sub_fmt,
        }]
    );
}

#[test]
fn all_member_extensions_keeps_distinct_overloads_across_hierarchy() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class Base {\n\
             fun Int.render(): String = \"\"\n\
         }\n\
         class Sub : Base() {\n\
             fun String.render(): String = this\n\
             fun run(s: String) { s.render() }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let base = resolve_class(d, "p", "Base");
    let sub = resolve_class(d, "p", "Sub");
    let base_render = member_index_named(d, base, "render");
    let sub_render = member_index_named(d, sub, "render");
    let run_idx = member_index_named(d, sub, "run");
    let ctx = context_for(d, sf, 1, run_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let found = all_member_extensions(&ctx, call_expr, "render", ReceiverAccess::Call);
    assert_eq!(
        found,
        vec![
            ResolvedName::Member {
                owner: sub,
                member_index: sub_render,
            },
            ResolvedName::Member {
                owner: base,
                member_index: base_render,
            },
        ]
    );
}

#[test]
fn all_member_extensions_hides_private_superclass_extension_but_keeps_own_private() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class Base {\n\
             private fun Int.secret(): Int = 1\n\
         }\n\
         class Sub : Base() {\n\
             private fun String.secret(): Int = 2\n\
             fun run(s: String) { s.secret() }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let sub = resolve_class(d, "p", "Sub");
    let sub_secret = member_index_named(d, sub, "secret");
    let run_idx = member_index_named(d, sub, "run");
    let ctx = context_for(d, sf, 1, run_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let found = all_member_extensions(&ctx, call_expr, "secret", ReceiverAccess::Call);
    assert_eq!(
        found,
        vec![ResolvedName::Member {
            owner: sub,
            member_index: sub_secret,
        }]
    );
}

#[test]
fn all_member_extensions_respects_since_kotlin_api_availability() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    set_kotlin_version(&mut db, KotlinVersion::V2_0);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Host {\n\
             @SinceKotlin(\"2.5\")\n\
             fun String.futureExt(): Int = 1\n\
             fun String.currentExt(): Int = 2\n\
             fun run(s: String) { s.futureExt() }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host = resolve_class(d, "p", "Host");
    let run_idx = member_index_named(d, host, "run");
    let ctx = context_for(d, sf, 0, run_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    assert!(all_member_extensions(&ctx, call_expr, "futureExt", ReceiverAccess::Call).is_empty());
    assert_eq!(
        all_member_extensions(&ctx, call_expr, "currentExt", ReceiverAccess::Call).len(),
        1
    );
    drop(ctx);

    set_kotlin_version(&mut db, KotlinVersion::V2_5);
    let d = db.db();
    let host = resolve_class(d, "p", "Host");
    let run_idx = member_index_named(d, host, "run");
    let ctx = context_for(d, sf, 0, run_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(
        all_member_extensions(&ctx, call_expr, "futureExt", ReceiverAccess::Call).len(),
        1
    );
}

#[test]
fn all_member_extensions_call_vs_property_access_controls_extension_properties() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Host {\n\
             fun String.item(): Int = 1\n\
             val String.item: Int get() = 2\n\
             fun run(s: String) { s.item }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host = resolve_class(d, "p", "Host");
    let run_idx = member_index_named(d, host, "run");
    let item_indices = member_indices_named(d, host, "item");
    assert_eq!(item_indices.len(), 2);
    let ctx = context_for(d, sf, 0, run_idx);
    let access_expr = find_expr(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));

    let call_only = all_member_extensions(&ctx, access_expr, "item", ReceiverAccess::Call);
    assert_eq!(
        call_only,
        vec![ResolvedName::Member {
            owner: host,
            member_index: item_indices[0],
        }]
    );

    let prop_read = all_member_extensions(
        &ctx,
        access_expr,
        "item",
        ReceiverAccess::Property(KotlinApiUseSite::Read),
    );
    assert_eq!(prop_read.len(), 2);
    assert_eq!(
        prop_read[0],
        ResolvedName::Member {
            owner: host,
            member_index: item_indices[0],
        }
    );
    assert!(matches!(
        prop_read[1],
        ResolvedName::Member {
            owner,
            member_index,
        } | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } if owner == host && member_index == item_indices[1]
    ));
}

#[test]
fn all_member_extensions_walks_inner_and_outer_implicit_receivers_in_order() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Outer {\n\
             fun String.op(): Int = 1\n\
             inner class Inner {\n\
                 fun String.op(): Int = 2\n\
                 fun work(s: String) { s.op() }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let outer = resolve_class(d, "p", "Outer");
    let inner = vlie_declaration_index::declared_nested_type_id(d, outer, "Inner")
        .expect("expected nested class Inner");
    let outer_op = member_index_named(d, outer, "op");
    let inner_op = member_index_named(d, inner, "op");
    let work_idx = member_index_named(d, inner, "work");
    let inner_tree = vlie_item_tree::queries::item_tree(d, sf);
    let inner_loc = vlie_declaration_index::locate_class_path(inner_tree, &inner.fqn(d).class_path)
        .expect("Inner class loc");
    let func = FunctionLoc::of_member(d, sf.file_id(d), inner_loc, work_idx);
    let ctx = context_for_loc(d, sf, func);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let found = all_member_extensions(&ctx, call_expr, "op", ReceiverAccess::Call);
    assert_eq!(
        found,
        vec![
            ResolvedName::Member {
                owner: inner,
                member_index: inner_op,
            },
            ResolvedName::Member {
                owner: outer,
                member_index: outer_op,
            },
        ]
    );
}

#[test]
fn all_member_extensions_collects_from_lambda_receiver_and_enclosing_class() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Scope {\n\
             fun String.mark(): Int = 1\n\
             val String.label: Int get() = 1\n\
         }\n\
         class Host {\n\
             fun String.mark(): Int = 2\n\
             fun run(s: String, f: Scope.() -> Unit) {\n\
                 val g = { s.mark() }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let scope = resolve_class(d, "p", "Scope");
    let host = resolve_class(d, "p", "Host");
    let scope_mark = member_index_named(d, scope, "mark");
    let host_mark = member_index_named(d, host, "mark");
    let run_idx = member_index_named(d, host, "run");
    let mut ctx = context_for(d, sf, 1, run_idx);
    let scope_ty = applied_ty(d, scope, &[], Nullability::NotNull);
    bind_first_lambda_receiver(&mut ctx, scope_ty);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let found = all_member_extensions(&ctx, call_expr, "mark", ReceiverAccess::Call);
    assert_eq!(
        found,
        vec![
            ResolvedName::Member {
                owner: scope,
                member_index: scope_mark,
            },
            ResolvedName::Member {
                owner: host,
                member_index: host_mark,
            },
        ]
    );

    let prop_found = all_member_extensions(
        &ctx,
        call_expr,
        "label",
        ReceiverAccess::Property(KotlinApiUseSite::Read),
    );
    assert_eq!(prop_found.len(), 1);
}

#[test]
fn all_member_extensions_deduplicates_diamond_interface_inheritance_through_intersection() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         interface Root {\n\
             fun String.ping(): Int = 1\n\
         }\n\
         interface Left : Root\n\
         interface Right : Root\n\
         class Host {\n\
             fun run(s: String) {\n\
                 val g = { s.ping() }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let root = resolve_class(d, "p", "Root");
    let left = resolve_class(d, "p", "Left");
    let right = resolve_class(d, "p", "Right");
    let host = resolve_class(d, "p", "Host");
    let root_ping = member_index_named(d, root, "ping");
    let run_idx = member_index_named(d, host, "run");
    let mut ctx = context_for(d, sf, 3, run_idx);
    let inter = Type::new(
        d,
        TypeKind::Intersection(Box::new([
            applied_ty(d, left, &[], Nullability::NotNull),
            applied_ty(d, right, &[], Nullability::NotNull),
        ])),
        Nullability::NotNull,
    );
    bind_first_lambda_receiver(&mut ctx, inter);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let found = all_member_extensions(&ctx, call_expr, "ping", ReceiverAccess::Call);
    assert_eq!(
        found,
        vec![ResolvedName::Member {
            owner: root,
            member_index: root_ping,
        }]
    );
}

#[test]
fn all_member_extensions_local_class_inherits_supertype_extension_properties() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         interface Props {\n\
             val String.sizeTag: Int get() = 1\n\
             fun String.fnTag(): Int = 2\n\
         }\n\
         fun host(s: String) {\n\
             class Local : Props {\n\
                 fun work() { s.sizeTag }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let props = resolve_class(d, "p", "Props");
    let size_tag_idx = member_index_named(d, props, "sizeTag");
    let fn_tag_idx = member_index_named(d, props, "fnTag");
    let host_loc = FunctionLoc::of_member(d, sf.file_id(d), ItemLoc::top_level(1), 0);
    let local_work = host_loc.child(
        d,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let ctx = context_for_loc(d, sf, local_work);
    let access_expr = find_expr(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));

    let prop_found = all_member_extensions(
        &ctx,
        access_expr,
        "sizeTag",
        ReceiverAccess::Property(KotlinApiUseSite::Read),
    );
    assert_eq!(prop_found.len(), 1);
    assert!(matches!(
        prop_found[0],
        ResolvedName::Member {
            owner,
            member_index,
        } | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } if owner == props && member_index == size_tag_idx
    ));

    let fn_found = all_member_extensions(&ctx, access_expr, "fnTag", ReceiverAccess::Call);
    assert_eq!(
        fn_found,
        vec![ResolvedName::Member {
            owner: props,
            member_index: fn_tag_idx,
        }]
    );
}

#[test]
fn all_member_extensions_property_write_use_site_filters_set_since_kotlin() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    set_kotlin_version(&mut db, KotlinVersion::V2_0);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Host {\n\
             var String.guarded: Int\n\
                 get() = 1\n\
                 @SinceKotlin(\"2.5\")\n\
                 set(v) {}\n\
             fun run(s: String) { s.guarded = 2 }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host = resolve_class(d, "p", "Host");
    let run_idx = member_index_named(d, host, "run");
    let ctx = context_for(d, sf, 0, run_idx);
    let access_expr = find_expr(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));

    let read_found = all_member_extensions(
        &ctx,
        access_expr,
        "guarded",
        ReceiverAccess::Property(KotlinApiUseSite::Read),
    );
    assert_eq!(read_found.len(), 1);

    let write_found = all_member_extensions(
        &ctx,
        access_expr,
        "guarded",
        ReceiverAccess::Property(KotlinApiUseSite::Write),
    );
    assert!(write_found.is_empty());
}

#[test]
fn all_member_extensions_interface_delegation_filters_replaced_superclass_method() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         interface Api {\n\
             fun String.ext(): Int\n\
         }\n\
         open class Base : Api {\n\
             override fun String.ext(): Int = 1\n\
         }\n\
         class Delegating(a: Api) : Base(), Api by a {\n\
             fun run(s: String) { s.ext() }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let api = resolve_class(d, "p", "Api");
    let delegating = resolve_class(d, "p", "Delegating");
    let api_ext = member_index_named(d, api, "ext");
    let run_idx = member_index_named(d, delegating, "run");
    let ctx = context_for(d, sf, 2, run_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let found = all_member_extensions(&ctx, call_expr, "ext", ReceiverAccess::Call);
    assert_eq!(
        found,
        vec![ResolvedName::Member {
            owner: api,
            member_index: api_ext,
        }]
    );
}
