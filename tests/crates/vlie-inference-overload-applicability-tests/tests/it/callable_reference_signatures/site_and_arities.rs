// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`ReferenceSiteOps`] construction, arity queries, raw-type checks,
//! second-search helpers, [`reference_site`], and [`method_ref_owner`].

use std::borrow::Cow;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_hir_queries::{Expr, ExprId, MemberId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{ChangedSignatures, NewOverload, ReferenceSite};
use vlie_inference_overload_applicability::callable_reference_signatures::{
    MemberArity, ReferenceSiteOps, method_ref_owner, reference_site,
};
use vlie_inference_receiver_lookup::callback_signatures::MethodRefOwner;
use vlie_salsa::{SourceFile, TestDb, TypeId};
use vlie_type_model::{CaptureSite, InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, applied_ty, context_for, find_all_exprs_sorted, find_expr,
    member_index_named, prim_ty, resolve_class,
};

fn setup_java(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(src);
    db.seal_workspace();
    (db, sf)
}

fn find_ref<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    find_expr(
        ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name.as_str() == name),
    )
}

fn bind_recv<'db>(ctx: &mut InferenceContext<'db>, mref: ExprId<'db>, recv_ty: Type<'db>) {
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mref]
    {
        ctx.in_progress.record_expr(r, InferTy::Resolved(recv_ty));
    }
}

fn mark_type<'db>(
    ctx: &mut InferenceContext<'db>,
    mref: ExprId<'db>,
    tid: TypeId<'db>,
    ty: Type<'db>,
) {
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mref]
    {
        ctx.in_progress.record_expr(r, InferTy::Resolved(ty));
        ctx.in_progress.record_type_name(r, tid);
    }
}

fn bare<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> Type<'db> {
    applied_ty(db, tid, &[], Nullability::NotNull)
}

fn cap_of<'db>(db: &'db dyn vlie_salsa::Db, owner: TypeId<'db>, upper: Type<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Captured {
            owner,
            index: 0,
            upper,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    )
}

#[test]
fn compute_returns_none_for_non_method_ref_and_array_and_primitive() {
    let (db, sf) = setup_java(
        "package p; class Host { void run(int x) {\n\
         int a = 42; Object b = int[]::new; Object c = String[]::new; Object d = x::toString;\n\
         } }",
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 3);
    assert!(ReferenceSite::compute(&ctx, lit, None).is_none());
    assert!(reference_site(&ctx, lit).is_none());
    assert!(method_ref_owner(&ctx, lit).is_none());
    assert!(ReferenceSite::compute(&ctx, refs[0], None).is_none());
    assert!(ReferenceSite::compute(&ctx, refs[1], None).is_none());
    assert!(matches!(
        method_ref_owner(&ctx, refs[0]),
        Some(MethodRefOwner::Array)
    ));
    assert!(matches!(
        method_ref_owner(&ctx, refs[1]),
        Some(MethodRefOwner::Array)
    ));
    assert!(
        ReferenceSite::compute(&ctx, refs[2], Some(prim_ty(db.db(), PrimitiveType::Int))).is_none()
    );
}

#[test]
fn compute_returns_none_when_receiver_unresolved_and_uses_explicit_override() {
    let (db, sf) =
        setup_java("package p; class Host { void run(String s) { Object r = s::length; } }");
    let ctx = context_for(db.db(), sf, 0, 0);
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let str_ty = bare(db.db(), str_tid);
    let mref = find_ref(&ctx, "length");
    assert!(ReferenceSite::compute(&ctx, mref, None).is_none());
    assert!(reference_site(&ctx, mref).is_none());
    assert!(method_ref_owner(&ctx, mref).is_none());
    let site = ReferenceSite::compute(&ctx, mref, Some(str_ty)).expect("site");
    assert!(site.bound);
    assert_eq!(site.tid, str_tid);
    assert_eq!(site.qualifier(), str_ty);
    assert_eq!(site.name.as_str(), "length");
    assert!(site.is_exact());
}

