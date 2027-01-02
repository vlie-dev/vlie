// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`ReferencedMethodOps`]: `actuals`, `instantiate`, and `joins`.

use vlie_inference_context::state::ReferencedMethod;
use vlie_inference_overload_applicability::callable_reference_signatures::ReferencedMethodOps;
use vlie_salsa::{SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for,
    member_index_named, prim_ty, resolve_class, unit_ty,
};

fn setup_java(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(src);
    db.seal_workspace();
    (db, sf)
}

fn setup_kotlin(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, sf)
}

fn tp<'db>(db: &'db dyn vlie_salsa::Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::Unknown,
    )
}

fn bare_u<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> Type<'db> {
    applied_ty(db, tid, &[], Nullability::Unknown)
}

fn m_owner_of<'db>(
    db: &'db dyn vlie_salsa::Db,
    sf: SourceFile,
    owner: TypeId<'db>,
    idx: u32,
) -> TypeId<'db> {
    vlie_hir_queries::method_type_param_owner(db, sf.file_id(db), owner, idx).expect("method owner")
}

#[test]
fn actuals_without_receiver_returns_entire_sam_slice() {
    let (db, sf) = setup_java("package p; class Host { void run() {} }");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_ty = bare_u(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let long_ty = prim_ty(db.db(), PrimitiveType::Long);
    let rm = ReferencedMethod {
        owner: host_tid,
        declared_bounds: Vec::new(),
        params: vec![str_ty, int_ty],
        ret: long_ty,
        receiver: None,
    };
    assert_eq!(rm.actuals(&[]), &[] as &[Type<'_>]);
    assert_eq!(rm.actuals(&[str_ty]), &[str_ty]);
    assert_eq!(
        rm.actuals(&[str_ty, int_ty, long_ty]),
        &[str_ty, int_ty, long_ty]
    );
    let _ = sf;
}

#[test]
fn actuals_with_receiver_drops_leading_sam_parameter() {
    let (db, sf) = setup_java("package p; class Host { void run() {} }");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let host_ty = bare_u(db.db(), host_tid);
    let str_ty = bare_u(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let rm = ReferencedMethod {
        owner: host_tid,
        declared_bounds: Vec::new(),
        params: vec![str_ty],
        ret: int_ty,
        receiver: Some(host_ty),
    };
    assert_eq!(rm.actuals(&[]), &[] as &[Type<'_>]);
    assert_eq!(rm.actuals(&[host_ty]), &[] as &[Type<'_>]);
    assert_eq!(rm.actuals(&[host_ty, str_ty]), &[str_ty]);
    assert_eq!(rm.actuals(&[host_ty, str_ty, int_ty]), &[str_ty, int_ty]);
    let _ = sf;
}

#[test]
fn instantiate_non_generic_bound_and_unbound_receiver() {
    let (db, sf) = setup_java("package p; class Host { void run() {} }");
    let ctx = context_for(db.db(), sf, 0, 0);
    let host_tid = resolve_class(db.db(), "p", "Host");
    let host_ty = bare_u(db.db(), host_tid);
    let str_ty = bare_u(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let bound = ReferencedMethod {
        owner: host_tid,
        declared_bounds: Vec::new(),
        params: vec![str_ty, int_ty],
        ret: str_ty,
        receiver: None,
    };
    assert_eq!(
        bound.instantiate(&ctx, &[str_ty, int_ty], &[]),
        (vec![str_ty, int_ty], str_ty)
    );
    let unbound = ReferencedMethod {
        owner: host_tid,
        declared_bounds: Vec::new(),
        params: vec![int_ty],
        ret: str_ty,
        receiver: Some(host_ty),
    };
    assert_eq!(
        unbound.instantiate(&ctx, &[host_ty, int_ty], &[]),
        (vec![host_ty, int_ty], str_ty)
    );
    // Non-generic method ignores any extra explicit type args slice.
    assert_eq!(
        bound.instantiate(&ctx, &[str_ty, int_ty], &[str_ty]),
        (vec![str_ty, int_ty], str_ty)
    );
}

#[test]
fn instantiate_generic_with_explicit_type_args_single_and_swapped_pair() {
    let (db, sf) = setup_java(
        "package p; class Pair<A, B> {} class Host { <T> void one() {} <A, B> void two() {} }",
    );
    let pair_tid = resolve_class(db.db(), "p", "Pair");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let one_idx = member_index_named(db.db(), host_tid, "one");
    let two_idx = member_index_named(db.db(), host_tid, "two");
    let ctx1 = context_for(db.db(), sf, 1, one_idx);
    let ctx2 = context_for(db.db(), sf, 1, two_idx);
    let m1 = m_owner_of(db.db(), sf, host_tid, one_idx);
    let m2 = m_owner_of(db.db(), sf, host_tid, two_idx);
    let str_ty = bare_u(db.db(), str_tid);
    let int_ty = bare_u(db.db(), int_tid);
    let t0 = tp(db.db(), m1, 0);
    let list_t0 = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(t0)],
        Nullability::Unknown,
    );
    let rm1 = ReferencedMethod {
        owner: m1,
        declared_bounds: vec![vec![]],
        params: vec![t0],
        ret: list_t0,
        receiver: None,
    };
    let (p1, r1) = rm1.instantiate(&ctx1, &[str_ty], &[str_ty]);
    assert_eq!(p1, vec![str_ty]);
    assert!(matches!(
        r1.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == list_tid && matches!(args[0], TypeArg::Invariant(a) if a == str_ty)
    ));
    let a0 = tp(db.db(), m2, 0);
    let b1 = tp(db.db(), m2, 1);
    let pair_ba = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(b1), TypeArg::Invariant(a0)],
        Nullability::Unknown,
    );
    let rm2 = ReferencedMethod {
        owner: m2,
        declared_bounds: vec![vec![], vec![]],
        params: vec![a0, b1],
        ret: pair_ba,
        receiver: None,
    };
    let (p2, r2) = rm2.instantiate(&ctx2, &[str_ty, int_ty], &[str_ty, int_ty]);
    assert_eq!(p2, vec![str_ty, int_ty]);
    match r2.kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, pair_tid);
            assert!(matches!(args[0], TypeArg::Invariant(x) if x == int_ty));
            assert!(matches!(args[1], TypeArg::Invariant(y) if y == str_ty));
        }
        other => panic!("expected Pair<Integer, String>, got {other:?}"),
    }
}

#[test]
fn instantiate_generic_wrong_explicit_count_falls_back_to_sam_inference() {
    let (db, sf) = setup_java("package p; class Host { <A, B> void run() {} }");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let ctx = context_for(db.db(), sf, 0, 0);
    let m = m_owner_of(db.db(), sf, host_tid, 0);
    let t0 = tp(db.db(), m, 0);
    let t1 = tp(db.db(), m, 1);
    let str_ty = bare_u(db.db(), str_tid);
    let int_ty = bare_u(db.db(), int_tid);
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![], vec![]],
        params: vec![t0, t1],
        ret: t1,
        receiver: None,
    };
    let (params, ret) = rm.instantiate(&ctx, &[str_ty, int_ty], &[str_ty]);
    assert_eq!(params, vec![str_ty, int_ty]);
    assert!(matches!(ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid));
    let (_, ret_too_many) = rm.instantiate(&ctx, &[str_ty, int_ty], &[str_ty, str_ty, str_ty]);
    assert!(
        matches!(ret_too_many.kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
}

#[test]
fn instantiate_generic_infers_direct_and_container_nested_type_params() {
    let (db, sf) = setup_java("package p; class Host { <T> void run() {} }");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let ctx = context_for(db.db(), sf, 0, 0);
    let m = m_owner_of(db.db(), sf, host_tid, 0);
    let t0 = tp(db.db(), m, 0);
    let str_ty = bare_u(db.db(), str_tid);
    let int_ty = bare_u(db.db(), int_tid);
    let id_rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: vec![t0],
        ret: t0,
        receiver: None,
    };
    let (p_id, r_id) = id_rm.instantiate(&ctx, &[str_ty], &[]);
    assert_eq!(p_id, vec![str_ty]);
    assert!(matches!(r_id.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
    let list_t0 = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(t0)],
        Nullability::Unknown,
    );
    let list_int = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::Unknown,
    );
    let head_rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: vec![list_t0],
        ret: t0,
        receiver: None,
    };
    let (p_head, r_head) = head_rm.instantiate(&ctx, &[list_int], &[]);
    assert_eq!(p_head, vec![list_int]);
    assert!(matches!(r_head.kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid));
}

