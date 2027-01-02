// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`ReferenceSiteOps::declaration`], [`exact_method_ref_function_type`],
//! [`method_ref_admits_arity`], and [`method_ref_is_exact`].

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_hir_queries::{Expr, ExprId, MemberId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{ChangedSignatures, Declaration, NewOverload, ReferenceSite};
use vlie_inference_overload_applicability::callable_reference_signatures::{
    ReferenceSiteOps, exact_method_ref_function_type, method_ref_admits_arity, method_ref_is_exact,
};
use vlie_salsa::{SourceFile, TestDb, TypeId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, applied_ty, array_ty, context_for, find_all_exprs_sorted, find_expr,
    member_index_named, member_indices_named, prim_ty, resolve_class, unit_ty,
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

#[test]
fn declaration_bound_reference_selects_overload_rejects_mismatch_and_detects_ambiguity() {
    let (db, sf) = setup_java(
        "package p;\n\
         class A {}\n\
         class B extends A {}\n\
         class Ops {\n\
             public int handle(int x) { return x; }\n\
             public String handle(String s) { return s; }\n\
             public void pick(A x, B y) {}\n\
             public void pick(B x, A y) {}\n\
         }\n\
         class Host { void run(Ops ops) { Object a = ops::handle; Object b = ops::pick; } }",
    );
    let a_tid = resolve_class(db.db(), "p", "A");
    let b_tid = resolve_class(db.db(), "p", "B");
    let ops_tid = resolve_class(db.db(), "p", "Ops");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let handle_ids = member_indices_named(db.db(), ops_tid, "handle");
    let mut ctx = context_for(db.db(), sf, 3, member_index_named(db.db(), host_tid, "run"));
    let ops_ty = bare(db.db(), ops_tid);
    let a_ty = bare(db.db(), a_tid);
    let b_ty = bare(db.db(), b_tid);
    let str_ty = bare(db.db(), str_tid);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let bool_ty = prim_ty(db.db(), PrimitiveType::Boolean);
    let h_ref = find_ref(&ctx, "handle");
    let p_ref = find_ref(&ctx, "pick");
    bind_recv(&mut ctx, h_ref, ops_ty);
    bind_recv(&mut ctx, p_ref, ops_ty);
    let h_site = ReferenceSite::compute(&ctx, h_ref, None).expect("handle");
    assert_eq!(
        h_site.declaration(&ctx, &[int_ty]).found(),
        Some((ops_tid, handle_ids[0]))
    );
    assert_eq!(
        h_site.declaration(&ctx, &[str_ty]).found(),
        Some((ops_tid, handle_ids[1]))
    );
    assert!(matches!(
        h_site.declaration(&ctx, &[bool_ty]),
        Declaration::Missing
    ));
    assert!(matches!(
        h_site.declaration(&ctx, &[]),
        Declaration::Missing
    ));
    let p_site = ReferenceSite::compute(&ctx, p_ref, None).expect("pick");
    assert!(matches!(
        p_site.declaration(&ctx, &[b_ty, b_ty]),
        Declaration::Ambiguous
    ));
    assert!(p_site.declaration(&ctx, &[a_ty, b_ty]).found().is_some());
    assert!(p_site.declaration(&ctx, &[b_ty, a_ty]).found().is_some());
}

#[test]
fn declaration_constructor_reference_selects_overload_missing_and_ambiguous() {
    let (db, sf) = setup_java(
        "package p;\n\
         class A {}\n\
         class B extends A {}\n\
         class Pair { public Pair(int x) {} public Pair(A x, B y) {} public Pair(B x, A y) {} }\n\
         class Host { void run() { Object r = Pair::new; } }",
    );
    let a_tid = resolve_class(db.db(), "p", "A");
    let b_tid = resolve_class(db.db(), "p", "B");
    let pair_tid = resolve_class(db.db(), "p", "Pair");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ctors = member_indices_named(db.db(), pair_tid, "<init>");
    assert_eq!(ctors.len(), 3);
    let ctx = context_for(db.db(), sf, 3, member_index_named(db.db(), host_tid, "run"));
    let a_ty = bare(db.db(), a_tid);
    let b_ty = bare(db.db(), b_tid);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let site = ReferenceSite::compute(&ctx, find_ref(&ctx, "new"), None).expect("site");
    assert_eq!(
        site.declaration(&ctx, &[int_ty]).found(),
        Some((pair_tid, ctors[0]))
    );
    assert_eq!(
        site.declaration(&ctx, &[a_ty, b_ty]).found(),
        Some((pair_tid, ctors[1]))
    );
    assert!(matches!(
        site.declaration(&ctx, &[b_ty, b_ty]),
        Declaration::Ambiguous
    ));
    assert!(matches!(site.declaration(&ctx, &[]), Declaration::Missing));
}

#[test]
fn declaration_unbound_selects_static_or_instance_and_detects_static_instance_conflict() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Util {\n\
             public static int parse(String s) { return 0; }\n\
             public int measure(int x) { return x; }\n\
             public static void hit(Util u) {}\n\
             public void hit() {}\n\
             public void take(Util u) {}\n\
         }\n\
         class Host { void run() {\n\
             Object a = Util::parse; Object b = Util::measure;\n\
             Object c = Util::hit; Object d = Util::take;\n\
         } }",
    );
    let util_tid = resolve_class(db.db(), "p", "Util");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let parse_idx = member_index_named(db.db(), util_tid, "parse");
    let measure_idx = member_index_named(db.db(), util_tid, "measure");
    let take_idx = member_index_named(db.db(), util_tid, "take");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let util_ty = bare(db.db(), util_tid);
    let str_ty = bare(db.db(), str_tid);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    for &r in &refs {
        mark_type(&mut ctx, r, util_tid, util_ty);
    }
    let parse_site = ReferenceSite::compute(&ctx, refs[0], None).expect("parse");
    let measure_site = ReferenceSite::compute(&ctx, refs[1], None).expect("measure");
    let hit_site = ReferenceSite::compute(&ctx, refs[2], None).expect("hit");
    let take_site = ReferenceSite::compute(&ctx, refs[3], None).expect("take");
    assert_eq!(
        parse_site.declaration(&ctx, &[str_ty]).found(),
        Some((util_tid, parse_idx))
    );
    assert!(matches!(
        parse_site.declaration(&ctx, &[util_ty, str_ty]),
        Declaration::Missing
    ));
    assert_eq!(
        measure_site.declaration(&ctx, &[util_ty, int_ty]).found(),
        Some((util_tid, measure_idx))
    );
    assert!(matches!(
        measure_site.declaration(&ctx, &[int_ty]),
        Declaration::Missing
    ));
    let hit_decl = hit_site.declaration(&ctx, &[util_ty]);
    assert!(matches!(hit_decl, Declaration::Ambiguous));
    assert_eq!(hit_decl.found(), None);
    assert!(matches!(
        take_site.declaration(&ctx, &[util_ty]),
        Declaration::Missing
    ));
    assert_eq!(
        take_site.declaration(&ctx, &[util_ty, util_ty]).found(),
        Some((util_tid, take_idx))
    );
}