#[test]
fn compute_unbound_type_qualifier_and_parameterized_qualifier() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> { public T get() { return null; } }\n\
         class Host { void run() { Object a = String::length; Object b = Box<String>::get; } }",
    );
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid);
    let len_ref = find_ref(&ctx, "length");
    let get_ref = find_ref(&ctx, "get");
    mark_type(&mut ctx, len_ref, str_tid, str_ty);
    let len_site = ReferenceSite::compute(&ctx, len_ref, None).expect("len site");
    assert!(!len_site.bound);
    assert_eq!(len_site.tid, str_tid);
    assert_eq!(len_site.qualifier(), str_ty);
    assert_eq!(len_site.self_ty, str_ty);
    assert!(len_site.is_exact());
    let len_idx = member_index_named(db.db(), str_tid, "length");
    assert_eq!(
        len_site.member_of_arity(0, Some(false)),
        Some((str_tid, len_idx))
    );
    assert_eq!(len_site.member_of_arity(0, Some(true)), None);
    let get_site = ReferenceSite::compute(&ctx, get_ref, None).expect("get site");
    assert!(!get_site.bound);
    assert_eq!(get_site.tid, box_tid);
    assert!(get_site.is_exact());
    match get_site.qualifier().kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, box_tid);
            assert_eq!(args.len(), 1);
            assert!(matches!(
                args[0],
                TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
            ));
        }
        other => panic!("expected Box<String>, got {other:?}"),
    }
}

#[test]
fn compute_type_param_qualifier_substitutes_self_ty_into_exact_receiver() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Base { public int score() { return 1; } }\n\
         class Host { <T extends Base> void run() { Object r = T::score; } }",
    );
    let base_tid = resolve_class(db.db(), "p", "Base");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let mref = find_ref(&ctx, "score");
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert!(!site.bound);
    assert_eq!(site.tid, base_tid);
    assert!(matches!(
        site.self_ty.kind(db.db()),
        TypeKind::TypeParam { index: 0, .. }
    ));
    assert!(
        matches!(site.qualifier().kind(db.db()), TypeKind::Applied { base, .. } if *base == base_tid)
    );
    assert_ne!(site.self_ty, site.qualifier());
    let params = site
        .exact
        .as_ref()
        .expect("exact")
        .params
        .as_ref()
        .expect("params");
    assert_eq!(params.receiver, Some(site.self_ty));
    assert!(params.params.is_empty());
}

#[test]
fn compute_intersection_type_param_collects_methods_across_bounds() {
    let (db, sf) = setup_java(
        "package p;\n\
         interface Left { void act(int x); }\n\
         interface Right { void act(String s); }\n\
         class Host { <T extends Left & Right> void run() { Object r = T::act; } }",
    );
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ctx = context_for(db.db(), sf, 2, member_index_named(db.db(), host_tid, "run"));
    let mref = find_ref(&ctx, "act");
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert!(!site.bound);
    assert_eq!(site.arities.len(), 2);
    assert!(!site.is_exact());
    assert!(matches!(
        site.qualifier().kind(db.db()),
        TypeKind::Intersection(_)
    ));
    assert!(site.has_arity(1, Some(false)));
    assert!(!site.has_arity(0, Some(false)));
}

#[test]
fn considers_excludes_inaccessible_when_accessible_exists() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java(
        "package a; public class Target {\n\
         public void op(int x) {} private void op(int x, int y) {}\n\
         }",
    );
    let (sf, _) = db.add_java(
        "package b; import a.Target; public class Caller {\n\
         void run(Target t) { Object r = t::op; }\n\
         }",
    );
    db.seal_workspace();
    let target_tid = resolve_class(db.db(), "a", "Target");
    let caller_tid = resolve_class(db.db(), "b", "Caller");
    let mut ctx = context_for(
        db.db(),
        sf,
        0,
        member_index_named(db.db(), caller_tid, "run"),
    );
    let mref = find_ref(&ctx, "op");
    bind_recv(&mut ctx, mref, bare(db.db(), target_tid));
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert!(site.any_accessible);
    assert_eq!(site.arities.len(), 2);
    let pub_m = site.arities.iter().find(|a| a.arity == 1).expect("pub");
    let priv_m = site.arities.iter().find(|a| a.arity == 2).expect("priv");
    assert!(pub_m.accessible);
    assert!(!priv_m.accessible);
    assert!(site.considers(pub_m));
    assert!(!site.considers(priv_m));
    assert!(site.has_arity(1, Some(false)));
    assert!(!site.has_arity(2, Some(false)));
    assert_eq!(site.member_of_arity(1, Some(false)), Some(pub_m.member));
    assert_eq!(site.member_of_arity(2, Some(false)), None);
    assert!(site.is_exact());
}

