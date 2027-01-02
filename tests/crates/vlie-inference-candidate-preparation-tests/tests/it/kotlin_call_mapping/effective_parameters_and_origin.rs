// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `candidate_is_java` and `effective_kotlin_parameters` (including
//! `kt_candidate_params`, `kt_parameters`, `kt_candidate_language`,
//! `merge_inherited_parameters`, and `is_subclass` across Kotlin top-level, member,
//! constructor, extension, local function, local/anonymous class, and Java override paths).

use vlie_hir_queries::{Expr, FunctionLoc, ItemLoc, local_class_type_id};
use vlie_inference_candidate_preparation::kotlin_call_mapping::{
    candidate_is_java, effective_kotlin_parameters,
};
use vlie_item_tree::{CONSTRUCTOR_NAME, Name, PackageName};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, PrimitiveType};

use super::{kotlin_db, kt_class_ty, mixed_db};
use crate::common;

#[test]
fn candidate_is_java_distinguishes_java_and_kotlin_members_extensions_and_other_names() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package j;\n\
           public class JHost {\n\
               public void ping(int x) {}\n\
           }\n"],
        &["package k\n\
           class KHost {\n\
               fun ping(x: Int) {}\n\
           }\n\
           fun top() {}\n\
           fun caller(x: Int) {}\n"],
    );
    let jhost = common::resolve_class(db.db(), "j", "JHost");
    let khost = common::resolve_class(db.db(), "k", "KHost");
    let j_ping = common::member_index_named(db.db(), jhost, "ping");
    let k_ping = common::member_index_named(db.db(), khost, "ping");
    let ctx = common::context_for(db.db(), kt_sfs[0], 2, 0);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .expect("expected parameter binding")
        .0;

    assert!(candidate_is_java(
        &ctx,
        &ResolvedName::Member {
            owner: jhost,
            member_index: j_ping,
        },
    ));
    assert!(candidate_is_java(
        &ctx,
        &ResolvedName::Extension {
            receiver: jhost,
            member_index: j_ping,
        },
    ));
    assert!(!candidate_is_java(
        &ctx,
        &ResolvedName::Member {
            owner: khost,
            member_index: k_ping,
        },
    ));
    assert!(!candidate_is_java(
        &ctx,
        &ResolvedName::Extension {
            receiver: khost,
            member_index: k_ping,
        },
    ));
    assert!(!candidate_is_java(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: kt_sfs[0].file_id(db.db()),
            item_index: 1,
        },
    ));
    assert!(!candidate_is_java(&ctx, &ResolvedName::Local(binding)));
    assert!(!candidate_is_java(
        &ctx,
        &ResolvedName::Captured {
            owner: FunctionLoc::of_member(
                db.db(),
                kt_sfs[0].file_id(db.db()),
                ItemLoc::top_level(2),
                0,
            ),
            binding,
        },
    ));
    assert!(!candidate_is_java(&ctx, &ResolvedName::Type(jhost)));
    assert!(!candidate_is_java(
        &ctx,
        &ResolvedName::Package(PackageName(Box::new([Name::new("j")]))),
    ));
    assert!(!candidate_is_java(&ctx, &ResolvedName::Error));
}

#[test]
fn effective_kotlin_parameters_reads_top_level_names_defaults_and_vararg() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun format(prefix: String = \"[\", vararg items: Int, suffix: String = \"]\"): String = \"\"\n\
         fun empty() {}\n\
         fun caller() {}\n",
    );
    let ctx = common::context_for(db.db(), sf, 2, 0);
    let file_id = sf.file_id(db.db());

    let (params, vararg_is_elem) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        },
    )
    .expect("expected Kotlin top-level parameters");
    assert!(vararg_is_elem);
    assert_eq!(params.len(), 3);
    assert_eq!(params[0].name.as_str(), "prefix");
    assert!(params[0].has_default);
    assert!(!params[0].is_vararg);
    assert_eq!(params[1].name.as_str(), "items");
    assert!(!params[1].has_default);
    assert!(params[1].is_vararg);
    assert_eq!(params[2].name.as_str(), "suffix");
    assert!(params[2].has_default);
    assert!(!params[2].is_vararg);

    let (empty_params, empty_is_elem) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 1,
        },
    )
    .expect("expected empty parameter list");
    assert!(empty_is_elem);
    assert!(empty_params.is_empty());

    // Out-of-bounds top-level item index yields None.
    assert!(
        effective_kotlin_parameters(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 42,
            },
        )
        .is_none()
    );
}