#[test]
fn declaration_unbound_first_search_ambiguous_fallback_and_static_tie() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Base {}\n\
         class Sub extends Base {\n\
             public void mix(Base a, Sub b) {}\n\
             public void mix(Sub a, Base b) {}\n\
             public void mix(Sub only) {}\n\
             public static void tie(Base a, Sub b) {}\n\
             public static void tie(Sub a, Base b) {}\n\
             public void tie(Sub only) {}\n\
         }\n\
         class Host { void run() { Object a = Sub::mix; Object b = Sub::tie; } }",
    );
    let sub_tid = resolve_class(db.db(), "p", "Sub");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mix_ids = member_indices_named(db.db(), sub_tid, "mix");
    let mut ctx = context_for(db.db(), sf, 2, member_index_named(db.db(), host_tid, "run"));
    let sub_ty = bare(db.db(), sub_tid);
    let mix_ref = find_ref(&ctx, "mix");
    let tie_ref = find_ref(&ctx, "tie");
    mark_type(&mut ctx, mix_ref, sub_tid, sub_ty);
    mark_type(&mut ctx, tie_ref, sub_tid, sub_ty);
    let mix_site = ReferenceSite::compute(&ctx, mix_ref, None).expect("mix");
    let tie_site = ReferenceSite::compute(&ctx, tie_ref, None).expect("tie");
    assert_eq!(
        mix_site.declaration(&ctx, &[sub_ty, sub_ty]).found(),
        Some((sub_tid, mix_ids[2]))
    );
    assert!(matches!(
        tie_site.declaration(&ctx, &[sub_ty, sub_ty]),
        Declaration::Ambiguous
    ));
}