#[test]
fn considers_retains_all_inaccessible_candidates_when_none_accessible() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java(
        "package a; public class Secret {\n\
         private void hide(int x) {} private void hide(String s, int y) {}\n\
         }",
    );
    let (sf, _) = db.add_java(
        "package b; import a.Secret; public class Caller {\n\
         void run(Secret s) { Object r = s::hide; }\n\
         }",
    );
    db.seal_workspace();
    let secret_tid = resolve_class(db.db(), "a", "Secret");
    let caller_tid = resolve_class(db.db(), "b", "Caller");
    let mut ctx = context_for(
        db.db(),
        sf,
        0,
        member_index_named(db.db(), caller_tid, "run"),
    );
    let mref = find_ref(&ctx, "hide");
    bind_recv(&mut ctx, mref, bare(db.db(), secret_tid));
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert!(!site.any_accessible);
    assert_eq!(site.arities.len(), 2);
    for m in &site.arities {
        assert!(!m.accessible);
        assert!(site.considers(m));
    }
    assert!(site.has_arity(1, Some(false)));
    assert!(site.has_arity(2, Some(false)));
    assert!(site.member_of_arity(1, Some(false)).is_some());
    assert!(site.member_of_arity(2, Some(false)).is_some());
    assert!(!site.is_exact());
}

#[test]
fn member_of_arity_filters_by_declared_arity_and_static_flag() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Dual {\n\
             public static int calc(int a) { return a; }\n\
             public int calc(int a, int b) { return a + b; }\n\
             public void calc() {}\n\
         }\n\
         class Host { void run() { Object r = Dual::calc; } }",
    );
    let dual_tid = resolve_class(db.db(), "p", "Dual");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let mref = find_ref(&ctx, "calc");
    mark_type(&mut ctx, mref, dual_tid, bare(db.db(), dual_tid));
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert!(site.member_of_arity(1, Some(true)).is_some());
    assert_eq!(site.member_of_arity(1, Some(false)), None);
    assert!(site.member_of_arity(1, None).is_some());
    assert!(site.member_of_arity(2, Some(false)).is_some());
    assert_eq!(site.member_of_arity(2, Some(true)), None);
    assert!(site.member_of_arity(0, Some(false)).is_some());
    assert_eq!(site.member_of_arity(0, Some(true)), None);
    assert_eq!(site.member_of_arity(3, None), None);
}

#[test]
fn member_of_arity_for_constructor_matches_regardless_of_require_static() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Item { public Item() {} public Item(String s) {} }\n\
         class Host { void run() { Object r = Item::new; } }",
    );
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let mref = find_ref(&ctx, "new");
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert!(site.arities.iter().all(|m| m.is_static.is_none()));
    assert!(site.member_of_arity(0, None).is_some());
    assert!(site.member_of_arity(0, Some(true)).is_some());
    assert!(site.member_of_arity(0, Some(false)).is_some());
    assert!(site.member_of_arity(1, None).is_some());
    assert_eq!(site.member_of_arity(2, None), None);
}

#[test]
fn has_arity_and_any_variable_arity_for_fixed_varargs_and_default_ctor() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Var {\n\
             public void log(String fmt, int... args) {}\n\
             public static void tag(String... tags) {}\n\
         }\n\
         class Plain { int x; }\n\
         class Host { void run() {\n\
             Object a = Var::log; Object b = Var::tag; Object c = Plain::new;\n\
         } }",
    );
    let var_tid = resolve_class(db.db(), "p", "Var");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 2, member_index_named(db.db(), host_tid, "run"));
    let var_ty = bare(db.db(), var_tid);
    let log_ref = find_ref(&ctx, "log");
    let tag_ref = find_ref(&ctx, "tag");
    let new_ref = find_ref(&ctx, "new");
    mark_type(&mut ctx, log_ref, var_tid, var_ty);
    mark_type(&mut ctx, tag_ref, var_tid, var_ty);
    let log_site = ReferenceSite::compute(&ctx, log_ref, None).expect("log");
    assert!(!log_site.has_arity(0, Some(false)));
    assert!(log_site.has_arity(1, Some(false)));
    assert!(log_site.has_arity(2, Some(false)));
    assert!(log_site.has_arity(6, Some(false)));
    assert!(!log_site.has_arity(1, Some(true)));
    assert!(log_site.any_variable_arity());
    let tag_site = ReferenceSite::compute(&ctx, tag_ref, None).expect("tag");
    assert!(tag_site.has_arity(0, Some(true)));
    assert!(tag_site.has_arity(4, Some(true)));
    assert!(!tag_site.has_arity(0, Some(false)));
    assert!(tag_site.any_variable_arity());
    let ctor_site = ReferenceSite::compute(&ctx, new_ref, None).expect("ctor");
    assert!(ctor_site.candidates.is_empty());
    assert!(ctor_site.has_arity(0, None));
    assert!(ctor_site.has_arity(0, Some(false)));
    assert!(!ctor_site.has_arity(1, None));
    assert!(!ctor_site.any_variable_arity());
    assert!(ctor_site.is_exact());
}