#[test]
fn instantiate_generic_infers_multiple_params_with_nested_return() {
    let (db, sf) =
        setup_java("package p; class Entry<K, V> {} class Host { <K, V> void run() {} }");
    let entry_tid = resolve_class(db.db(), "p", "Entry");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let run_idx = member_index_named(db.db(), host_tid, "run");
    let ctx = context_for(db.db(), sf, 1, run_idx);
    let m = m_owner_of(db.db(), sf, host_tid, run_idx);
    let k_tp = tp(db.db(), m, 0);
    let v_tp = tp(db.db(), m, 1);
    let str_ty = bare_u(db.db(), str_tid);
    let int_ty = bare_u(db.db(), int_tid);
    let list_v = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(v_tp)],
        Nullability::Unknown,
    );
    let list_int = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::Unknown,
    );
    let entry_kv = applied_ty(
        db.db(),
        entry_tid,
        &[TypeArg::Invariant(k_tp), TypeArg::Invariant(v_tp)],
        Nullability::Unknown,
    );
    let list_entry = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(entry_kv)],
        Nullability::Unknown,
    );
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![], vec![]],
        params: vec![k_tp, list_v],
        ret: list_entry,
        receiver: None,
    };
    assert!(rm.joins(&ctx));
    let (params, ret) = rm.instantiate(&ctx, &[str_ty, list_int], &[]);
    assert_eq!(params, vec![str_ty, list_int]);
    match ret.kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, list_tid);
            let TypeArg::Invariant(inner) = args[0] else {
                panic!("expected Entry");
            };
            match inner.kind(db.db()) {
                TypeKind::Applied { base, args, .. } => {
                    assert_eq!(*base, entry_tid);
                    assert!(
                        matches!(args[0], TypeArg::Invariant(k) if matches!(k.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid))
                    );
                    assert!(
                        matches!(args[1], TypeArg::Invariant(v) if matches!(v.kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid))
                    );
                }
                other => panic!("expected Entry, got {other:?}"),
            }
        }
        other => panic!("expected List, got {other:?}"),
    }
}