#[test]
fn declaration_unbound_second_search_ambiguous_prefers_unique_static_when_no_instance() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Base {}\n\
         class Sub extends Base {\n\
             public static void mix(Sub a, Sub b, Sub c) {}\n\
             public static void mix(Base a, Sub b) {}\n\
             public static void mix(Sub a, Base b) {}\n\
         }\n\
         class Host { void run() { Object r = Sub::mix; } }",
    );
    let sub_tid = resolve_class(db.db(), "p", "Sub");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mix_ids = member_indices_named(db.db(), sub_tid, "mix");
    let mut ctx = context_for(db.db(), sf, 2, member_index_named(db.db(), host_tid, "run"));
    let sub_ty = bare(db.db(), sub_tid);
    let mref = find_ref(&ctx, "mix");
    mark_type(&mut ctx, mref, sub_tid, sub_ty);
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert_eq!(
        site.declaration(&ctx, &[sub_ty, sub_ty, sub_ty]).found(),
        Some((sub_tid, mix_ids[0]))
    );
}

#[test]
fn declaration_unbound_raw_qualifier_uses_first_param_type_args_in_second_search() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> { public void accept(T value) {} }\n\
         class Host { void run() { Object r = Box::accept; } }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let accept_idx = member_index_named(db.db(), box_tid, "accept");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let raw_box = bare(db.db(), box_tid);
    let str_ty = bare(db.db(), str_tid);
    let int_ty = bare(db.db(), int_tid);
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let mref = find_ref(&ctx, "accept");
    mark_type(&mut ctx, mref, box_tid, raw_box);
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert_eq!(
        site.declaration(&ctx, &[box_str, str_ty]).found(),
        Some((box_tid, accept_idx))
    );
    assert!(matches!(
        site.declaration(&ctx, &[box_str, int_ty]),
        Declaration::Missing
    ));
}

#[test]
fn declaration_unbound_empty_params_and_inaccessible_exclusion() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java(
        "package a; public class Gate {\n\
         public static Gate zero() { return null; }\n\
         public static Gate one(int x) { return null; }\n\
         public void call(Object o) {}\n\
         private void call(String s) {}\n\
         }",
    );
    let (sf, _) = db.add_java(
        "package b; import a.Gate; public class Caller { void run(Gate g) {\n\
         Object a = Gate::zero; Object b = Gate::one; Object c = g::call;\n\
         } }",
    );
    db.seal_workspace();
    let gate_tid = resolve_class(db.db(), "a", "Gate");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let caller_tid = resolve_class(db.db(), "b", "Caller");
    let zero_idx = member_index_named(db.db(), gate_tid, "zero");
    let call_ids = member_indices_named(db.db(), gate_tid, "call");
    let mut ctx = context_for(
        db.db(),
        sf,
        0,
        member_index_named(db.db(), caller_tid, "run"),
    );
    let gate_ty = bare(db.db(), gate_tid);
    let str_ty = bare(db.db(), str_tid);
    let zero_ref = find_ref(&ctx, "zero");
    let one_ref = find_ref(&ctx, "one");
    let call_ref = find_ref(&ctx, "call");
    mark_type(&mut ctx, zero_ref, gate_tid, gate_ty);
    mark_type(&mut ctx, one_ref, gate_tid, gate_ty);
    bind_recv(&mut ctx, call_ref, gate_ty);
    let zero_site = ReferenceSite::compute(&ctx, zero_ref, None).expect("zero");
    let one_site = ReferenceSite::compute(&ctx, one_ref, None).expect("one");
    let call_site = ReferenceSite::compute(&ctx, call_ref, None).expect("call");
    assert_eq!(
        zero_site.declaration(&ctx, &[]).found(),
        Some((gate_tid, zero_idx))
    );
    assert!(matches!(
        one_site.declaration(&ctx, &[]),
        Declaration::Missing
    ));
    assert_eq!(
        call_site.declaration(&ctx, &[str_ty]).found(),
        Some((gate_tid, call_ids[0]))
    );
}