#[test]
fn effective_kotlin_parameters_reads_class_method_constructor_and_extension() {
    let (db, sf) = kotlin_db(
        "package k\n\
         class Config(val host: String, val port: Int = 8080) {\n\
             fun connect(timeout: Long = 1000L, vararg tags: String) {}\n\
             fun String.tagged(label: String = \"k\"): String = this\n\
         }\n\
         fun caller() {}\n",
    );
    let config = common::resolve_class(db.db(), "k", "Config");
    let ctx = common::context_for(db.db(), sf, 1, 0);

    let ctor_idx = common::member_index_named(db.db(), config, CONSTRUCTOR_NAME);
    let (ctor_params, ctor_is_elem) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: config,
            member_index: ctor_idx,
        },
    )
    .expect("expected constructor parameters");
    assert!(ctor_is_elem);
    assert_eq!(ctor_params.len(), 2);
    assert_eq!(ctor_params[0].name.as_str(), "host");
    assert!(!ctor_params[0].has_default);
    assert_eq!(ctor_params[1].name.as_str(), "port");
    assert!(ctor_params[1].has_default);

    let conn_idx = common::member_index_named(db.db(), config, "connect");
    let (conn_params, conn_is_elem) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: config,
            member_index: conn_idx,
        },
    )
    .expect("expected method parameters");
    assert!(conn_is_elem);
    assert_eq!(conn_params.len(), 2);
    assert!(conn_params[0].has_default);
    assert!(conn_params[1].is_vararg);

    let ext_idx = common::member_index_named(db.db(), config, "tagged");
    let (ext_params, ext_is_elem) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Extension {
            receiver: config,
            member_index: ext_idx,
        },
    )
    .expect("expected extension parameters");
    assert!(ext_is_elem);
    assert_eq!(ext_params.len(), 1);
    assert_eq!(ext_params[0].name.as_str(), "label");
    assert!(ext_params[0].has_default);
}

#[test]
fn effective_kotlin_parameters_reads_local_function_with_vararg_is_element_true_and_skips_val() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun caller() {\n\
             fun localOp(first: Int, second: String = \"x\", vararg rest: Int) {}\n\
             val fnVal: (Int) -> Int = { it }\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let local_binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name.as_str() == "localOp")
        .expect("expected localOp binding")
        .0;
    let val_binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name.as_str() == "fnVal")
        .expect("expected fnVal binding")
        .0;

    let kt_int = ctx.value_type(PrimitiveType::Int);
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let kt_int_arr = kt_class_ty(db.db(), "kotlin", "IntArray", Nullability::NotNull);
    let kt_unit = ctx.unit_type();

    // Without binding type recorded, local function metadata isn't ready yet -> None.
    assert!(effective_kotlin_parameters(&ctx, &ResolvedName::Local(local_binding)).is_none());

    // Record local function's function type -> returns params with `vararg_is_element == true`
    // because `Candidate::function_value` and `local_candidate` unwrap one array layer.
    let local_fn_ty = common::fn_ty(db.db(), None, &[kt_int, kt_str, kt_int_arr], kt_unit, false);
    ctx.binding_types
        .insert(local_binding, InferTy::Resolved(local_fn_ty));
    let (params, vararg_is_elem) =
        effective_kotlin_parameters(&ctx, &ResolvedName::Local(local_binding))
            .expect("expected local function parameters");
    assert!(vararg_is_elem);
    assert_eq!(params.len(), 3);
    assert_eq!(params[0].name.as_str(), "first");
    assert!(!params[0].has_default);
    assert!(!params[0].is_vararg);
    assert_eq!(params[1].name.as_str(), "second");
    assert!(params[1].has_default);
    assert!(!params[1].is_vararg);
    assert_eq!(params[2].name.as_str(), "rest");
    assert!(!params[2].has_default);
    assert!(params[2].is_vararg);

    // A plain `val` of function type is NOT a local function declaration -> returns None.
    let val_fn_ty = common::fn_ty(db.db(), None, &[kt_int], kt_int, false);
    ctx.binding_types
        .insert(val_binding, InferTy::Resolved(val_fn_ty));
    assert!(effective_kotlin_parameters(&ctx, &ResolvedName::Local(val_binding)).is_none());
}

