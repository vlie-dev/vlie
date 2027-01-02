// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`CandidateOps::of`] across [`Site::Declared`], [`Site::ImplicitSelf`],
//! and [`Site::Receiver`] in Java and Kotlin, raw erasure, nullability stripping,
//! enclosing class substitution, generic shadowing, and [`declared_method_return`].

use vlie_declaration_index::{declared_nested_type_id, source_facade};
use vlie_hir_queries::{local_class_type_id, method_type_param_owner};
use vlie_inference_context::state::{Candidate, Receiver, Site, TypeArgFit};
use vlie_inference_overload_applicability::candidate_constraints::{
    CandidateOps, declared_method_return,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, member_index_named,
    prim_ty, resolve_class, unit_ty,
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

fn bare<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>, null: Nullability) -> Type<'db> {
    applied_ty(db, tid, &[], null)
}

fn member<'db>(owner: TypeId<'db>, member_index: u32) -> ResolvedName<'db> {
    ResolvedName::Member {
        owner,
        member_index,
    }
}

#[test]
fn of_returns_none_for_non_callable_resolved_names_and_fields() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Data { int count; void run() {} }",
    );
    let data_tid = resolve_class(db.db(), "p", "Data");
    let count_idx = member_index_named(db.db(), data_tid, "count");
    let run_idx = member_index_named(db.db(), data_tid, "run");
    let ctx = context_for(db.db(), sf, 0, run_idx);
    assert!(Candidate::of(&ctx, &ResolvedName::Error, Site::Declared).is_none());
    assert!(Candidate::of(&ctx, &ResolvedName::Type(data_tid), Site::Declared).is_none());
    assert!(
        Candidate::of(
            &ctx,
            &ResolvedName::ScriptProperty {
                file: sf.file_id(db.db()),
                item_index: 0
            },
            Site::Declared,
        )
        .is_none()
    );
    assert!(Candidate::of(&ctx, &member(data_tid, count_idx), Site::Declared).is_none());
    assert!(Candidate::of(&ctx, &member(data_tid, 999), Site::Declared).is_none());
    assert!(Candidate::of(&ctx, &member(data_tid, run_idx), Site::Declared).is_some());
}

#[test]
fn of_java_declared_site_keeps_class_type_params_unsubstituted() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> { public T swap(T next) { return next; } }\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let swap_idx = member_index_named(db.db(), box_tid, "swap");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let cand = Candidate::of(&ctx, &member(box_tid, swap_idx), Site::Declared).expect("cand");
    assert_eq!(cand.method_name.as_str(), "swap");
    assert!(cand.type_params.is_none());
    assert!(cand.cls_subst.is_none());
    assert!(cand.accessible);
    assert!(!cand.is_abstract);
    assert!(!cand.varargs);
    assert_eq!(cand.type_arg_fit, TypeArgFit::Fits);
    assert_eq!(cand.params.len(), 1);
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid)
    );
    assert_eq!(cand.params[0].nullability(db.db()), Nullability::Unknown);
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid)
    );
}