#[test]
fn any_variable_arity_ignores_inaccessible_varargs_when_accessible_fixed_exists() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java(
        "package a; public class Mixed {\n\
         public void send(String s) {} private void send(String... ss) {}\n\
         }",
    );
    let (sf, _) = db.add_java(
        "package b; import a.Mixed; public class Caller {\n\
         void run(Mixed m) { Object r = m::send; }\n\
         }",
    );
    db.seal_workspace();
    let mixed_tid = resolve_class(db.db(), "a", "Mixed");
    let caller_tid = resolve_class(db.db(), "b", "Caller");
    let mut ctx = context_for(
        db.db(),
        sf,
        0,
        member_index_named(db.db(), caller_tid, "run"),
    );
    let mref = find_ref(&ctx, "send");
    bind_recv(&mut ctx, mref, bare(db.db(), mixed_tid));
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert!(site.any_accessible);
    assert!(!site.any_variable_arity());
    assert!(site.has_arity(1, Some(false)));
    assert!(!site.has_arity(3, Some(false)));
}

#[test]
fn searches_raw_type_distinguishes_raw_parameterized_bound_and_static() {
    let (db, sf) = setup_java(
        "package p;\n\
         import java.util.List;\n\
         class Box<T> {\n\
             public T get() { return null; }\n\
             public static void touch(Box b) {}\n\
         }\n\
         class Host { void run(Box raw) {\n\
             Object a = List::size; Object b = Box<String>::get;\n\
             Object c = raw::get; Object d = Box::touch;\n\
         } }",
    );
    let col_tid = resolve_class(db.db(), "java.util", "Collection");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let size_idx = member_index_named(db.db(), col_tid, "size");
    let get_idx = member_index_named(db.db(), box_tid, "get");
    let touch_idx = member_index_named(db.db(), box_tid, "touch");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let raw_list = bare(db.db(), list_tid);
    let raw_box = bare(db.db(), box_tid);
    let str_ty = bare(db.db(), str_tid);
    let param_list = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 4);
    mark_type(&mut ctx, refs[0], list_tid, raw_list);
    bind_recv(&mut ctx, refs[2], raw_box);
    mark_type(&mut ctx, refs[3], box_tid, raw_box);
    let list_site = ReferenceSite::compute(&ctx, refs[0], None).expect("list");
    let param_site = ReferenceSite::compute(&ctx, refs[1], None).expect("param");
    let bound_site = ReferenceSite::compute(&ctx, refs[2], None).expect("bound");
    let static_site = ReferenceSite::compute(&ctx, refs[3], None).expect("static");
    assert!(list_site.searches_raw_type(&ctx, Some((list_tid, size_idx)), &[raw_list]));
    assert!(!list_site.searches_raw_type(&ctx, Some((list_tid, size_idx)), &[param_list]));
    assert!(!list_site.searches_raw_type(&ctx, Some((list_tid, size_idx)), &[]));
    assert!(!list_site.searches_raw_type(&ctx, None, &[raw_list]));
    assert!(!param_site.searches_raw_type(&ctx, Some((box_tid, get_idx)), &[raw_box]));
    assert!(!bound_site.searches_raw_type(&ctx, Some((box_tid, get_idx)), &[raw_box]));
    assert!(!static_site.searches_raw_type(&ctx, Some((box_tid, touch_idx)), &[raw_box]));
}