#[test]
fn effective_kotlin_parameters_reads_local_and_anonymous_kotlin_class_members() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun caller() {\n\
             class LocalBox(val tag: String = \"t\") {\n\
                 fun work(count: Int = 3, vararg extras: String) {}\n\
             }\n\
             val anon = object {\n\
                 fun run(flag: Boolean = true) {}\n\
             }\n\
         }\n",
    );
    let ctx = common::context_for(db.db(), sf, 0, 0);

    let local_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0)
        .expect("expected LocalBox TypeId");
    let local_members = vlie_hir_queries::local_or_anon_members(db.db(), local_tid)
        .expect("expected LocalBox members");
    let work_idx = local_members
        .iter()
        .position(
            |m| matches!(m, vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == "work"),
        )
        .expect("expected work method") as u32;
    let (work_params, work_is_elem) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: local_tid,
            member_index: work_idx,
        },
    )
    .expect("expected LocalBox.work params");
    assert!(work_is_elem);
    assert_eq!(work_params.len(), 2);
    assert_eq!(work_params[0].name.as_str(), "count");
    assert!(work_params[0].has_default);
    assert_eq!(work_params[1].name.as_str(), "extras");
    assert!(work_params[1].is_vararg);

    let anon_expr = common::find_expr(&ctx, |e| matches!(e, Expr::NewAnonymous { .. }));
    let Expr::NewAnonymous {
        anonymous_type_id: anon_tid,
        ..
    } = ctx.bwsm.body.exprs[anon_expr]
    else {
        unreachable!();
    };
    let anon_members = vlie_hir_queries::local_or_anon_members(db.db(), anon_tid)
        .expect("expected anonymous object members");
    let run_idx = anon_members
        .iter()
        .position(
            |m| matches!(m, vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == "run"),
        )
        .expect("expected run method") as u32;
    let (run_params, run_is_elem) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: anon_tid,
            member_index: run_idx,
        },
    )
    .expect("expected anon.run params");
    assert!(run_is_elem);
    assert_eq!(run_params.len(), 1);
    assert_eq!(run_params[0].name.as_str(), "flag");
    assert!(run_params[0].has_default);
}

#[test]
fn effective_kotlin_parameters_inherits_defaults_through_kotlin_override_hierarchy() {
    let (db, sf) = kotlin_db(
        "package k\n\
         open class Grand {\n\
             open fun send(host: String, port: Int = 80, tls: Boolean = false) {}\n\
             open fun send(port: Int) {}\n\
         }\n\
         open class Parent : Grand() {\n\
             override fun send(host: String, port: Int, tls: Boolean) {}\n\
         }\n\
         class Child : Parent() {\n\
             override fun send(host: String, port: Int, tls: Boolean) {}\n\
             override fun send(port: Int) {}\n\
         }\n\
         fun caller() {}\n",
    );
    let child = common::resolve_class(db.db(), "k", "Child");
    let ctx = common::context_for(db.db(), sf, 3, 0);
    let send_indices = common::member_indices_named(db.db(), child, "send");
    assert_eq!(send_indices.len(), 2);

    // 3-param override inherits defaults on `port` and `tls`, not on `host`.
    let (p3, is_elem3) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: child,
            member_index: send_indices[0],
        },
    )
    .expect("expected 3-param override");
    assert!(is_elem3);
    assert_eq!(p3.len(), 3);
    assert!(!p3[0].has_default);
    assert!(p3[1].has_default);
    assert!(p3[2].has_default);

    // 1-param override does NOT inherit defaults from the 3-param overload.
    let (p1, _) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: child,
            member_index: send_indices[1],
        },
    )
    .expect("expected 1-param override");
    assert_eq!(p1.len(), 1);
    assert!(!p1[0].has_default);
}

#[test]
fn effective_kotlin_parameters_does_not_inherit_defaults_from_same_arity_different_type_overload() {
    let (db, sf) = kotlin_db(
        "package k\n\
         open class Base {\n\
             open fun handle(text: String = \"def\") {}\n\
             open fun handle(code: Int) {}\n\
         }\n\
         class Sub : Base() {\n\
             override fun handle(code: Int) {}\n\
         }\n\
         fun caller() {}\n",
    );
    let sub = common::resolve_class(db.db(), "k", "Sub");
    let ctx = common::context_for(db.db(), sf, 2, 0);
    let idx = common::member_index_named(db.db(), sub, "handle");
    let (params, _) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: sub,
            member_index: idx,
        },
    )
    .expect("expected Sub.handle params");
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].name.as_str(), "code");
    assert!(!params[0].has_default);
}