#[test]
fn of_java_receiver_site_substitutes_direct_and_inherited_class_type_args() {
    let (db, sf) = setup_java(
        "package p;\n\
         import java.util.ArrayList; import java.util.List;\n\
         class Box<T> { public T swap(T next) { return next; } }\n\
         class StrList extends ArrayList<String> {}\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let str_list_tid = resolve_class(db.db(), "p", "StrList");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let swap_idx = member_index_named(db.db(), box_tid, "swap");
    let add_idx = member_index_named(db.db(), list_tid, "add");
    let get_idx = member_index_named(db.db(), list_tid, "get");
    let ctx = context_for(db.db(), sf, 2, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid, Nullability::NotNull);
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let c_swap = Candidate::of(
        &ctx,
        &member(box_tid, swap_idx),
        Site::Receiver(Receiver::written(box_str)),
    )
    .expect("swap");
    assert!(
        matches!(c_swap.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert_eq!(c_swap.params[0].nullability(db.db()), Nullability::Unknown);
    assert!(
        matches!(c_swap.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    let (subst_owner, subst_args) = c_swap.cls_subst.as_ref().expect("cls_subst");
    assert_eq!(*subst_owner, box_tid);
    assert_eq!(subst_args.len(), 1);
    let sl_ty = bare(db.db(), str_list_tid, Nullability::NotNull);
    let c_add = Candidate::of(
        &ctx,
        &member(list_tid, add_idx),
        Site::Receiver(Receiver::written(sl_ty)),
    )
    .expect("add");
    assert!(
        matches!(c_add.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert_eq!(
        c_add.result.probe(),
        prim_ty(db.db(), PrimitiveType::Boolean)
    );
    let c_get = Candidate::of(
        &ctx,
        &member(list_tid, get_idx),
        Site::Receiver(Receiver::written(sl_ty)),
    )
    .expect("get");
    assert_eq!(c_get.params, vec![prim_ty(db.db(), PrimitiveType::Int)]);
    assert!(
        matches!(c_get.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
}

#[test]
fn of_java_receiver_site_captures_wildcards_in_params_and_projects_result() {
    let (db, sf) = setup_java("package p; import java.util.List; class Host { void run() {} }");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let add_idx = member_index_named(db.db(), list_tid, "add");
    let get_idx = member_index_named(db.db(), list_tid, "get");
    let ctx = context_for(db.db(), sf, 0, 0);
    let num_ty = bare(db.db(), num_tid, Nullability::Unknown);
    let list_ext_num = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Covariant(num_ty)],
        Nullability::NotNull,
    );
    let c_add = Candidate::of(
        &ctx,
        &member(list_tid, add_idx),
        Site::Receiver(Receiver::written(list_ext_num)),
    )
    .expect("add");
    assert!(
        matches!(c_add.params[0].kind(db.db()), TypeKind::Captured { owner, index: 0, .. } if *owner == list_tid)
    );
    assert_eq!(c_add.params[0].nullability(db.db()), Nullability::Unknown);
    let c_get = Candidate::of(
        &ctx,
        &member(list_tid, get_idx),
        Site::Receiver(Receiver::written(list_ext_num)),
    )
    .expect("get");
    let ret = c_get.result.probe();
    let is_num_or_cap = matches!(ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)
        || matches!(ret.kind(db.db()), TypeKind::Captured { upper, .. } if matches!(upper.kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid));
    assert!(
        is_num_or_cap,
        "expected Number or capture bounded by Number, got {ret:?}"
    );
}

#[test]
fn of_java_implicit_self_site_substitutes_enclosing_subclass_supertype_args() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Base<T> { public T echo(T value) { return value; } }\n\
         class StrChild extends Base<String> { void run() {} }",
    );
    let base_tid = resolve_class(db.db(), "p", "Base");
    let child_tid = resolve_class(db.db(), "p", "StrChild");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let echo_idx = member_index_named(db.db(), base_tid, "echo");
    let ctx = context_for(
        db.db(),
        sf,
        1,
        member_index_named(db.db(), child_tid, "run"),
    );
    let cand = Candidate::of(&ctx, &member(base_tid, echo_idx), Site::ImplicitSelf).expect("cand");
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    let (owner, args) = cand.cls_subst.as_ref().expect("cls_subst");
    assert_eq!(*owner, base_tid);
    assert_eq!(args.len(), 1);
}

#[test]
fn of_java_raw_receiver_erases_type_params_params_result_and_thrown() {
    let (db, sf) = setup_java(
        "package p;\n\
         import java.util.List;\n\
         class Box<T extends Number> {\n\
             public <U extends CharSequence, E extends Exception> U convert(T a, List<U> b) throws E { return null; }\n\
             public void collect(T... items) {}\n\
         }\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let cs_tid = resolve_class(db.db(), "java.lang", "CharSequence");
    let exc_tid = resolve_class(db.db(), "java.lang", "Exception");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let conv_idx = member_index_named(db.db(), box_tid, "convert");
    let coll_idx = member_index_named(db.db(), box_tid, "collect");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let raw_box = bare(db.db(), box_tid, Nullability::NotNull);
    let cand = Candidate::of(
        &ctx,
        &member(box_tid, conv_idx),
        Site::Receiver(Receiver::written(raw_box)),
    )
    .expect("conv");
    assert!(cand.type_params.is_none());
    assert!(cand.cls_subst.is_none());
    assert!(cand.throws.is_empty());
    assert_eq!(cand.params.len(), 2);
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::Applied { base, args, .. } if *base == num_tid && args.is_empty())
    );
    assert!(
        matches!(cand.params[1].kind(db.db()), TypeKind::Applied { base, args, .. } if *base == list_tid && args.is_empty())
    );
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, args, .. } if *base == cs_tid && args.is_empty())
    );
    assert_eq!(cand.thrown.len(), 1);
    assert!(
        matches!(cand.thrown[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == exc_tid)
    );
    let var_cand = Candidate::of(
        &ctx,
        &member(box_tid, coll_idx),
        Site::Receiver(Receiver::written(raw_box)),
    )
    .expect("coll");
    assert!(var_cand.varargs);
    assert!(var_cand.accessible);
    assert!(matches!(
        var_cand.params[0].kind(db.db()),
        TypeKind::Array(elem) if matches!(elem.kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)
    ));
}

#[test]
fn of_java_strips_nullability_on_reference_array_and_type_param_params_but_not_primitives() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> {\n\
             public void take(T a, String[] arr, int n, String s) {}\n\
         }\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let take_idx = member_index_named(db.db(), box_tid, "take");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_nn = bare(db.db(), str_tid, Nullability::NotNull);
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_nn)],
        Nullability::NotNull,
    );
    let cand = Candidate::of(
        &ctx,
        &member(box_tid, take_idx),
        Site::Receiver(Receiver::written(box_str)),
    )
    .expect("take");
    assert_eq!(cand.params.len(), 4);
    assert_eq!(cand.params[0].nullability(db.db()), Nullability::Unknown);
    assert_eq!(cand.params[1].nullability(db.db()), Nullability::Unknown);
    assert_eq!(cand.params[2], prim_ty(db.db(), PrimitiveType::Int));
    assert_eq!(cand.params[2].nullability(db.db()), Nullability::NotNull);
    assert_eq!(cand.params[3].nullability(db.db()), Nullability::Unknown);
    let declared =
        Candidate::of(&ctx, &member(box_tid, take_idx), Site::Declared).expect("declared");
    assert_eq!(
        declared.params[0].nullability(db.db()),
        Nullability::Unknown
    );
}