#[test]
fn second_search_runs_checks_subtypes_captures_intersections_type_params_and_primitives() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Base { public void ping() {} }\n\
         class Sub extends Base {}\n\
         class Other {}\n\
         class Host { <T extends Base, U> void run() {\n\
             Object a = Base::ping; Object b = Object::toString;\n\
         } }",
    );
    let base_tid = resolve_class(db.db(), "p", "Base");
    let sub_tid = resolve_class(db.db(), "p", "Sub");
    let other_tid = resolve_class(db.db(), "p", "Other");
    let obj_tid = resolve_class(db.db(), "java.lang", "Object");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let run_idx = member_index_named(db.db(), host_tid, "run");
    let mut ctx = context_for(db.db(), sf, 3, run_idx);
    let base_ty = bare(db.db(), base_tid);
    let sub_ty = bare(db.db(), sub_tid);
    let other_ty = bare(db.db(), other_tid);
    let obj_ty = bare(db.db(), obj_tid);
    let ping_ref = find_ref(&ctx, "ping");
    let to_str_ref = find_ref(&ctx, "toString");
    mark_type(&mut ctx, ping_ref, base_tid, base_ty);
    mark_type(&mut ctx, to_str_ref, obj_tid, obj_ty);
    let base_site = ReferenceSite::compute(&ctx, ping_ref, None).expect("base");
    let obj_site = ReferenceSite::compute(&ctx, to_str_ref, None).expect("obj");
    let m_owner =
        vlie_hir_queries::method_type_param_owner(db.db(), sf.file_id(db.db()), host_tid, run_idx)
            .expect("owner");
    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: m_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: m_owner,
            index: 1,
        },
        Nullability::NotNull,
    );
    let inter_ok = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([other_ty, sub_ty])),
        Nullability::NotNull,
    );
    assert!(base_site.second_search_runs(&ctx, base_ty));
    assert!(base_site.second_search_runs(&ctx, sub_ty));
    assert!(base_site.second_search_runs(&ctx, t_ty));
    assert!(base_site.second_search_runs(&ctx, cap_of(db.db(), base_tid, sub_ty)));
    assert!(base_site.second_search_runs(&ctx, inter_ok));
    assert!(!base_site.second_search_runs(&ctx, other_ty));
    assert!(!base_site.second_search_runs(&ctx, u_ty));
    assert!(!base_site.second_search_runs(&ctx, prim_ty(db.db(), PrimitiveType::Int)));
    assert!(obj_site.second_search_runs(&ctx, u_ty));
}

#[test]
fn second_search_type_returns_qualifier_when_not_raw_and_lifts_when_raw() {
    let (db, sf) = setup_java(
        "package p;\n\
         import java.util.ArrayList; import java.util.List;\n\
         class Host { <T extends List<String>> void run() {\n\
             Object a = List<String>::size; Object b = List::size;\n\
         } }",
    );
    let host_tid = resolve_class(db.db(), "p", "Host");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let arr_tid = resolve_class(db.db(), "java.util", "ArrayList");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let cs_tid = resolve_class(db.db(), "java.lang", "CharSequence");
    let run_idx = member_index_named(db.db(), host_tid, "run");
    let mut ctx = context_for(db.db(), sf, 0, run_idx);
    let raw_list = bare(db.db(), list_tid);
    let raw_arr = bare(db.db(), arr_tid);
    let str_ty = bare(db.db(), str_tid);
    let int_ty = bare(db.db(), int_tid);
    let cs_ty = bare(db.db(), cs_tid);
    let list_int = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let arr_str = applied_ty(
        db.db(),
        arr_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);
    mark_type(&mut ctx, refs[1], list_tid, raw_list);
    let param_site = ReferenceSite::compute(&ctx, refs[0], None).expect("param");
    let raw_site = ReferenceSite::compute(&ctx, refs[1], None).expect("raw");
    assert_eq!(
        param_site.second_search_type(&ctx, list_int),
        param_site.qualifier()
    );
    assert_eq!(raw_site.second_search_type(&ctx, list_int), list_int);
    assert_eq!(raw_site.second_search_type(&ctx, raw_list), raw_list);
    let from_sub = raw_site.second_search_type(&ctx, arr_str);
    match from_sub.kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, list_tid);
            assert_eq!(args.len(), 1);
            assert!(matches!(
                args[0],
                TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
            ));
        }
        other => panic!("expected List<String>, got {other:?}"),
    }
    assert_eq!(
        raw_site.second_search_type(&ctx, cap_of(db.db(), list_tid, arr_str)),
        from_sub
    );
    let inter = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([cs_ty, list_int])),
        Nullability::NotNull,
    );
    assert_eq!(raw_site.second_search_type(&ctx, inter), list_int);
    let m_owner =
        vlie_hir_queries::method_type_param_owner(db.db(), sf.file_id(db.db()), host_tid, run_idx)
            .expect("owner");
    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: m_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert!(matches!(
        raw_site.second_search_type(&ctx, t_ty).kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == list_tid && args.len() == 1
    ));
    assert!(matches!(
        raw_site.second_search_type(&ctx, raw_arr).kind(db.db()),
        TypeKind::Applied { base, .. } if *base == list_tid
    ));
    assert_eq!(raw_site.second_search_type(&ctx, cs_ty), raw_list);
}