#[test]
fn effective_kotlin_parameters_java_override_of_kotlin_interface_inherits_names_and_defaults() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class JavaImpl implements KService {\n\
               @Override public void greet(String a, int b) {}\n\
               @Override public void plain(String x) {}\n\
               public void javaOnly(String z) {}\n\
           }\n"],
        &["package m\n\
           interface KService {\n\
               fun greet(name: String = \"world\", times: Int = 1)\n\
               fun plain(label: String)\n\
           }\n\
           fun caller() {}\n"],
    );
    let jimpl = common::resolve_class(db.db(), "m", "JavaImpl");
    let ctx = common::context_for(db.db(), kt_sfs[0], 1, 0);

    // Java override of Kotlin method with defaults inherits both Kotlin names AND defaults.
    let greet_idx = common::member_index_named(db.db(), jimpl, "greet");
    let (greet_params, greet_is_elem) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: jimpl,
            member_index: greet_idx,
        },
    )
    .expect("expected inherited Kotlin params on JavaImpl.greet");
    assert!(!greet_is_elem);
    assert_eq!(greet_params.len(), 2);
    assert_eq!(greet_params[0].name.as_str(), "name");
    assert!(greet_params[0].has_default);
    assert_eq!(greet_params[1].name.as_str(), "times");
    assert!(greet_params[1].has_default);

    // Java override of Kotlin method without defaults still inherits Kotlin parameter names.
    let plain_idx = common::member_index_named(db.db(), jimpl, "plain");
    let (plain_params, plain_is_elem) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: jimpl,
            member_index: plain_idx,
        },
    )
    .expect("expected inherited Kotlin param name on JavaImpl.plain");
    assert!(!plain_is_elem);
    assert_eq!(plain_params.len(), 1);
    assert_eq!(plain_params[0].name.as_str(), "label");
    assert!(!plain_params[0].has_default);

    // Plain Java method overriding no Kotlin declaration returns None.
    let java_only_idx = common::member_index_named(db.db(), jimpl, "javaOnly");
    assert!(
        effective_kotlin_parameters(
            &ctx,
            &ResolvedName::Member {
                owner: jimpl,
                member_index: java_only_idx,
            },
        )
        .is_none()
    );
}

#[test]
fn effective_kotlin_parameters_java_override_clears_conflicting_names_from_unrelated_interfaces() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class DualConflict implements KLeft, KRight {\n\
               @Override public void op(String p0, int p1) {}\n\
           }\n\
           public class DualAgree implements KLeft, KSame {\n\
               @Override public void op(String p0, int p1) {}\n\
           }\n"],
        &["package m\n\
           interface KLeft { fun op(alpha: String = \"a\", shared: Int) }\n\
           interface KRight { fun op(beta: String, shared: Int) }\n\
           interface KSame { fun op(alpha: String, shared: Int) }\n\
           fun caller() {}\n"],
    );
    let conflict = common::resolve_class(db.db(), "m", "DualConflict");
    let agree = common::resolve_class(db.db(), "m", "DualAgree");
    let ctx = common::context_for(db.db(), kt_sfs[0], 3, 0);

    // Conflicting first param (`alpha` vs `beta`) is cleared to "", agreeing second (`shared`) kept!
    let conflict_idx = common::member_index_named(db.db(), conflict, "op");
    let (c_params, _) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: conflict,
            member_index: conflict_idx,
        },
    )
    .expect("expected DualConflict.op params");
    assert_eq!(c_params.len(), 2);
    assert!(c_params[0].name.is_empty());
    assert!(c_params[0].has_default);
    assert_eq!(c_params[1].name.as_str(), "shared");
    assert!(!c_params[1].has_default);

    // Agreeing interfaces preserve both parameter names.
    let agree_idx = common::member_index_named(db.db(), agree, "op");
    let (a_params, _) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: agree,
            member_index: agree_idx,
        },
    )
    .expect("expected DualAgree.op params");
    assert_eq!(a_params[0].name.as_str(), "alpha");
    assert_eq!(a_params[1].name.as_str(), "shared");
}

#[test]
fn effective_kotlin_parameters_java_override_prefers_subinterface_name_over_base_interface() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class SubImpl implements KSub {\n\
               @Override public void put(String x) {}\n\
           }\n"],
        &["package m\n\
           interface KBase { fun put(oldName: String) }\n\
           interface KSub : KBase { override fun put(newName: String) }\n\
           fun caller() {}\n"],
    );
    let sub_impl = common::resolve_class(db.db(), "m", "SubImpl");
    let ctx = common::context_for(db.db(), kt_sfs[0], 2, 0);
    let put_idx = common::member_index_named(db.db(), sub_impl, "put");
    let (params, _) = effective_kotlin_parameters(
        &ctx,
        &ResolvedName::Member {
            owner: sub_impl,
            member_index: put_idx,
        },
    )
    .expect("expected SubImpl.put params");
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].name.as_str(), "newName");
}