#[test]
fn of_kotlin_preserves_nullability_and_substitutes_generic_receiver_args() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Box<T> {\n\
             fun accept(a: String, b: String?, c: T, d: T?): T? = null\n\
         }\n\
         fun driver() {}\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let accept_idx = member_index_named(db.db(), box_tid, "accept");
    let ctx = context_for(db.db(), sf, 1, 0);
    let str_nn = bare(db.db(), str_tid, Nullability::NotNull);
    let str_null = bare(db.db(), str_tid, Nullability::Nullable);
    let box_nn = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_nn)],
        Nullability::NotNull,
    );
    let c_nn = Candidate::of(
        &ctx,
        &member(box_tid, accept_idx),
        Site::Receiver(Receiver::written(box_nn)),
    )
    .expect("c_nn");
    assert_eq!(c_nn.params.len(), 4);
    assert_eq!(c_nn.params[0].nullability(db.db()), Nullability::NotNull);
    assert_eq!(c_nn.params[1].nullability(db.db()), Nullability::Nullable);
    assert_eq!(c_nn.params[2], str_nn);
    assert_eq!(c_nn.params[3], str_null);
    assert_eq!(c_nn.result.probe(), str_null);
    let box_null = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_null)],
        Nullability::NotNull,
    );
    let c_null = Candidate::of(
        &ctx,
        &member(box_tid, accept_idx),
        Site::Receiver(Receiver::written(box_null)),
    )
    .expect("c_null");
    assert_eq!(c_null.params[2], str_null);
    assert_eq!(c_null.params[3], str_null);
}

#[test]
fn of_kotlin_receiver_site_handles_recursive_self_bound_in_method_type_param() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Node<G : Node<G>> {\n\
             fun <T : G> step(x: T): T = x\n\
         }\n\
         fun driver() {}\n",
    );
    let node_tid = resolve_class(db.db(), "p", "Node");
    let step_idx = member_index_named(db.db(), node_tid, "step");
    let ctx = context_for(db.db(), sf, 1, 0);
    let star_node = applied_ty(db.db(), node_tid, &[TypeArg::Star], Nullability::NotNull);
    let cand = Candidate::of(
        &ctx,
        &member(node_tid, step_idx),
        Site::Receiver(Receiver::written(star_node)),
    )
    .expect("step");
    let own = cand.type_params.as_ref().expect("own type params");
    assert_eq!(own.names.as_ref(), &["T"]);
    assert_eq!(own.bounds.len(), 1);
    assert_eq!(own.bounds[0].len(), 1);
    let bound = own.bounds[0][0];
    assert!(
        matches!(bound.kind(db.db()), TypeKind::Captured { owner, .. } if *owner == node_tid)
            || matches!(bound.kind(db.db()), TypeKind::Applied { base, .. } if *base == node_tid),
        "expected captured or projected Node bound, got {bound:?}"
    );
}

#[test]
fn of_java_enclosing_class_type_substitution_for_non_static_inner_class() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Outer<K> {\n\
             public class Inner<V> {\n\
                 public K combine(K key, V val) { return key; }\n\
             }\n\
         }\n\
         class Host { void run() {} }",
    );
    let outer_tid = resolve_class(db.db(), "p", "Outer");
    let inner_tid = declared_nested_type_id(db.db(), outer_tid, "Inner").expect("Inner");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let comb_idx = member_index_named(db.db(), inner_tid, "combine");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid, Nullability::NotNull);
    let int_ty = bare(db.db(), int_tid, Nullability::NotNull);
    let outer_str = applied_ty(
        db.db(),
        outer_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let inner_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_tid,
            args: Box::new([TypeArg::Invariant(int_ty)]),
            outer: Some(outer_str),
        },
        Nullability::NotNull,
    );
    let cand = Candidate::of(
        &ctx,
        &member(inner_tid, comb_idx),
        Site::Receiver(Receiver::written(inner_ty)),
    )
    .expect("combine");
    assert_eq!(cand.params.len(), 2);
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(cand.params[1].kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
}