#[test]
fn instantiate_generic_unconstrained_uses_declared_bound_or_object() {
    let (db, sf) = setup_java("package p; class Host { <T extends Number, U> void run() {} }");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let obj_tid = resolve_class(db.db(), "java.lang", "Object");
    let ctx = context_for(db.db(), sf, 0, 0);
    let m = m_owner_of(db.db(), sf, host_tid, 0);
    let t0 = tp(db.db(), m, 0);
    let u1 = tp(db.db(), m, 1);
    let num_ty = bare_u(db.db(), num_tid);
    let bounded = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![num_ty]],
        params: Vec::new(),
        ret: t0,
        receiver: None,
    };
    let (p1, r1) = bounded.instantiate(&ctx, &[], &[]);
    assert!(p1.is_empty());
    assert!(matches!(r1.kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid));
    let unbounded = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![num_ty], vec![]],
        params: Vec::new(),
        ret: u1,
        receiver: None,
    };
    let (p2, r2) = unbounded.instantiate(&ctx, &[], &[]);
    assert!(p2.is_empty());
    assert!(matches!(r2.kind(db.db()), TypeKind::Applied { base, .. } if *base == obj_tid));
}

#[test]
fn instantiate_generic_unbound_receiver_prepends_receiver_for_inferred_and_explicit() {
    let (db, sf) = setup_java("package p; class Repo {} class Host { <T> void run() {} }");
    let repo_tid = resolve_class(db.db(), "p", "Repo");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let run_idx = member_index_named(db.db(), host_tid, "run");
    let ctx = context_for(db.db(), sf, 1, run_idx);
    let m = m_owner_of(db.db(), sf, host_tid, run_idx);
    let t0 = tp(db.db(), m, 0);
    let repo_ty = bare_u(db.db(), repo_tid);
    let str_ty = bare_u(db.db(), str_tid);
    let int_ty = bare_u(db.db(), int_tid);
    let list_t0 = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(t0)],
        Nullability::Unknown,
    );
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: vec![t0],
        ret: list_t0,
        receiver: Some(repo_ty),
    };
    let (p_inf, r_inf) = rm.instantiate(&ctx, &[repo_ty, str_ty], &[]);
    assert_eq!(p_inf, vec![repo_ty, str_ty]);
    assert!(matches!(
        r_inf.kind(db.db()),
        TypeKind::Applied { base, args, .. }
            if *base == list_tid && matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid))
    ));
    let (p_exp, r_exp) = rm.instantiate(&ctx, &[repo_ty, int_ty], &[int_ty]);
    assert_eq!(p_exp, vec![repo_ty, int_ty]);
    assert!(matches!(
        r_exp.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == list_tid && matches!(args[0], TypeArg::Invariant(a) if a == int_ty)
    ));
}