#[test]
fn exact_method_ref_function_type_for_array_constructors() {
    let (db, sf) = setup_java(
        "package p; class Host { <T> void run() {\n\
         Object a = int[]::new; Object b = String[]::new; Object c = T[]::new;\n\
         } }",
    );
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let ctx = context_for(db.db(), sf, 0, member_index_named(db.db(), host_tid, "run"));
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 3);
    let f0 = exact_method_ref_function_type(&ctx, refs[0]).expect("int[]::new");
    let TypeKind::Function {
        receiver,
        params,
        ret,
        suspend,
    } = f0.kind(db.db())
    else {
        panic!("expected Function");
    };
    assert!(receiver.is_none() && !suspend);
    assert_eq!(params.as_ref(), &[int_ty]);
    assert_eq!(*ret, array_ty(db.db(), int_ty));
    let f1 = exact_method_ref_function_type(&ctx, refs[1]).expect("String[]::new");
    let TypeKind::Function { params, ret, .. } = f1.kind(db.db()) else {
        panic!("expected Function");
    };
    assert_eq!(params.as_ref(), &[int_ty]);
    assert!(matches!(
        ret.kind(db.db()),
        TypeKind::Array(elem) if matches!(elem.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    ));
    let f2 = exact_method_ref_function_type(&ctx, refs[2]).expect("T[]::new");
    let TypeKind::Function { params, ret, .. } = f2.kind(db.db()) else {
        panic!("expected Function");
    };
    assert_eq!(params.as_ref(), &[int_ty]);
    assert!(matches!(ret.kind(db.db()), TypeKind::Array(_)));
}

#[test]
fn exact_method_ref_function_type_for_bound_unbound_static_and_raw() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> { public T get() { return null; } public void set(T v) {} public static int add(int a, int b) { return a + b; } }\n\
         class MathUtil { public static long twice(int x) { return x * 2L; } }\n\
         class Host { void run(String s, Box<String> b) {\n\
             Object r1 = s::length; Object r2 = String::length; Object r3 = Box<String>::get;\n\
             Object r4 = b::set; Object r5 = Box::add; Object r6 = MathUtil::twice;\n\
         } }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let math_tid = resolve_class(db.db(), "p", "MathUtil");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 2, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid);
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 6);
    bind_recv(&mut ctx, refs[0], str_ty);
    mark_type(&mut ctx, refs[1], str_tid, str_ty);
    bind_recv(&mut ctx, refs[3], box_str);
    mark_type(&mut ctx, refs[4], box_tid, bare(db.db(), box_tid));
    mark_type(&mut ctx, refs[5], math_tid, bare(db.db(), math_tid));
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[0])
        .expect("r1")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert!(params.is_empty() && *ret == int_ty);
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[1])
        .expect("r2")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert_eq!(params.len(), 1);
    assert!(matches!(params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
    assert_eq!(*ret, int_ty);
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[2])
        .expect("r3")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert_eq!(params.len(), 1);
    assert!(
        matches!(params[0].kind(db.db()), TypeKind::Applied { base, args, .. } if *base == box_tid && args.len() == 1)
    );
    assert!(
        matches!(ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid),
        "expected String, got {:?}",
        ret.kind(db.db())
    );
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[3])
        .expect("r4")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert_eq!(params.len(), 1);
    assert!(matches!(params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
    assert_eq!(*ret, unit_ty(db.db()));
    assert!(exact_method_ref_function_type(&ctx, refs[4]).is_none());
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[5])
        .expect("r6")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert_eq!(params.as_ref(), &[int_ty]);
    assert_eq!(*ret, prim_ty(db.db(), PrimitiveType::Long));
}