#[test]
fn of_java_generic_method_shadows_class_type_parameter() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> {\n\
             public <T> T echo(T value) { return value; }\n\
             public <U> T keepClass(U u) { return null; }\n\
         }\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let echo_idx = member_index_named(db.db(), box_tid, "echo");
    let keep_idx = member_index_named(db.db(), box_tid, "keepClass");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid, Nullability::NotNull);
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let echo = Candidate::of(
        &ctx,
        &member(box_tid, echo_idx),
        Site::Receiver(Receiver::written(box_str)),
    )
    .expect("echo");
    let own = echo.type_params.as_ref().expect("own");
    let m_owner =
        method_type_param_owner(db.db(), sf.file_id(db.db()), box_tid, echo_idx).expect("m_owner");
    assert_eq!(own.owner, m_owner);
    assert_eq!(own.names.as_ref(), &["T"]);
    assert!(
        matches!(echo.params[0].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == m_owner)
    );
    assert!(
        matches!(echo.result.probe().kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == m_owner)
    );
    let keep = Candidate::of(
        &ctx,
        &member(box_tid, keep_idx),
        Site::Receiver(Receiver::written(box_str)),
    )
    .expect("keep");
    assert!(
        matches!(keep.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
}

#[test]
fn of_kotlin_generic_method_shadows_class_type_parameter() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Box<T> {\n\
             fun <T> echo(value: T): T = value\n\
         }\n\
         fun driver() {}\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let echo_idx = member_index_named(db.db(), box_tid, "echo");
    let ctx = context_for(db.db(), sf, 1, 0);
    let str_ty = bare(db.db(), str_tid, Nullability::NotNull);
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let echo = Candidate::of(
        &ctx,
        &member(box_tid, echo_idx),
        Site::Receiver(Receiver::written(box_str)),
    )
    .expect("echo");
    let own = echo.type_params.as_ref().expect("own");
    assert_eq!(own.names.as_ref(), &["T"]);
    assert_ne!(own.owner, box_tid);
    assert!(
        matches!(echo.params[0].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
    assert!(
        matches!(echo.result.probe().kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
}

#[test]
fn of_java_constructor_yields_unit_result_and_declared_params() {
    let (db, sf) =
        setup_java("package p; import java.util.ArrayList; class Host { void run() {} }");
    let arr_tid = resolve_class(db.db(), "java.util", "ArrayList");
    let ctors = crate::common::member_indices_named(db.db(), arr_tid, "<init>");
    assert_eq!(ctors.len(), 2);
    let ctx = context_for(db.db(), sf, 0, 0);
    let c0 = Candidate::of(&ctx, &member(arr_tid, ctors[0]), Site::Declared).expect("c0");
    assert_eq!(c0.method_name.as_str(), "<init>");
    assert!(c0.params.is_empty());
    assert_eq!(c0.result.probe(), unit_ty(db.db()));
    let c1 = Candidate::of(&ctx, &member(arr_tid, ctors[1]), Site::Declared).expect("c1");
    assert_eq!(c1.params, vec![prim_ty(db.db(), PrimitiveType::Int)]);
    assert_eq!(c1.result.probe(), unit_ty(db.db()));
}

#[test]
fn of_kotlin_top_level_and_facade_extension_receiver_handling_in_kotlin_vs_java() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (kt_sf, kt_fid) = db.add_kotlin(
        "package p\n\
         fun String.wrap(n: Int): String = this\n\
         fun answer() = 42\n\
         fun driver() {}\n",
    );
    let (java_sf, _) = db.add_java("package p; class JavaHost { void run() {} }");
    db.seal_workspace();
    let kt_ctx = context_for(db.db(), kt_sf, 2, 0);
    let java_ctx = context_for(db.db(), java_sf, 0, 0);
    let top_wrap = ResolvedName::TopLevelFn {
        file: kt_fid,
        item_index: 0,
    };
    let c_kt = Candidate::of(&kt_ctx, &top_wrap, Site::Declared).expect("kt wrap");
    assert_eq!(c_kt.method_name.as_str(), "wrap");
    assert_eq!(c_kt.params.len(), 1);
    assert!(c_kt.extended.is_some());
    let c_java = Candidate::of(&java_ctx, &top_wrap, Site::Declared).expect("java wrap");
    assert_eq!(c_java.params.len(), 2);
    assert!(c_java.extended.is_some());
    let facade = source_facade(db.db(), kt_sf).expect("facade");
    let c_facade = Candidate::of(&kt_ctx, &member(facade, 0), Site::Declared).expect("facade wrap");
    assert_eq!(c_facade.params.len(), 2);
    assert!(c_facade.extended.is_some());
    let top_answer = ResolvedName::TopLevelFn {
        file: kt_fid,
        item_index: 1,
    };
    let c_ans = Candidate::of(&kt_ctx, &top_answer, Site::Declared).expect("answer");
    assert!(c_ans.result.implicit_return.is_some());
}

#[test]
fn of_java_abstract_and_accessibility_flags_reflect_member_declarations() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java(
        "package a;\n\
         public interface Service {\n\
             void required();\n\
             default void optional() {}\n\
             static void helper() {}\n\
         }\n\
         public class Locked { private void hidden() {} public void open() {} }",
    );
    let (sf, _) =
        db.add_java("package b; import a.Service; import a.Locked; class Caller { void run() {} }");
    db.seal_workspace();
    let svc_tid = resolve_class(db.db(), "a", "Service");
    let lock_tid = resolve_class(db.db(), "a", "Locked");
    let ctx = context_for(db.db(), sf, 0, 0);
    let req = Candidate::of(
        &ctx,
        &member(svc_tid, member_index_named(db.db(), svc_tid, "required")),
        Site::Declared,
    )
    .expect("req");
    let opt = Candidate::of(
        &ctx,
        &member(svc_tid, member_index_named(db.db(), svc_tid, "optional")),
        Site::Declared,
    )
    .expect("opt");
    let hlp = Candidate::of(
        &ctx,
        &member(svc_tid, member_index_named(db.db(), svc_tid, "helper")),
        Site::Declared,
    )
    .expect("hlp");
    let hid = Candidate::of(
        &ctx,
        &member(lock_tid, member_index_named(db.db(), lock_tid, "hidden")),
        Site::Declared,
    )
    .expect("hid");
    let opn = Candidate::of(
        &ctx,
        &member(lock_tid, member_index_named(db.db(), lock_tid, "open")),
        Site::Declared,
    )
    .expect("opn");
    assert!(req.is_abstract && req.accessible);
    assert!(!opt.is_abstract && opt.accessible);
    assert!(!hlp.is_abstract && hlp.accessible);
    assert!(!hid.accessible);
    assert!(opn.accessible);
}

#[test]
fn of_java_local_class_generic_method_resolves_sibling_local_class() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Host {\n\
             void run() {\n\
                 class Tag<X> {}\n\
                 class Worker {\n\
                     <Y> Y unwrap(Tag<Y> t) { return null; }\n\
                 }\n\
             }\n\
         }",
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let tag_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0).expect("Tag");
    let worker_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 1).expect("Worker");
    let cand = Candidate::of(&ctx, &member(worker_tid, 0), Site::Declared).expect("unwrap");
    assert_eq!(cand.method_name.as_str(), "unwrap");
    let own = cand.type_params.as_ref().expect("own Y");
    assert_eq!(own.names.as_ref(), &["Y"]);
    assert_eq!(cand.params.len(), 1);
    match cand.params[0].kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, tag_tid);
            assert!(matches!(
                args[0],
                TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
            ));
        }
        other => panic!("expected Tag<Y>, got {other:?}"),
    }
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
}