#[test]
fn instantiate_generic_preserves_wildcard_actual_param_and_solves_f_bound_and_array() {
    let (db, sf) = setup_java(
        "package p; class Host { <T extends Comparable<T>> void cmp() {} <T> void plain() {} }",
    );
    let host_tid = resolve_class(db.db(), "p", "Host");
    let cls_tid = resolve_class(db.db(), "java.lang", "Class");
    let cmp_tid = resolve_class(db.db(), "java.lang", "Comparable");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let cmp_idx = member_index_named(db.db(), host_tid, "cmp");
    let plain_idx = member_index_named(db.db(), host_tid, "plain");
    let ctx_cmp = context_for(db.db(), sf, 0, cmp_idx);
    let ctx_plain = context_for(db.db(), sf, 0, plain_idx);
    let m_cmp = m_owner_of(db.db(), sf, host_tid, cmp_idx);
    let m_plain = m_owner_of(db.db(), sf, host_tid, plain_idx);
    let str_ty = bare_u(db.db(), str_tid);
    let t_plain = tp(db.db(), m_plain, 0);
    let cls_t = applied_ty(
        db.db(),
        cls_tid,
        &[TypeArg::Invariant(t_plain)],
        Nullability::Unknown,
    );
    let cls_star = applied_ty(db.db(), cls_tid, &[TypeArg::Star], Nullability::Unknown);
    let wild_rm = ReferencedMethod {
        owner: m_plain,
        declared_bounds: vec![vec![]],
        params: vec![cls_t],
        ret: t_plain,
        receiver: None,
    };
    let (p_wild, _) = wild_rm.instantiate(&ctx_plain, &[cls_star], &[]);
    assert_eq!(p_wild, vec![cls_star]);
    let arr_t = array_ty(db.db(), t_plain);
    let arr_str = array_ty(db.db(), str_ty);
    let arr_rm = ReferencedMethod {
        owner: m_plain,
        declared_bounds: vec![vec![]],
        params: vec![arr_t],
        ret: arr_t,
        receiver: None,
    };
    let (p_arr, r_arr) = arr_rm.instantiate(&ctx_plain, &[arr_str], &[]);
    assert_eq!(p_arr, vec![arr_str]);
    assert!(matches!(
        r_arr.kind(db.db()),
        TypeKind::Array(e) if matches!(e.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    ));
    let t_cmp = tp(db.db(), m_cmp, 0);
    let cmp_t = applied_ty(
        db.db(),
        cmp_tid,
        &[TypeArg::Invariant(t_cmp)],
        Nullability::Unknown,
    );
    let f_rm = ReferencedMethod {
        owner: m_cmp,
        declared_bounds: vec![vec![cmp_t]],
        params: vec![t_cmp, t_cmp],
        ret: t_cmp,
        receiver: None,
    };
    let (p_f, r_f) = f_rm.instantiate(&ctx_cmp, &[str_ty, str_ty], &[]);
    assert_eq!(p_f, vec![str_ty, str_ty]);
    assert!(matches!(r_f.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
}

#[test]
fn instantiate_generic_in_kotlin_context_solves_from_kotlin_types() {
    let (db, sf) = setup_kotlin("package p\nclass Host { fun <T> run() {} }\n");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let run_idx = member_index_named(db.db(), host_tid, "run");
    let ctx = context_for(db.db(), sf, 0, run_idx);
    let m = m_owner_of(db.db(), sf, host_tid, run_idx);
    let t0 = Type::new(
        db.db(),
        TypeKind::TypeParam { owner: m, index: 0 },
        Nullability::NotNull,
    );
    let str_ty = applied_ty(db.db(), str_tid, &[], Nullability::NotNull);
    let int_ty = applied_ty(db.db(), int_tid, &[], Nullability::NotNull);
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: vec![t0],
        ret: t0,
        receiver: None,
    };
    assert_eq!(rm.instantiate(&ctx, &[str_ty], &[]), (vec![str_ty], str_ty));
    assert_eq!(
        rm.instantiate(&ctx, &[int_ty], &[int_ty]),
        (vec![int_ty], int_ty)
    );
}

#[test]
fn instantiate_generic_computes_common_supertype_for_two_argument_occurrences() {
    let (db, sf) = setup_java("package p; class Host { <T> void run() {} }");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let long_tid = resolve_class(db.db(), "java.lang", "Long");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let ctx = context_for(db.db(), sf, 0, 0);
    let m = m_owner_of(db.db(), sf, host_tid, 0);
    let t0 = tp(db.db(), m, 0);
    let int_ty = bare_u(db.db(), int_tid);
    let long_ty = bare_u(db.db(), long_tid);
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: vec![t0, t0],
        ret: t0,
        receiver: None,
    };
    let (params, ret) = rm.instantiate(&ctx, &[int_ty, long_ty], &[]);
    assert_eq!(params, vec![int_ty, long_ty]);
    let reaches_num = match ret.kind(db.db()) {
        TypeKind::Applied { base, .. } => *base == num_tid,
        TypeKind::Intersection(parts) => parts
            .iter()
            .any(|p| matches!(p.kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)),
        _ => false,
    };
    assert!(
        reaches_num,
        "expected Number or intersection containing Number, got {ret:?}"
    );
}

#[test]
fn instantiate_generic_preserves_non_type_param_return_and_handles_empty_actuals_with_receiver() {
    let (db, sf) = setup_java("package p; class Repo {} class Host { <T> void run() {} }");
    let repo_tid = resolve_class(db.db(), "p", "Repo");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let run_idx = member_index_named(db.db(), host_tid, "run");
    let ctx = context_for(db.db(), sf, 1, run_idx);
    let m = m_owner_of(db.db(), sf, host_tid, run_idx);
    let t0 = tp(db.db(), m, 0);
    let repo_ty = bare_u(db.db(), repo_tid);
    let str_ty = bare_u(db.db(), str_tid);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: vec![t0],
        ret: int_ty,
        receiver: None,
    };
    let (p1, r1) = rm.instantiate(&ctx, &[str_ty], &[]);
    assert_eq!(p1, vec![str_ty]);
    assert_eq!(r1, int_ty);
    assert!(!rm.joins(&ctx));
    let zero_arg_unbound = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: Vec::new(),
        ret: t0,
        receiver: Some(repo_ty),
    };
    let (p2, r2) = zero_arg_unbound.instantiate(&ctx, &[repo_ty], &[str_ty]);
    assert_eq!(p2, vec![repo_ty]);
    assert_eq!(r2, str_ty);
}