#[test]
fn reference_site_returns_cached_borrowed_site_before_recomputing() {
    let (db, sf) =
        setup_java("package p; class Host { void run(String s) { Object r = s::length; } }");
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let mref = find_ref(&ctx, "length");
    bind_recv(&mut ctx, mref, bare(db.db(), str_tid));
    let owned = reference_site(&ctx, mref).expect("computed");
    assert!(matches!(owned, Cow::Owned(_)));
    ctx.reference_sites.insert(mref, owned.into_owned());
    let borrowed = reference_site(&ctx, mref).expect("cached");
    assert!(matches!(borrowed, Cow::Borrowed(_)));
    assert_eq!(borrowed.tid, str_tid);
    assert!(borrowed.bound);
}

#[test]
fn method_ref_owner_classifies_array_unbound_bound_constructor_and_missing() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Item { public Item() {} }\n\
         class Host { void run(String s) {\n\
             Object a = int[]::new; Object b = String::length;\n\
             Object c = s::length; Object d = Item::new; Object e = String::;\n\
         } }",
    );
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let item_tid = resolve_class(db.db(), "p", "Item");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid);
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 5);
    mark_type(&mut ctx, refs[1], str_tid, str_ty);
    bind_recv(&mut ctx, refs[2], str_ty);
    assert!(matches!(
        method_ref_owner(&ctx, refs[0]),
        Some(MethodRefOwner::Array)
    ));
    let Some(MethodRefOwner::Type { tid, bound, name }) = method_ref_owner(&ctx, refs[1]) else {
        panic!("expected unbound String::length");
    };
    assert_eq!((tid, bound, name.as_str()), (str_tid, false, "length"));
    let Some(MethodRefOwner::Type { tid, bound, name }) = method_ref_owner(&ctx, refs[2]) else {
        panic!("expected bound s::length");
    };
    assert_eq!((tid, bound, name.as_str()), (str_tid, true, "length"));
    let Some(MethodRefOwner::Type { tid, bound, name }) = method_ref_owner(&ctx, refs[3]) else {
        panic!("expected Item::new");
    };
    assert_eq!((tid, bound, name.as_str()), (item_tid, false, "new"));
    assert!(method_ref_owner(&ctx, refs[4]).is_none());
}