#[test]
fn declared_method_return_handles_methods_generics_void_and_rejects_ctors_fields_enums() {
    let (db, sf) = setup_java(
        "package p;\n\
         enum Color { RED, BLUE; public String label() { return null; } }\n\
         class Box<T> {\n\
             int field;\n\
             public Box(T x) {}\n\
             public T get() { return null; }\n\
             public <T> T shadow(T x) { return x; }\n\
             public void clear() {}\n\
         }\n\
         class Host { void run() {} }",
    );
    let color_tid = resolve_class(db.db(), "p", "Color");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ctx = context_for(db.db(), sf, 2, member_index_named(db.db(), host_tid, "run"));
    let field_idx = member_index_named(db.db(), box_tid, "field");
    let ctor_idx = member_index_named(db.db(), box_tid, "<init>");
    let get_idx = member_index_named(db.db(), box_tid, "get");
    let shadow_idx = member_index_named(db.db(), box_tid, "shadow");
    let clear_idx = member_index_named(db.db(), box_tid, "clear");
    let red_idx = member_index_named(db.db(), color_tid, "RED");
    let label_idx = member_index_named(db.db(), color_tid, "label");
    assert!(declared_method_return(&ctx, box_tid, field_idx).is_none());
    assert!(declared_method_return(&ctx, box_tid, ctor_idx).is_none());
    assert!(declared_method_return(&ctx, color_tid, red_idx).is_none());
    assert!(declared_method_return(&ctx, box_tid, 999).is_none());
    let get_ret = declared_method_return(&ctx, box_tid, get_idx).expect("get");
    assert!(
        matches!(get_ret.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid)
    );
    let shadow_ret = declared_method_return(&ctx, box_tid, shadow_idx).expect("shadow");
    let m_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), box_tid, shadow_idx)
        .expect("m_owner");
    assert!(
        matches!(shadow_ret.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == m_owner)
    );
    assert_eq!(
        declared_method_return(&ctx, box_tid, clear_idx),
        Some(unit_ty(db.db()))
    );
    let label_ret = declared_method_return(&ctx, color_tid, label_idx).expect("label");
    assert!(matches!(label_ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
}

#[test]
fn declared_method_return_in_kotlin_returns_unit_and_rejects_property_and_ctor() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Widget(val id: Int) {\n\
             val prop: String = \"a\"\n\
             fun greet(): String = \"hi\"\n\
             fun noop() {}\n\
         }\n\
         fun driver() {}\n",
    );
    let widget_tid = resolve_class(db.db(), "p", "Widget");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let unit_tid = resolve_class(db.db(), "kotlin", "Unit");
    let ctx = context_for(db.db(), sf, 1, 0);
    let prop_idx = member_index_named(db.db(), widget_tid, "prop");
    let greet_idx = member_index_named(db.db(), widget_tid, "greet");
    let noop_idx = member_index_named(db.db(), widget_tid, "noop");
    assert!(declared_method_return(&ctx, widget_tid, prop_idx).is_none());
    let greet_ret = declared_method_return(&ctx, widget_tid, greet_idx).expect("greet");
    assert!(matches!(greet_ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
    let noop_ret = declared_method_return(&ctx, widget_tid, noop_idx).expect("noop");
    assert!(matches!(noop_ret.kind(db.db()), TypeKind::Applied { base, .. } if *base == unit_tid));
}

#[test]
fn of_java_generic_method_bounds_substitute_class_type_params_on_receiver_site() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Container<T> {\n\
             public <U extends T> U castItem(U item) { return item; }\n\
         }\n\
         class Host { void run() {} }",
    );
    let cont_tid = resolve_class(db.db(), "p", "Container");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let cast_idx = member_index_named(db.db(), cont_tid, "castItem");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let num_ty = bare(db.db(), num_tid, Nullability::NotNull);
    let cont_num = applied_ty(
        db.db(),
        cont_tid,
        &[TypeArg::Invariant(num_ty)],
        Nullability::NotNull,
    );
    let cand = Candidate::of(
        &ctx,
        &member(cont_tid, cast_idx),
        Site::Receiver(Receiver::written(cont_num)),
    )
    .expect("cast");
    let own = cand.type_params.as_ref().expect("own U");
    assert_eq!(own.names.as_ref(), &["U"]);
    assert_eq!(own.bounds.len(), 1);
    assert_eq!(own.bounds[0].len(), 1);
    assert!(
        matches!(own.bounds[0][0].kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)
    );
}