#[test]
fn joins_true_for_direct_nested_later_array_function_and_intersection_returns() {
    let (db, sf) = setup_java("package p; class Host { <A, B, C> void run() {} }");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let cs_tid = resolve_class(db.db(), "java.lang", "CharSequence");
    let ctx = context_for(db.db(), sf, 0, 0);
    let m = m_owner_of(db.db(), sf, host_tid, 0);
    let t0 = tp(db.db(), m, 0);
    let t2 = tp(db.db(), m, 2);
    let cs_ty = bare_u(db.db(), cs_tid);
    let inv_list = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(t0)],
        Nullability::NotNull,
    );
    let cov_list = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Covariant(t2)],
        Nullability::NotNull,
    );
    let contra_list = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Contravariant(t0)],
        Nullability::NotNull,
    );
    let fn_ret = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: t0,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let fn_param = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([t2]),
            ret: unit_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let fn_recv = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: Some(t0),
            params: Box::new([]),
            ret: unit_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let inter = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([cs_ty, t0])),
        Nullability::NotNull,
    );
    for ret in [
        t0,
        t2,
        inv_list,
        cov_list,
        contra_list,
        array_ty(db.db(), t0),
        fn_ret,
        fn_param,
        fn_recv,
        inter,
    ] {
        let rm = ReferencedMethod {
            owner: m,
            declared_bounds: vec![vec![], vec![], vec![]],
            params: vec![t0],
            ret,
            receiver: None,
        };
        assert!(rm.joins(&ctx), "expected joins() == true for {ret:?}");
    }
}