#[test]
fn exact_method_ref_function_type_for_constructors_get_class_and_interface_default() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Plain {}\n\
         class Wrap<T> { public Wrap(T item) {} }\n\
         interface Named { default String label() { return \"\"; } }\n\
         class Impl implements Named {}\n\
         class Host { void run() {\n\
             Object a = Plain::new; Object b = Wrap<String>::new; Object c = Wrap::new;\n\
             Object d = String::getClass; Object e = Impl::label;\n\
         } }",
    );
    let plain_tid = resolve_class(db.db(), "p", "Plain");
    let wrap_tid = resolve_class(db.db(), "p", "Wrap");
    let impl_tid = resolve_class(db.db(), "p", "Impl");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let cls_tid = resolve_class(db.db(), "java.lang", "Class");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 4, member_index_named(db.db(), host_tid, "run"));
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 5);
    mark_type(&mut ctx, refs[3], str_tid, bare(db.db(), str_tid));
    mark_type(&mut ctx, refs[4], impl_tid, bare(db.db(), impl_tid));
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[0])
        .expect("Plain::new")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert!(params.is_empty());
    assert!(matches!(ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == plain_tid));
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[1])
        .expect("Wrap<String>::new")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert_eq!(params.len(), 1);
    assert!(matches!(params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
    assert!(
        matches!(ret.kind(db.db()), TypeKind::Applied { base, args, .. } if *base == wrap_tid && args.len() == 1)
    );
    assert!(exact_method_ref_function_type(&ctx, refs[2]).is_none());
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[3])
        .expect("getClass")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert_eq!(params.len(), 1);
    match ret.kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, cls_tid);
            assert!(matches!(
                args[0],
                TypeArg::Covariant(b) if matches!(b.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
            ));
        }
        other => panic!("expected Class<? extends String>, got {other:?}"),
    }
    assert!(method_ref_is_exact(&ctx, refs[4]));
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[4])
        .expect("Impl::label")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert_eq!(params.len(), 1);
    assert!(matches!(params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == impl_tid));
    assert!(
        matches!(ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid),
        "expected String, got {:?}",
        ret.kind(db.db())
    );
}

#[test]
fn method_ref_is_exact_covers_abstract_interface_record_overloaded_varargs_and_generics() {
    let (db, sf) = setup_java(
        "package p;\n\
         interface Face {}\n\
         abstract class Abs { public Abs() {} }\n\
         record Point(int x, int y) {}\n\
         class Over {\n\
             public void m(int a) {} public void m(String s) {}\n\
             public void v(int... xs) {} public void single(int a) {}\n\
         }\n\
         class Gen { public <T> Gen(T x) {} public <T> T id(T x) { return x; } }\n\
         class Host { void run(Over o, Gen g) {\n\
             Object r0 = Face::new; Object r1 = Abs::new; Object r2 = Point::new;\n\
             Object r3 = o::m; Object r4 = o::v; Object r5 = o::single;\n\
             Object r6 = int[]::new; Object r7 = g::id; Object r8 = g::<String>id;\n\
             Object r9 = Gen::new; Object r10 = Gen::<String>new;\n\
         } }",
    );
    let over_tid = resolve_class(db.db(), "p", "Over");
    let gen_tid = resolve_class(db.db(), "p", "Gen");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 5, member_index_named(db.db(), host_tid, "run"));
    let over_ty = bare(db.db(), over_tid);
    let gen_ty = bare(db.db(), gen_tid);
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 11);
    bind_recv(&mut ctx, refs[3], over_ty);
    bind_recv(&mut ctx, refs[4], over_ty);
    bind_recv(&mut ctx, refs[5], over_ty);
    bind_recv(&mut ctx, refs[7], gen_ty);
    bind_recv(&mut ctx, refs[8], gen_ty);
    let expected_exact = [
        false, false, false, false, false, true, true, false, true, false, true,
    ];
    for (idx, &want) in expected_exact.iter().enumerate() {
        assert_eq!(
            method_ref_is_exact(&ctx, refs[idx]),
            want,
            "mismatch at refs[{idx}]"
        );
    }
    assert!(exact_method_ref_function_type(&ctx, refs[5]).is_some());
    assert!(exact_method_ref_function_type(&ctx, refs[6]).is_some());
    for &i in &[0, 1, 2, 3, 4, 7, 8, 9, 10] {
        assert!(
            exact_method_ref_function_type(&ctx, refs[i]).is_none(),
            "expected None at refs[{i}]"
        );
    }
}