#[test]
fn of_java_intersection_type_param_bounds_are_flattened_into_own_bounds() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Util {\n\
             public <T extends CharSequence & Comparable<String>> T check(T x) { return x; }\n\
         }\n\
         class Host { void run() {} }",
    );
    let util_tid = resolve_class(db.db(), "p", "Util");
    let cs_tid = resolve_class(db.db(), "java.lang", "CharSequence");
    let cmp_tid = resolve_class(db.db(), "java.lang", "Comparable");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let check_idx = member_index_named(db.db(), util_tid, "check");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let cand = Candidate::of(&ctx, &member(util_tid, check_idx), Site::Declared).expect("check");
    let own = cand.type_params.as_ref().expect("own T");
    assert_eq!(own.bounds.len(), 1);
    assert_eq!(own.bounds[0].len(), 2);
    assert!(
        matches!(own.bounds[0][0].kind(db.db()), TypeKind::Applied { base, .. } if *base == cs_tid)
    );
    assert!(
        matches!(own.bounds[0][1].kind(db.db()), TypeKind::Applied { base, .. } if *base == cmp_tid)
    );
}

#[test]
fn of_kotlin_implicit_self_substitutes_subclass_supertype_args() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         open class Base<T> { fun identity(x: T): T = x }\n\
         class IntChild : Base<Int>() { fun run() {} }\n",
    );
    let base_tid = resolve_class(db.db(), "p", "Base");
    let child_tid = resolve_class(db.db(), "p", "IntChild");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let id_idx = member_index_named(db.db(), base_tid, "identity");
    let ctx = context_for(
        db.db(),
        sf,
        1,
        member_index_named(db.db(), child_tid, "run"),
    );
    let cand =
        Candidate::of(&ctx, &member(base_tid, id_idx), Site::ImplicitSelf).expect("identity");
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
}

#[test]
fn of_java_throws_clause_substitutes_class_type_param_on_receiver() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Runner<E extends Exception> {\n\
             public void run() throws E {}\n\
         }\n\
         class Host { void go() {} }",
    );
    let runner_tid = resolve_class(db.db(), "p", "Runner");
    let rt_tid = resolve_class(db.db(), "java.lang", "RuntimeException");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let run_idx = member_index_named(db.db(), runner_tid, "run");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "go"));
    let rt_ty = bare(db.db(), rt_tid, Nullability::NotNull);
    let runner_rt = applied_ty(
        db.db(),
        runner_tid,
        &[TypeArg::Invariant(rt_ty)],
        Nullability::NotNull,
    );
    let cand = Candidate::of(
        &ctx,
        &member(runner_tid, run_idx),
        Site::Receiver(Receiver::written(runner_rt)),
    )
    .expect("run");
    assert!(cand.throws.is_empty());
    assert_eq!(cand.thrown.len(), 1);
    assert!(
        matches!(cand.thrown[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == rt_tid)
    );
}