#[test]
fn joins_false_for_non_generic_concrete_other_owner_and_out_of_range_index() {
    let (db, sf) = setup_java("package p; class Box<E> { <T> void run() {} }");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let ctx = context_for(db.db(), sf, 0, 0);
    let m = m_owner_of(db.db(), sf, box_tid, 0);
    let e0 = tp(db.db(), box_tid, 0);
    let t0 = tp(db.db(), m, 0);
    let t1 = tp(db.db(), m, 1);
    let str_ty = bare_u(db.db(), str_tid);
    let non_generic = ReferencedMethod {
        owner: box_tid,
        declared_bounds: Vec::new(),
        params: Vec::new(),
        ret: e0,
        receiver: None,
    };
    assert!(!non_generic.joins(&ctx));
    for ret in [
        prim_ty(db.db(), PrimitiveType::Int),
        unit_ty(db.db()),
        str_ty,
        e0,
        t1,
        Type::new_error(db.db()),
    ] {
        let rm = ReferencedMethod {
            owner: m,
            declared_bounds: vec![vec![]],
            params: vec![t0],
            ret,
            receiver: None,
        };
        assert!(!rm.joins(&ctx), "expected joins() == false for {ret:?}");
    }
}

#[test]
fn instantiate_generic_with_explicit_type_arg_overrides_sam_param_inference() {
    let (db, sf) = setup_java("package p; class Host { <T> void run() {} }");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let cs_tid = resolve_class(db.db(), "java.lang", "CharSequence");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let ctx = context_for(db.db(), sf, 0, 0);
    let m = m_owner_of(db.db(), sf, host_tid, 0);
    let t0 = tp(db.db(), m, 0);
    let str_ty = bare_u(db.db(), str_tid);
    let cs_ty = bare_u(db.db(), cs_tid);
    let list_t0 = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(t0)],
        Nullability::Unknown,
    );
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: vec![t0],
        ret: list_t0,
        receiver: None,
    };
    // SAM parameter is String, but explicit type argument widens T to CharSequence.
    let (params, ret) = rm.instantiate(&ctx, &[str_ty], &[cs_ty]);
    assert_eq!(params, vec![str_ty]);
    match ret.kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, list_tid);
            assert!(matches!(args[0], TypeArg::Invariant(a) if a == cs_ty));
        }
        other => panic!("expected List<CharSequence>, got {other:?}"),
    }
}