#[test]
fn method_ref_admits_arity_for_array_interface_missing_bound_and_unbound() {
    let (db, sf) = setup_java(
        "package p;\n\
         interface Maker {}\n\
         class Holder {\n\
             public static void statOnly(int x) {}\n\
             public void instOne(int x) {}\n\
             public static void go(int a) {}\n\
             public void go(int a, int b) {}\n\
         }\n\
         class Host { void run(Holder h) {\n\
             Object r0 = int[]::new; Object r1 = Maker::new; Object r2 = String::nope;\n\
             Object r3 = h::statOnly; Object r4 = h::instOne; Object r5 = Holder::go;\n\
         } }",
    );
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let holder_tid = resolve_class(db.db(), "p", "Holder");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 2, member_index_named(db.db(), host_tid, "run"));
    let holder_ty = bare(db.db(), holder_tid);
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 6);
    mark_type(&mut ctx, refs[2], str_tid, bare(db.db(), str_tid));
    bind_recv(&mut ctx, refs[3], holder_ty);
    bind_recv(&mut ctx, refs[4], holder_ty);
    mark_type(&mut ctx, refs[5], holder_tid, holder_ty);
    assert_eq!(method_ref_admits_arity(&ctx, refs[0], 0), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[0], 1), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[0], 2), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[1], 0), None);
    assert_eq!(method_ref_admits_arity(&ctx, refs[2], 0), None);
    assert_eq!(method_ref_admits_arity(&ctx, refs[3], 1), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[4], 0), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[4], 1), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[4], 2), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[5], 0), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[5], 1), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[5], 2), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[5], 3), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[5], 4), Some(false));
}

#[test]
fn method_ref_admits_arity_for_constructors_and_varargs_methods() {
    let (db, sf) = setup_java(
        "package p;\n\
         class DefaultOnly {}\n\
         class Explicit { public Explicit(int a, int b) {} }\n\
         class VarCtor { public VarCtor(String head, int... rest) {} }\n\
         class Logger { public void fmt(String p, Object... args) {} }\n\
         class Host { void run(Logger log) {\n\
             Object r0 = DefaultOnly::new; Object r1 = Explicit::new; Object r2 = VarCtor::new;\n\
             Object r3 = log::fmt; Object r4 = Logger::fmt;\n\
         } }",
    );
    let log_tid = resolve_class(db.db(), "p", "Logger");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 4, member_index_named(db.db(), host_tid, "run"));
    let log_ty = bare(db.db(), log_tid);
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 5);
    bind_recv(&mut ctx, refs[3], log_ty);
    mark_type(&mut ctx, refs[4], log_tid, log_ty);
    assert_eq!(method_ref_admits_arity(&ctx, refs[0], 0), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[0], 1), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[1], 1), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[1], 2), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[2], 0), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[2], 1), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[2], 5), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[3], 0), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[3], 1), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[3], 4), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[4], 1), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[4], 2), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[4], 5), Some(true));
}

#[test]
fn method_ref_is_exact_and_admits_arity_under_changed_signatures() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Service { public void invoke(int a) {} }\n\
         class Host { void run(Service svc) { Object r = svc::invoke; } }",
    );
    let svc_tid = resolve_class(db.db(), "p", "Service");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let inv_idx = member_index_named(db.db(), svc_tid, "invoke");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let mref = find_ref(&ctx, "invoke");
    bind_recv(&mut ctx, mref, bare(db.db(), svc_tid));
    assert!(method_ref_is_exact(&ctx, mref));
    assert_eq!(method_ref_admits_arity(&ctx, mref, 1), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, mref, 2), Some(false));
    ctx.changed_signatures = Some(Arc::new(ChangedSignatures {
        methods: FxHashMap::default(),
        bodies: FxHashMap::default(),
        overloads: vec![NewOverload {
            member: MemberId::new(svc_tid, inv_idx),
            name: Some(SmolStr::new("invoke")),
            renamed_from: None,
            parameters: vec![int_ty, int_ty],
            variadic: false,
            inherited: true,
            access_changes: false,
        }],
        followed: FxHashSet::default(),
    }));
    assert!(!method_ref_is_exact(&ctx, mref));
    assert_eq!(method_ref_admits_arity(&ctx, mref, 1), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, mref, 2), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, mref, 3), Some(false));
}