#[test]
fn compute_applies_changed_signatures_followed_overloads_and_constructors() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Api { public Api(int x) {} public void send(int a) {} }\n\
         class Host { void run(Api api) { Object a = api::send; Object b = Api::new; } }",
    );
    let api_tid = resolve_class(db.db(), "p", "Api");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ctor_idx = member_index_named(db.db(), api_tid, "<init>");
    let send_idx = member_index_named(db.db(), api_tid, "send");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let send_ref = find_ref(&ctx, "send");
    let new_ref = find_ref(&ctx, "new");
    bind_recv(&mut ctx, send_ref, bare(db.db(), api_tid));
    let before = ReferenceSite::compute(&ctx, send_ref, None).expect("before");
    assert!(before.has_arity(1, Some(false)));
    assert!(!before.has_arity(2, Some(false)));
    assert!(before.is_exact());
    let mut followed = FxHashSet::default();
    followed.insert(MemberId::new(api_tid, send_idx));
    ctx.changed_signatures = Some(Arc::new(ChangedSignatures {
        methods: FxHashMap::default(),
        bodies: FxHashMap::default(),
        overloads: vec![
            NewOverload {
                member: MemberId::new(api_tid, send_idx),
                name: Some(SmolStr::new("send")),
                renamed_from: None,
                parameters: vec![int_ty, int_ty],
                variadic: false,
                inherited: true,
                access_changes: false,
            },
            NewOverload {
                member: MemberId::new(api_tid, ctor_idx),
                name: None,
                renamed_from: None,
                parameters: vec![int_ty, int_ty],
                variadic: false,
                inherited: false,
                access_changes: false,
            },
        ],
        followed,
    }));
    let after_send = ReferenceSite::compute(&ctx, send_ref, None).expect("after send");
    assert!(!after_send.has_arity(1, Some(false)));
    assert!(after_send.has_arity(2, Some(false)));
    assert_eq!(after_send.arities.len(), 1);
    assert_eq!(after_send.arities[0].arity, 2);
    let after_ctor = ReferenceSite::compute(&ctx, new_ref, None).expect("after ctor");
    assert!(after_ctor.has_arity(1, None));
    assert!(after_ctor.has_arity(2, None));
    assert!(!after_ctor.is_exact());
}

#[test]
fn compute_applies_changed_signatures_rename_varargs_and_widened_access() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java(
        "package a; public class Service {\n\
         private void oldName(int a) {} public void newName(int a, int b) {}\n\
         }",
    );
    let (sf, _) = db.add_java(
        "package b; import a.Service; public class Client {\n\
         void run(Service s) { Object r = s::oldName; }\n\
         }",
    );
    db.seal_workspace();
    let svc_tid = resolve_class(db.db(), "a", "Service");
    let cli_tid = resolve_class(db.db(), "b", "Client");
    let old_idx = member_index_named(db.db(), svc_tid, "oldName");
    let mut ctx = context_for(db.db(), sf, 0, member_index_named(db.db(), cli_tid, "run"));
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let mref = find_ref(&ctx, "oldName");
    bind_recv(&mut ctx, mref, bare(db.db(), svc_tid));
    let mut followed = FxHashSet::default();
    followed.insert(MemberId::new(svc_tid, old_idx));
    ctx.changed_signatures = Some(Arc::new(ChangedSignatures {
        methods: FxHashMap::default(),
        bodies: FxHashMap::default(),
        overloads: vec![NewOverload {
            member: MemberId::new(svc_tid, old_idx),
            name: Some(SmolStr::new("newName")),
            renamed_from: Some(SmolStr::new("oldName")),
            parameters: vec![int_ty, int_ty, int_ty],
            variadic: true,
            inherited: true,
            access_changes: true,
        }],
        followed,
    }));
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert!(site.any_accessible);
    assert!(site.has_arity(2, Some(false)));
    assert!(site.has_arity(3, Some(false)));
    assert!(site.has_arity(5, Some(false)));
    assert!(site.any_variable_arity());
}

#[test]
fn compute_deduplicates_overridden_superclass_and_excludes_super_private() {
    let (db, sf) = setup_java(
        "package p;\n\
         interface Top { int value(); }\n\
         class Mid implements Top { public int value() { return 1; } private int hidden() { return 0; } }\n\
         class Leaf extends Mid { public int value() { return 2; } }\n\
         class Host { void run(Leaf leaf) { Object a = leaf::value; Object b = leaf::hidden; } }",
    );
    let leaf_tid = resolve_class(db.db(), "p", "Leaf");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 3, member_index_named(db.db(), host_tid, "run"));
    let leaf_ty = bare(db.db(), leaf_tid);
    let val_ref = find_ref(&ctx, "value");
    let hid_ref = find_ref(&ctx, "hidden");
    bind_recv(&mut ctx, val_ref, leaf_ty);
    bind_recv(&mut ctx, hid_ref, leaf_ty);
    let val_site = ReferenceSite::compute(&ctx, val_ref, None).expect("val");
    assert_eq!(val_site.arities.len(), 1);
    assert_eq!(val_site.arities[0].member.0, leaf_tid);
    assert!(val_site.is_exact());
    let hid_site = ReferenceSite::compute(&ctx, hid_ref, None).expect("hid");
    assert!(hid_site.candidates.is_empty());
    assert!(!hid_site.is_exact());
}