#[test]
fn of_kotlin_member_extension_sets_extended_without_prepending_receiver() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Scope<E> {\n\
             fun String.attach(item: E): E = item\n\
         }\n\
         fun driver() {}\n",
    );
    let scope_tid = resolve_class(db.db(), "p", "Scope");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let att_idx = member_index_named(db.db(), scope_tid, "attach");
    let ctx = context_for(db.db(), sf, 1, 0);
    let int_ty = bare(db.db(), int_tid, Nullability::NotNull);
    let scope_int = applied_ty(
        db.db(),
        scope_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let cand = Candidate::of(
        &ctx,
        &member(scope_tid, att_idx),
        Site::Receiver(Receiver::written(scope_int)),
    )
    .expect("attach");
    assert_eq!(cand.params.len(), 1);
    assert_eq!(cand.params[0], int_ty);
    assert_eq!(cand.dispatch, Some(scope_int));
    let ext = cand.extended.expect("extended");
    assert!(matches!(ext.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
}

#[test]
fn of_java_non_generic_static_on_raw_generic_ctor_and_super_wildcard_capture() {
    let (db, sf) = setup_java(
        "package p; import java.util.List;\n\
         class Box<T> { public T get() { return null; } public static <U> U wrap(U item) { return item; } }\n\
         class Maker { public <T extends Number> Maker(T value) {} }\n\
         interface Converter<I, O> { O apply(I input); }\n\
         class StrToInt implements Converter<String, Integer> { public Integer apply(String s) { return null; } }\n\
         class Host { void run() {} }",
    );
    let (box_tid, maker_tid) = (
        resolve_class(db.db(), "p", "Box"),
        resolve_class(db.db(), "p", "Maker"),
    );
    let (conv_tid, impl_tid) = (
        resolve_class(db.db(), "p", "Converter"),
        resolve_class(db.db(), "p", "StrToInt"),
    );
    let (list_tid, str_tid, num_tid, int_tid) = (
        resolve_class(db.db(), "java.util", "List"),
        resolve_class(db.db(), "java.lang", "String"),
        resolve_class(db.db(), "java.lang", "Number"),
        resolve_class(db.db(), "java.lang", "Integer"),
    );
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ctx = context_for(db.db(), sf, 4, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid, Nullability::NotNull);
    let c_len = Candidate::of(
        &ctx,
        &member(str_tid, member_index_named(db.db(), str_tid, "length")),
        Site::Receiver(Receiver::written(str_ty)),
    )
    .expect("len");
    assert!(
        c_len.cls_subst.is_none()
            && c_len.params.is_empty()
            && c_len.result.probe() == prim_ty(db.db(), PrimitiveType::Int)
    );
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let c_unwritten = Candidate::of(
        &ctx,
        &member(box_tid, member_index_named(db.db(), box_tid, "get")),
        Site::Receiver(Receiver {
            ty: box_str,
            whole: box_str,
            written: None,
        }),
    )
    .expect("get");
    assert!(
        c_unwritten.cls_subst.is_some()
            && matches!(c_unwritten.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    let raw_box = bare(db.db(), box_tid, Nullability::NotNull);
    let c_wrap = Candidate::of(
        &ctx,
        &member(box_tid, member_index_named(db.db(), box_tid, "wrap")),
        Site::Receiver(Receiver::written(raw_box)),
    )
    .expect("wrap");
    let own_u = c_wrap.type_params.as_ref().expect("static generic keeps U");
    assert_eq!(own_u.names.as_ref(), &["U"]);
    let c_ctor = Candidate::of(
        &ctx,
        &member(maker_tid, member_index_named(db.db(), maker_tid, "<init>")),
        Site::Declared,
    )
    .expect("ctor");
    let own_t = c_ctor.type_params.as_ref().expect("ctor T");
    assert!(
        matches!(own_t.bounds[0][0].kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)
    );
    assert_eq!(c_ctor.result.probe(), unit_ty(db.db()));
    let c_apply = Candidate::of(
        &ctx,
        &member(conv_tid, member_index_named(db.db(), conv_tid, "apply")),
        Site::Receiver(Receiver::written(bare(
            db.db(),
            impl_tid,
            Nullability::NotNull,
        ))),
    )
    .expect("apply");
    assert!(
        c_apply.is_abstract
            && matches!(c_apply.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(c_apply.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    let list_super = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Contravariant(bare(
            db.db(),
            int_tid,
            Nullability::Unknown,
        ))],
        Nullability::NotNull,
    );
    let c_add = Candidate::of(
        &ctx,
        &member(list_tid, member_index_named(db.db(), list_tid, "add")),
        Site::Receiver(Receiver::written(list_super)),
    )
    .expect("add");
    assert!(
        matches!(c_add.params[0].kind(db.db()), TypeKind::Captured { owner, index: 0, lower: Some(l), .. } if *owner == list_tid && matches!(l.kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid))
    );
}

#[test]
fn of_java_enclosing_inner_bounds_thrown_and_same_class_implicit_self_and_param_ret() {
    let (db, sf) = setup_java(
        "package p; import java.util.List;\n\
         class Outer<E extends Exception> { public class Inner { public <U extends E> U fail(U u) throws E { return u; } } }\n\
         class Box<T> { public T get() { return null; } public <X> List<X> single(X x) { return null; } void run() {} }",
    );
    let (outer_tid, box_tid) = (
        resolve_class(db.db(), "p", "Outer"),
        resolve_class(db.db(), "p", "Box"),
    );
    let inner_tid = declared_nested_type_id(db.db(), outer_tid, "Inner").expect("Inner");
    let (rt_tid, list_tid) = (
        resolve_class(db.db(), "java.lang", "RuntimeException"),
        resolve_class(db.db(), "java.util", "List"),
    );
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), box_tid, "run"));
    let outer_rt = applied_ty(
        db.db(),
        outer_tid,
        &[TypeArg::Invariant(bare(
            db.db(),
            rt_tid,
            Nullability::NotNull,
        ))],
        Nullability::NotNull,
    );
    let inner_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_tid,
            args: Box::new([]),
            outer: Some(outer_rt),
        },
        Nullability::NotNull,
    );
    let c_fail = Candidate::of(
        &ctx,
        &member(inner_tid, member_index_named(db.db(), inner_tid, "fail")),
        Site::Receiver(Receiver::written(inner_ty)),
    )
    .expect("fail");
    assert!(
        matches!(c_fail.type_params.as_ref().expect("U").bounds[0][0].kind(db.db()), TypeKind::Applied { base, .. } if *base == rt_tid)
    );
    assert!(
        matches!(c_fail.thrown[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == rt_tid)
    );
    let c_self = Candidate::of(
        &ctx,
        &member(box_tid, member_index_named(db.db(), box_tid, "get")),
        Site::ImplicitSelf,
    )
    .expect("get");
    assert!(
        matches!(c_self.result.probe().kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid)
    );
    let sing_idx = member_index_named(db.db(), box_tid, "single");
    let sing_ret = declared_method_return(&ctx, box_tid, sing_idx).expect("single");
    let m_owner =
        method_type_param_owner(db.db(), sf.file_id(db.db()), box_tid, sing_idx).expect("m_owner");
    assert!(
        matches!(sing_ret.kind(db.db()), TypeKind::Applied { base, args, .. } if *base == list_tid && matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == m_owner)))
    );
}