#[test]
fn exact_method_ref_on_wildcard_bound_receiver_handles_captured_param_and_return() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> { public void put(T item) {} public int tag() { return 0; } public T peek() { return null; } }\n\
         class Host { void run(Box<?> b) {\n\
             Object r0 = b::put; Object r1 = b::tag; Object r2 = b::peek;\n\
         } }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let wild_box = applied_ty(db.db(), box_tid, &[TypeArg::Star], Nullability::NotNull);
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 3);
    for &r in &refs {
        bind_recv(&mut ctx, r, wild_box);
    }
    assert!(method_ref_is_exact(&ctx, refs[0]));
    assert!(exact_method_ref_function_type(&ctx, refs[0]).is_none());
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[1])
        .expect("tag")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert!(params.is_empty() && *ret == prim_ty(db.db(), PrimitiveType::Int));
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[2])
        .expect("peek")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert!(params.is_empty() && matches!(ret.kind(db.db()), TypeKind::Error));
}

#[test]
fn exact_method_ref_and_admits_arity_return_none_for_non_ref_and_unresolved() {
    let (db, sf) = setup_java(
        "package p; class Host { void run(String s) { int x = 1; Object r = s::length; } }",
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let mref = find_ref(&ctx, "length");
    for id in [lit, mref] {
        assert!(exact_method_ref_function_type(&ctx, id).is_none());
        assert!(!method_ref_is_exact(&ctx, id));
        assert_eq!(method_ref_admits_arity(&ctx, id, 0), None);
    }
}

#[test]
fn declaration_unbound_with_varargs_and_boxing_selects_most_specific_overload() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Calc {\n\
             public static int sum(int a, int b) { return a + b; }\n\
             public static int sum(int... xs) { return 0; }\n\
         }\n\
         class Host { void run() { Object r = Calc::sum; } }",
    );
    let calc_tid = resolve_class(db.db(), "p", "Calc");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let sum_ids = member_indices_named(db.db(), calc_tid, "sum");
    assert_eq!(sum_ids.len(), 2);
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let mref = find_ref(&ctx, "sum");
    mark_type(&mut ctx, mref, calc_tid, bare(db.db(), calc_tid));
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert_eq!(
        site.declaration(&ctx, &[int_ty, int_ty]).found(),
        Some((calc_tid, sum_ids[0]))
    );
    assert_eq!(
        site.declaration(&ctx, &[int_ty]).found(),
        Some((calc_tid, sum_ids[1]))
    );
    assert_eq!(
        site.declaration(&ctx, &[int_ty, int_ty, int_ty]).found(),
        Some((calc_tid, sum_ids[1]))
    );
}

#[test]
fn declaration_unbound_with_generic_parameterized_qualifier_enforces_type_argument() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Sink<T> { public void push(T item) {} }\n\
         class Host { void run() { Object r = Sink<String>::push; } }",
    );
    let sink_tid = resolve_class(db.db(), "p", "Sink");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let push_idx = member_index_named(db.db(), sink_tid, "push");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid);
    let int_ty = bare(db.db(), int_tid);
    let sink_str = applied_ty(
        db.db(),
        sink_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let site = ReferenceSite::compute(&ctx, find_ref(&ctx, "push"), None).expect("site");
    assert_eq!(
        site.declaration(&ctx, &[sink_str, str_ty]).found(),
        Some((sink_tid, push_idx))
    );
    assert!(matches!(
        site.declaration(&ctx, &[sink_str, int_ty]),
        Declaration::Missing
    ));
}