#[test]
fn instantiate_generic_with_covariant_wildcard_param_infers_upper_bound() {
    let (db, sf) = setup_java("package p; class Host { <T> void run() {} }");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let ctx = context_for(db.db(), sf, 0, 0);
    let m = m_owner_of(db.db(), sf, host_tid, 0);
    let t0 = tp(db.db(), m, 0);
    let num_ty = bare_u(db.db(), num_tid);
    let list_ext_t = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Covariant(t0)],
        Nullability::Unknown,
    );
    let list_num = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(num_ty)],
        Nullability::Unknown,
    );
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: vec![list_ext_t],
        ret: t0,
        receiver: None,
    };
    let (params, ret) = rm.instantiate(&ctx, &[list_num], &[]);
    assert_eq!(params, vec![list_num]);
    assert!(matches!(ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid));
}

#[test]
fn instantiate_generic_unbound_receiver_two_type_params_and_multiple_actuals() {
    let (db, sf) = setup_java(
        "package p; class Mapper {} class Pair<A, B> {} class Host { <A, B> void run() {} }",
    );
    let mapper_tid = resolve_class(db.db(), "p", "Mapper");
    let pair_tid = resolve_class(db.db(), "p", "Pair");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let run_idx = member_index_named(db.db(), host_tid, "run");
    let ctx = context_for(db.db(), sf, 2, run_idx);
    let m = m_owner_of(db.db(), sf, host_tid, run_idx);
    let a0 = tp(db.db(), m, 0);
    let b1 = tp(db.db(), m, 1);
    let mapper_ty = bare_u(db.db(), mapper_tid);
    let str_ty = bare_u(db.db(), str_tid);
    let int_ty = bare_u(db.db(), int_tid);
    let pair_ab = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(a0), TypeArg::Invariant(b1)],
        Nullability::Unknown,
    );
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![], vec![]],
        params: vec![a0, b1],
        ret: pair_ab,
        receiver: Some(mapper_ty),
    };
    assert_eq!(rm.actuals(&[mapper_ty, str_ty, int_ty]), &[str_ty, int_ty]);
    let (params, ret) = rm.instantiate(&ctx, &[mapper_ty, str_ty, int_ty], &[]);
    assert_eq!(params, vec![mapper_ty, str_ty, int_ty]);
    match ret.kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, pair_tid);
            assert!(
                matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid))
            );
            assert!(
                matches!(args[1], TypeArg::Invariant(b) if matches!(b.kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid))
            );
        }
        other => panic!("expected Pair<String, Integer>, got {other:?}"),
    }
}

#[test]
fn instantiate_non_generic_preserves_void_and_primitive_params_with_receiver() {
    let (db, sf) = setup_java("package p; class Sink {} class Host { void run() {} }");
    let sink_tid = resolve_class(db.db(), "p", "Sink");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let sink_ty = bare_u(db.db(), sink_tid);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let bool_ty = prim_ty(db.db(), PrimitiveType::Boolean);
    let rm = ReferencedMethod {
        owner: sink_tid,
        declared_bounds: Vec::new(),
        params: vec![int_ty, bool_ty],
        ret: unit_ty(db.db()),
        receiver: Some(sink_ty),
    };
    let (params, ret) = rm.instantiate(&ctx, &[sink_ty, int_ty, bool_ty], &[]);
    assert_eq!(params, vec![sink_ty, int_ty, bool_ty]);
    assert_eq!(ret, unit_ty(db.db()));
    assert!(!rm.joins(&ctx));
}