#[test]
fn of_kotlin_expression_body_extension_variant_where_bounds_and_ctor_return_none() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         interface A\n\
         interface B\n\
         class Box<T>\n\
         class Scope<E> { fun String.mark(x: E): E = x; fun fortyTwo() = 42; fun <T> pick(x: T): T where T : A, T : B = x }\n\
         class Pair(val a: Int, val b: Int) { constructor(x: Int) : this(x, x) }\n\
         fun <T> Box<T>.peek(): T = error()\n\
         fun error(): Nothing = error()\n\
         fun driver() {}\n",
    );
    let (a_tid, b_tid, box_tid) = (
        resolve_class(db.db(), "p", "A"),
        resolve_class(db.db(), "p", "B"),
        resolve_class(db.db(), "p", "Box"),
    );
    let (scope_tid, pair_tid, int_tid) = (
        resolve_class(db.db(), "p", "Scope"),
        resolve_class(db.db(), "p", "Pair"),
        resolve_class(db.db(), "kotlin", "Int"),
    );
    let ctx = context_for(db.db(), sf, 7, 0);
    let int_ty = bare(db.db(), int_tid, Nullability::NotNull);
    let scope_int = applied_ty(
        db.db(),
        scope_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let mark_idx = member_index_named(db.db(), scope_tid, "mark");
    let c_decl = Candidate::of(&ctx, &member(scope_tid, mark_idx), Site::Declared).expect("decl");
    assert!(
        c_decl.dispatch.is_none()
            && matches!(c_decl.params[0].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == scope_tid)
    );
    let c_ext = Candidate::of(
        &ctx,
        &ResolvedName::Extension {
            receiver: scope_tid,
            member_index: mark_idx,
        },
        Site::Receiver(Receiver::written(scope_int)),
    )
    .expect("ext");
    assert_eq!(
        (c_ext.params, c_ext.result.probe(), c_ext.dispatch),
        (vec![int_ty], int_ty, Some(scope_int))
    );
    let c_ft = Candidate::of(
        &ctx,
        &member(
            scope_tid,
            member_index_named(db.db(), scope_tid, "fortyTwo"),
        ),
        Site::Declared,
    )
    .expect("ft");
    assert!(c_ft.result.implicit_return.is_some());
    let c_pick = Candidate::of(
        &ctx,
        &member(scope_tid, member_index_named(db.db(), scope_tid, "pick")),
        Site::Declared,
    )
    .expect("pick");
    let own = c_pick.type_params.as_ref().expect("own T");
    assert_eq!(own.bounds[0].len(), 2);
    assert!(
        matches!(own.bounds[0][0].kind(db.db()), TypeKind::Applied { base, .. } if *base == a_tid)
    );
    assert!(
        matches!(own.bounds[0][1].kind(db.db()), TypeKind::Applied { base, .. } if *base == b_tid)
    );
    for ctor_idx in crate::common::member_indices_named(db.db(), pair_tid, "<init>") {
        assert!(declared_method_return(&ctx, pair_tid, ctor_idx).is_none());
    }
    let c_peek = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: sf.file_id(db.db()),
            item_index: 5,
        },
        Site::Declared,
    )
    .expect("peek");
    let peek_own = c_peek.type_params.as_ref().expect("peek T");
    assert!(c_peek.params.is_empty());
    assert!(
        matches!(c_peek.extended.expect("ext").kind(db.db()), TypeKind::Applied { base, args, .. } if *base == box_tid && matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == peek_own.owner)))
    );
}