#[test]
fn declaration_bound_reference_selects_between_exact_and_supertype_overload() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Filter {\n\
             public void test(Object o) {}\n\
             public void test(CharSequence cs) {}\n\
             public void test(String s) {}\n\
         }\n\
         class Host { void run(Filter f) { Object r = f::test; } }",
    );
    let filter_tid = resolve_class(db.db(), "p", "Filter");
    let obj_tid = resolve_class(db.db(), "java.lang", "Object");
    let cs_tid = resolve_class(db.db(), "java.lang", "CharSequence");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ids = member_indices_named(db.db(), filter_tid, "test");
    assert_eq!(ids.len(), 3);
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let mref = find_ref(&ctx, "test");
    bind_recv(&mut ctx, mref, bare(db.db(), filter_tid));
    let site = ReferenceSite::compute(&ctx, mref, None).expect("site");
    assert_eq!(
        site.declaration(&ctx, &[bare(db.db(), obj_tid)]).found(),
        Some((filter_tid, ids[0]))
    );
    assert_eq!(
        site.declaration(&ctx, &[bare(db.db(), cs_tid)]).found(),
        Some((filter_tid, ids[1]))
    );
    assert_eq!(
        site.declaration(&ctx, &[bare(db.db(), str_tid)]).found(),
        Some((filter_tid, ids[2]))
    );
}

#[test]
fn exact_method_ref_for_inner_class_and_rigid_enclosing_type_param() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Outer<T> { public class Inner { public T fetch() { return null; } } }\n\
         class Box<E> { public E get() { return null; } }\n\
         class Host { <X> void run(Box<X> b) { Object a = Outer<String>.Inner::fetch; Object c = b::get; } }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let run_idx = member_index_named(db.db(), host_tid, "run");
    let mut ctx = context_for(db.db(), sf, 2, run_idx);
    let m_owner =
        vlie_hir_queries::method_type_param_owner(db.db(), sf.file_id(db.db()), host_tid, run_idx)
            .expect("owner");
    let x_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: m_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let box_x = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(x_ty)],
        Nullability::NotNull,
    );
    let fetch_ref = find_ref(&ctx, "fetch");
    let get_ref = find_ref(&ctx, "get");
    bind_recv(&mut ctx, get_ref, box_x);
    assert!(method_ref_is_exact(&ctx, fetch_ref));
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, fetch_ref)
        .expect("fetch")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert_eq!(params.len(), 1);
    assert!(
        matches!(ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid),
        "expected String, got {:?}",
        ret.kind(db.db())
    );
    assert!(method_ref_is_exact(&ctx, get_ref));
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, get_ref)
        .expect("get")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert!(params.is_empty());
    assert!(
        matches!(ret.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == m_owner)
    );
}

#[test]
fn method_ref_admits_arity_for_inaccessible_only_method_and_subclass_substitution() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java("package a; public class Hidden { private void secret(int a, int b) {} }");
    let (sf, _) = db.add_java(
        "package b; import a.Hidden;\n\
         class Base<T> { public T fetch(T fallback) { return fallback; } }\n\
         class StrBase extends Base<String> {}\n\
         public class Caller { void run(Hidden h) { Object a = h::secret; Object b = StrBase::fetch; } }",
    );
    db.seal_workspace();
    let (hid_tid, str_base_tid) = (
        resolve_class(db.db(), "a", "Hidden"),
        resolve_class(db.db(), "b", "StrBase"),
    );
    let (str_tid, cli_tid) = (
        resolve_class(db.db(), "java.lang", "String"),
        resolve_class(db.db(), "b", "Caller"),
    );
    let mut ctx = context_for(db.db(), sf, 2, member_index_named(db.db(), cli_tid, "run"));
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    bind_recv(&mut ctx, refs[0], bare(db.db(), hid_tid));
    mark_type(&mut ctx, refs[1], str_base_tid, bare(db.db(), str_base_tid));
    assert_eq!(method_ref_admits_arity(&ctx, refs[0], 1), Some(false));
    assert_eq!(method_ref_admits_arity(&ctx, refs[0], 2), Some(true));
    assert_eq!(method_ref_admits_arity(&ctx, refs[0], 3), Some(false));
    assert!(!method_ref_is_exact(&ctx, refs[0]) && method_ref_is_exact(&ctx, refs[1]));
    let TypeKind::Function { params, ret, .. } = exact_method_ref_function_type(&ctx, refs[1])
        .expect("fetch")
        .kind(db.db())
    else {
        panic!("expected Function");
    };
    assert_eq!(params.len(), 2);
    assert!(
        matches!(params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_base_tid)
    );
    assert!(matches!(params[1].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
    assert!(
        matches!(ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid),
        "expected String, got {:?}",
        ret.kind(db.db())
    );
}