#[test]
fn compute_inherited_chain_non_inherited_ctor_and_member_arity_copy() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Root { public void deep(int x) {} }\n\
         class Mid extends Root { public Mid(int a, int b) {} public Mid() {} }\n\
         class Leaf extends Mid { public Leaf(String s) {} }\n\
         class Host { void run(Leaf l) { Object a = l::deep; Object b = Leaf::new; } }",
    );
    let root_tid = resolve_class(db.db(), "p", "Root");
    let leaf_tid = resolve_class(db.db(), "p", "Leaf");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let deep_idx = member_index_named(db.db(), root_tid, "deep");
    let mut ctx = context_for(db.db(), sf, 3, member_index_named(db.db(), host_tid, "run"));
    let deep_ref = find_ref(&ctx, "deep");
    let ctor_ref = find_ref(&ctx, "new");
    bind_recv(&mut ctx, deep_ref, bare(db.db(), leaf_tid));
    let deep_site = ReferenceSite::compute(&ctx, deep_ref, None).expect("deep");
    assert_eq!(deep_site.arities.len(), 1);
    assert_eq!(
        deep_site.member_of_arity(1, Some(false)),
        Some((root_tid, deep_idx))
    );
    assert!(deep_site.is_exact());
    let ctor_site = ReferenceSite::compute(&ctx, ctor_ref, None).expect("ctor");
    assert_eq!(ctor_site.tid, leaf_tid);
    assert_eq!(ctor_site.arities.len(), 1);
    assert!(
        ctor_site.has_arity(1, None)
            && !ctor_site.has_arity(0, None)
            && !ctor_site.has_arity(2, None)
    );
    assert!(ctor_site.is_exact());
    let arity = MemberArity {
        member: (root_tid, deep_idx),
        arity: 1,
        varargs: false,
        is_static: Some(false),
        accessible: true,
    };
    let copy = arity;
    assert_eq!(
        (
            copy.member,
            copy.arity,
            copy.varargs,
            copy.is_static,
            copy.accessible
        ),
        ((root_tid, deep_idx), 1, false, Some(false), true)
    );
}

#[test]
fn compute_bound_captured_wildcard_and_raw_subclass_search() {
    let (db, sf) = setup_java(
        "package p; import java.util.ArrayList; import java.util.List;\n\
         class Base { public int rank() { return 0; } } class Box<T> {}\n\
         class RawSub extends ArrayList {} class StrSub extends ArrayList<String> {}\n\
         class Host { void run(Base b) { Object a = b::rank; Object c = List::size; } }",
    );
    let (base_tid, box_tid) = (
        resolve_class(db.db(), "p", "Base"),
        resolve_class(db.db(), "p", "Box"),
    );
    let (list_tid, raw_sub_tid, str_sub_tid) = (
        resolve_class(db.db(), "java.util", "List"),
        resolve_class(db.db(), "p", "RawSub"),
        resolve_class(db.db(), "p", "StrSub"),
    );
    let col_tid = resolve_class(db.db(), "java.util", "Collection");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let size_idx = member_index_named(db.db(), col_tid, "size");
    let mut ctx = context_for(db.db(), sf, 4, member_index_named(db.db(), host_tid, "run"));
    let (rank_ref, size_ref) = (find_ref(&ctx, "rank"), find_ref(&ctx, "size"));
    let cap = cap_of(db.db(), box_tid, bare(db.db(), base_tid));
    let cap_site = ReferenceSite::compute(&ctx, rank_ref, Some(cap)).expect("cap");
    assert!(
        cap_site.bound
            && cap_site.tid == base_tid
            && cap_site.self_ty == cap
            && cap_site.is_exact()
    );
    mark_type(&mut ctx, size_ref, list_tid, bare(db.db(), list_tid));
    let list_site = ReferenceSite::compute(&ctx, size_ref, None).expect("list");
    assert!(list_site.searches_raw_type(
        &ctx,
        Some((list_tid, size_idx)),
        &[bare(db.db(), raw_sub_tid)]
    ));
    assert!(!list_site.searches_raw_type(
        &ctx,
        Some((list_tid, size_idx)),
        &[bare(db.db(), str_sub_tid)]
    ));
}