#[test]
fn effective_kotlin_parameters_returns_none_for_java_constructor_field_and_non_callable() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class Plain {\n\
               public int count;\n\
               public Plain(int x) {}\n\
           }\n"],
        &["package m\n\
           fun caller() {}\n"],
    );
    let plain = common::resolve_class(db.db(), "m", "Plain");
    let ctx = common::context_for(db.db(), kt_sfs[0], 0, 0);
    let field_idx = common::member_index_named(db.db(), plain, "count");
    let ctor_idx = common::member_index_named(db.db(), plain, CONSTRUCTOR_NAME);

    assert!(
        effective_kotlin_parameters(
            &ctx,
            &ResolvedName::Member {
                owner: plain,
                member_index: field_idx,
            },
        )
        .is_none()
    );
    assert!(
        effective_kotlin_parameters(
            &ctx,
            &ResolvedName::Member {
                owner: plain,
                member_index: ctor_idx,
            },
        )
        .is_none()
    );
    assert!(effective_kotlin_parameters(&ctx, &ResolvedName::Type(plain)).is_none());
    assert!(
        effective_kotlin_parameters(
            &ctx,
            &ResolvedName::Package(PackageName(Box::new([Name::new("m")]))),
        )
        .is_none()
    );
    assert!(effective_kotlin_parameters(&ctx, &ResolvedName::Error).is_none());
}

#[test]
fn effective_kotlin_parameters_prefers_sub_interface_name_regardless_of_supertype_order() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class BaseFirst implements KBase, KSub {\n\
               @Override public void run(String x) {}\n\
           }\n\
           public class SubFirst implements KSub, KBase {\n\
               @Override public void run(String x) {}\n\
           }\n"],
        &["package m\n\
           interface KBase { fun run(baseName: String) }\n\
           interface KSub : KBase { override fun run(subName: String) }\n\
           fun caller() {}\n"],
    );
    let base_first = common::resolve_class(db.db(), "m", "BaseFirst");
    let sub_first = common::resolve_class(db.db(), "m", "SubFirst");
    let ctx = common::context_for(db.db(), kt_sfs[0], 2, 0);

    for cls in [base_first, sub_first] {
        let idx = common::member_index_named(db.db(), cls, "run");
        let (params, _) = effective_kotlin_parameters(
            &ctx,
            &ResolvedName::Member {
                owner: cls,
                member_index: idx,
            },
        )
        .expect("expected inherited Kotlin param name");
        assert_eq!(params.len(), 1);
        assert_eq!(params[0].name.as_str(), "subName");
    }
}

#[test]
fn effective_kotlin_parameters_clears_conflicting_names_across_unrelated_maximal_interfaces() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class TwoUnrelated implements KA, KB {\n\
               @Override public void run(String x, int y) {}\n\
           }\n\
           public class ThreeOrderOne implements KBaseA, KUnrelatedB, KSubA {\n\
               @Override public void run(String x, int y) {}\n\
           }\n\
           public class ThreeOrderTwo implements KSubA, KUnrelatedB, KBaseA {\n\
               @Override public void run(String x, int y) {}\n\
           }\n"],
        &["package m\n\
           interface KA { fun run(left: String, shared: Int) }\n\
           interface KB { fun run(right: String, shared: Int) }\n\
           interface KBaseA { fun run(baseA: String, shared: Int) }\n\
           interface KSubA : KBaseA { override fun run(subA: String, shared: Int) }\n\
           interface KUnrelatedB { fun run(otherB: String, shared: Int) }\n\
           fun caller() {}\n"],
    );
    let two = common::resolve_class(db.db(), "m", "TwoUnrelated");
    let three_one = common::resolve_class(db.db(), "m", "ThreeOrderOne");
    let three_two = common::resolve_class(db.db(), "m", "ThreeOrderTwo");
    let ctx = common::context_for(db.db(), kt_sfs[0], 5, 0);

    // In all three classes, two unrelated maximal Kotlin interfaces disagree on param 0
    // (`left` vs `right`, or `subA` vs `otherB`) and agree on param 1 (`shared`),
    // regardless of supertype declaration order!
    for cls in [two, three_one, three_two] {
        let idx = common::member_index_named(db.db(), cls, "run");
        let (params, _) = effective_kotlin_parameters(
            &ctx,
            &ResolvedName::Member {
                owner: cls,
                member_index: idx,
            },
        )
        .expect("expected inherited Kotlin params");
        assert_eq!(params.len(), 2);
        assert!(
            params[0].name.is_empty(),
            "expected conflicting param 0 cleared"
        );
        assert_eq!(params[1].name.as_str(), "shared");
    }
}