#[test]
fn instantiate_generic_with_dependent_bound_and_return_only_param() {
    let (db, sf) = setup_java(
        "package p; class Pair<A, B> {} class Host { <A, B extends A> void dep() {} <A, B extends Number> void retOnly() {} }",
    );
    let pair_tid = resolve_class(db.db(), "p", "Pair");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let dep_idx = member_index_named(db.db(), host_tid, "dep");
    let ro_idx = member_index_named(db.db(), host_tid, "retOnly");
    let ctx_dep = context_for(db.db(), sf, 1, dep_idx);
    let ctx_ro = context_for(db.db(), sf, 1, ro_idx);
    let m_dep = m_owner_of(db.db(), sf, host_tid, dep_idx);
    let m_ro = m_owner_of(db.db(), sf, host_tid, ro_idx);
    let num_ty = bare_u(db.db(), num_tid);
    let int_ty = bare_u(db.db(), int_tid);
    let str_ty = bare_u(db.db(), str_tid);
    let (a0, b1) = (tp(db.db(), m_dep, 0), tp(db.db(), m_dep, 1));
    let rm_dep = ReferencedMethod {
        owner: m_dep,
        declared_bounds: vec![vec![], vec![a0]],
        params: vec![a0, b1],
        ret: b1,
        receiver: None,
    };
    let (p1, r1) = rm_dep.instantiate(&ctx_dep, &[num_ty, int_ty], &[]);
    assert_eq!(p1, vec![num_ty, int_ty]);
    assert!(matches!(r1.kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid));
    let (x0, y1) = (tp(db.db(), m_ro, 0), tp(db.db(), m_ro, 1));
    let pair_xy = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(x0), TypeArg::Invariant(y1)],
        Nullability::Unknown,
    );
    let rm_ro = ReferencedMethod {
        owner: m_ro,
        declared_bounds: vec![vec![], vec![num_ty]],
        params: vec![x0],
        ret: pair_xy,
        receiver: None,
    };
    let (p2, r2) = rm_ro.instantiate(&ctx_ro, &[str_ty], &[]);
    assert_eq!(p2, vec![str_ty]);
    match r2.kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, pair_tid);
            assert!(
                matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid))
            );
            assert!(
                matches!(args[1], TypeArg::Invariant(b) if matches!(b.kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid))
            );
        }
        other => panic!("expected Pair<String, Number>, got {other:?}"),
    }
}

#[test]
fn joins_true_for_deeply_nested_return_and_actuals_preserve_tail_order() {
    let (db, sf) = setup_java("package p; class Host { <T> void run() {} }");
    let (host_tid, list_tid) = (
        resolve_class(db.db(), "p", "Host"),
        resolve_class(db.db(), "java.util", "List"),
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let m = m_owner_of(db.db(), sf, host_tid, 0);
    let t0 = tp(db.db(), m, 0);
    let (host_ty, int_ty, long_ty, dbl_ty) = (
        bare_u(db.db(), host_tid),
        prim_ty(db.db(), PrimitiveType::Int),
        prim_ty(db.db(), PrimitiveType::Long),
        prim_ty(db.db(), PrimitiveType::Double),
    );
    let inner = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(array_ty(db.db(), t0))],
        Nullability::NotNull,
    );
    let outer = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Covariant(inner)],
        Nullability::NotNull,
    );
    let rm = ReferencedMethod {
        owner: m,
        declared_bounds: vec![vec![]],
        params: vec![int_ty, long_ty, dbl_ty],
        ret: outer,
        receiver: Some(host_ty),
    };
    assert!(rm.joins(&ctx));
    assert_eq!(
        rm.actuals(&[host_ty, int_ty, long_ty, dbl_ty]),
        &[int_ty, long_ty, dbl_ty]
    );
}
