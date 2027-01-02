// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`CandidateOps::new_overload`], [`ChangedSignatures`],
//! [`CandidateOps::from_declared`], [`Declared`], vararg array handling in Java
//! and Kotlin, and `throws` type-parameter indices.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_hir_queries::{MemberId, method_type_param_owner};
use vlie_inference_context::state::{
    Candidate, CandidateResult, ChangedMethod, ChangedSignatures, NewOverload, Receiver, Site,
    TypeArgFit,
};
use vlie_inference_overload_applicability::candidate_constraints::{CandidateOps, Declared};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for,
    make_own_type_params, member_index_named, prim_ty, resolve_class, unit_ty,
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

fn overload_of<'db>(
    owner: TypeId<'db>,
    index: u32,
    name: Option<&str>,
    parameters: Vec<Type<'db>>,
    variadic: bool,
    access_changes: bool,
) -> NewOverload<'db> {
    NewOverload {
        member: MemberId::new(owner, index),
        name: name.map(SmolStr::new),
        renamed_from: None,
        parameters,
        variadic,
        inherited: true,
        access_changes,
    }
}

#[test]
fn new_overload_replaces_parameters_and_toggles_variadic_in_java() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Api {\n\
             public int send(int a) { return a; }\n\
             public void oldVar(String... ss) {}\n\
         }\n\
         class Host { void run() {} }",
    );
    let api_tid = resolve_class(db.db(), "p", "Api");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let send_idx = member_index_named(db.db(), api_tid, "send");
    let old_idx = member_index_named(db.db(), api_tid, "oldVar");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid, Nullability::Unknown);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let long_ty = prim_ty(db.db(), PrimitiveType::Long);
    let ov_fixed = overload_of(
        api_tid,
        send_idx,
        Some("send"),
        vec![long_ty, str_ty],
        false,
        false,
    );
    let c_fixed = Candidate::new_overload(&ctx, &ov_fixed, Site::Declared).expect("fixed");
    assert_eq!(c_fixed.method_name.as_str(), "send");
    assert!(!c_fixed.varargs);
    assert_eq!(c_fixed.params, vec![long_ty, str_ty]);
    assert_eq!(c_fixed.result.probe(), int_ty);
    let arr_str = array_ty(db.db(), str_ty);
    let ov_var = overload_of(
        api_tid,
        send_idx,
        Some("send"),
        vec![int_ty, arr_str],
        true,
        false,
    );
    let c_var = Candidate::new_overload(&ctx, &ov_var, Site::Declared).expect("var");
    assert!(c_var.varargs);
    assert_eq!(c_var.params.len(), 2);
    assert_eq!(c_var.params[0], int_ty);
    assert!(matches!(c_var.params[1].kind(db.db()), TypeKind::Array(e) if *e == str_ty));
    let ov_unvar = overload_of(api_tid, old_idx, Some("oldVar"), vec![str_ty], false, false);
    let c_unvar = Candidate::new_overload(&ctx, &ov_unvar, Site::Declared).expect("unvar");
    assert!(!c_unvar.varargs);
    assert_eq!(c_unvar.params, vec![str_ty]);
    let ov_empty = overload_of(api_tid, send_idx, Some("send"), Vec::new(), false, false);
    let c_empty = Candidate::new_overload(&ctx, &ov_empty, Site::Declared).expect("empty");
    assert!(c_empty.params.is_empty());
}

#[test]
fn new_overload_unwraps_kotlin_array_for_variadic_and_normalizes_unknown_nullability() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class KtApi {\n\
             fun emit(x: Int): Int = x\n\
         }\n\
         fun driver() {}\n",
    );
    let api_tid = resolve_class(db.db(), "p", "KtApi");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let arr_tid = resolve_class(db.db(), "kotlin", "Array");
    let emit_idx = member_index_named(db.db(), api_tid, "emit");
    let ctx = context_for(db.db(), sf, 1, 0);
    let str_unknown = bare(db.db(), str_tid, Nullability::Unknown);
    let str_nn = bare(db.db(), str_tid, Nullability::NotNull);
    let kt_arr_str = applied_ty(
        db.db(),
        arr_tid,
        &[TypeArg::Invariant(str_nn)],
        Nullability::NotNull,
    );
    let ov = overload_of(
        api_tid,
        emit_idx,
        Some("emit"),
        vec![str_unknown, kt_arr_str],
        true,
        false,
    );
    let cand = Candidate::new_overload(&ctx, &ov, Site::Declared).expect("cand");
    assert!(cand.varargs);
    assert_eq!(cand.params.len(), 2);
    assert_eq!(cand.params[0], str_nn);
    assert!(matches!(cand.params[1].kind(db.db()), TypeKind::Array(e) if *e == str_nn));
}

#[test]
fn new_overload_access_changes_widens_inaccessible_private_member() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java("package a; public class Locked { private void secret(int a) {} }");
    let (sf, _) = db.add_java("package b; import a.Locked; public class Caller { void run() {} }");
    db.seal_workspace();
    let lock_tid = resolve_class(db.db(), "a", "Locked");
    let sec_idx = member_index_named(db.db(), lock_tid, "secret");
    let ctx = context_for(db.db(), sf, 0, 0);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let ov_closed = overload_of(
        lock_tid,
        sec_idx,
        Some("secret"),
        vec![int_ty],
        false,
        false,
    );
    let c_closed = Candidate::new_overload(&ctx, &ov_closed, Site::Declared).expect("closed");
    assert!(!c_closed.accessible);
    let ov_opened = overload_of(lock_tid, sec_idx, Some("secret"), vec![int_ty], false, true);
    let c_opened = Candidate::new_overload(&ctx, &ov_opened, Site::Declared).expect("opened");
    assert!(c_opened.accessible);
}

#[test]
fn new_overload_substitutes_class_type_params_on_receiver_and_rejects_field() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> {\n\
             int field;\n\
             public T transform(int a) { return null; }\n\
         }\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let field_idx = member_index_named(db.db(), box_tid, "field");
    let tr_idx = member_index_named(db.db(), box_tid, "transform");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid, Nullability::NotNull);
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let long_ty = prim_ty(db.db(), PrimitiveType::Long);
    let ov = overload_of(
        box_tid,
        tr_idx,
        Some("transform"),
        vec![long_ty],
        false,
        false,
    );
    let cand =
        Candidate::new_overload(&ctx, &ov, Site::Receiver(Receiver::written(box_str))).expect("tr");
    assert_eq!(cand.params, vec![long_ty]);
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    let field_ov = overload_of(
        box_tid,
        field_idx,
        Some("field"),
        vec![long_ty],
        false,
        false,
    );
    assert!(Candidate::new_overload(&ctx, &field_ov, Site::Declared).is_none());
}

#[test]
fn changed_signatures_rewrites_selected_parameters_variadic_and_return() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Service {\n\
             public int process(int a, String b) { return a; }\n\
             public void untouched(int x) {}\n\
         }\n\
         class Host { void run() {} }",
    );
    let svc_tid = resolve_class(db.db(), "p", "Service");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let proc_idx = member_index_named(db.db(), svc_tid, "process");
    let unt_idx = member_index_named(db.db(), svc_tid, "untouched");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let long_ty = prim_ty(db.db(), PrimitiveType::Long);
    let str_ty = bare(db.db(), str_tid, Nullability::Unknown);
    let arr_str = array_ty(db.db(), str_ty);
    let mut methods = FxHashMap::default();
    methods.insert(
        MemberId::new(svc_tid, proc_idx),
        ChangedMethod {
            parameters: vec![Some(long_ty), Some(arr_str)],
            variadic: Some(true),
            result: Some(str_ty),
        },
    );
    ctx.changed_signatures = Some(Arc::new(ChangedSignatures {
        methods,
        bodies: FxHashMap::default(),
        overloads: Vec::new(),
        followed: FxHashSet::default(),
    }));
    let c_proc = Candidate::of(&ctx, &member(svc_tid, proc_idx), Site::Declared).expect("proc");
    assert!(c_proc.varargs);
    assert_eq!(c_proc.params.len(), 2);
    assert_eq!(c_proc.params[0], long_ty);
    assert!(matches!(c_proc.params[1].kind(db.db()), TypeKind::Array(e) if *e == str_ty));
    assert!(
        matches!(c_proc.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    let c_unt = Candidate::of(&ctx, &member(svc_tid, unt_idx), Site::Declared).expect("unt");
    assert!(!c_unt.varargs);
    assert_eq!(c_unt.params, vec![prim_ty(db.db(), PrimitiveType::Int)]);
    assert_eq!(c_unt.result.probe(), unit_ty(db.db()));
}

#[test]
fn changed_signatures_preserves_none_parameter_slots_and_turns_off_variadic() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Logger {\n\
             public void log(int level, String... tags) {}\n\
         }\n\
         class Host { void run() {} }",
    );
    let log_tid = resolve_class(db.db(), "p", "Logger");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let log_idx = member_index_named(db.db(), log_tid, "log");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid, Nullability::Unknown);
    let mut methods = FxHashMap::default();
    methods.insert(
        MemberId::new(log_tid, log_idx),
        ChangedMethod {
            parameters: vec![None, Some(str_ty)],
            variadic: Some(false),
            result: None,
        },
    );
    ctx.changed_signatures = Some(Arc::new(ChangedSignatures {
        methods,
        bodies: FxHashMap::default(),
        overloads: Vec::new(),
        followed: FxHashSet::default(),
    }));
    let cand = Candidate::of(&ctx, &member(log_tid, log_idx), Site::Declared).expect("log");
    assert!(!cand.varargs);
    assert_eq!(cand.params.len(), 2);
    assert_eq!(cand.params[0], prim_ty(db.db(), PrimitiveType::Int));
    assert!(
        matches!(cand.params[1].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert_eq!(cand.result.probe(), unit_ty(db.db()));
}

#[test]
fn changed_signatures_rewrites_kotlin_member_return_and_parameter_with_not_null() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Service { fun fetch(id: Int): Int = id }\n\
         fun driver() {}\n",
    );
    let svc_tid = resolve_class(db.db(), "p", "Service");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let fetch_idx = member_index_named(db.db(), svc_tid, "fetch");
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let str_unknown = bare(db.db(), str_tid, Nullability::Unknown);
    let str_nn = bare(db.db(), str_tid, Nullability::NotNull);
    let mut methods = FxHashMap::default();
    methods.insert(
        MemberId::new(svc_tid, fetch_idx),
        ChangedMethod {
            parameters: vec![Some(str_unknown)],
            variadic: None,
            result: Some(str_unknown),
        },
    );
    ctx.changed_signatures = Some(Arc::new(ChangedSignatures {
        methods,
        bodies: FxHashMap::default(),
        overloads: Vec::new(),
        followed: FxHashSet::default(),
    }));
    let cand = Candidate::of(&ctx, &member(svc_tid, fetch_idx), Site::Declared).expect("fetch");
    assert_eq!(cand.params, vec![str_nn]);
    assert_eq!(cand.result.probe(), str_nn);
}

#[test]
fn from_declared_preserves_all_declared_fields_and_gates_polymorphic_signature_by_language() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java("package p; class Host { void run() {} }");
    let (kt_sf, _) = db.add_kotlin("package p\nfun driver() {}\n");
    db.seal_workspace();
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let exc_tid = resolve_class(db.db(), "java.lang", "Exception");
    let java_ctx = context_for(db.db(), java_sf, 0, 0);
    let kt_ctx = context_for(db.db(), kt_sf, 0, 0);
    let str_ty = bare(db.db(), str_tid, Nullability::NotNull);
    let exc_ty = bare(db.db(), exc_tid, Nullability::NotNull);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let build_declared = || Declared {
        method_name: SmolStr::new("invokeExact"),
        type_params: Some(make_own_type_params(host_tid, &["T"], vec![vec![str_ty]])),
        params: vec![str_ty, int_ty],
        result: CandidateResult::declared(str_ty),
        varargs: true,
        polymorphic_signature: true,
        throws: vec![0],
        thrown: vec![exc_ty],
        extended: Some(str_ty),
    };
    let name = member(host_tid, 0);
    let c_java = Candidate::from_declared(&java_ctx, &name, Site::Declared, build_declared());
    assert_eq!(c_java.method_name.as_str(), "invokeExact");
    assert!(c_java.polymorphic_signature);
    assert!(c_java.varargs);
    assert_eq!(c_java.throws, vec![0]);
    assert_eq!(c_java.thrown, vec![exc_ty]);
    assert_eq!(c_java.extended, Some(str_ty));
    assert!(c_java.dispatch.is_none());
    assert_eq!(c_java.type_arg_fit, TypeArgFit::Fits);
    assert_eq!(c_java.params[0].nullability(db.db()), Nullability::Unknown);
    assert_eq!(c_java.params[1], int_ty);
    assert_eq!(
        c_java.type_params.as_ref().expect("own").names.as_ref(),
        &["T"]
    );
    let c_kt = Candidate::from_declared(&kt_ctx, &name, Site::Declared, build_declared());
    assert!(!c_kt.polymorphic_signature);
    assert_eq!(c_kt.params[0].nullability(db.db()), Nullability::NotNull);
}

#[test]
fn from_declared_sets_dispatch_only_when_extended_and_receiver_present() {
    let (db, sf) = setup_kotlin("package p\nclass Scope { fun f() {} }\nfun driver() {}\n");
    let scope_tid = resolve_class(db.db(), "p", "Scope");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let ctx = context_for(db.db(), sf, 1, 0);
    let scope_ty = bare(db.db(), scope_tid, Nullability::NotNull);
    let str_ty = bare(db.db(), str_tid, Nullability::NotNull);
    let name = member(scope_tid, 0);
    let with_ext = |ext| Declared {
        method_name: SmolStr::new("f"),
        type_params: None,
        params: vec![str_ty],
        result: CandidateResult::declared(str_ty),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        extended: ext,
    };
    let c1 = Candidate::from_declared(
        &ctx,
        &name,
        Site::Receiver(Receiver::written(scope_ty)),
        with_ext(Some(str_ty)),
    );
    assert_eq!(c1.dispatch, Some(scope_ty));
    let c2 = Candidate::from_declared(
        &ctx,
        &name,
        Site::Receiver(Receiver::written(scope_ty)),
        with_ext(None),
    );
    assert!(c2.dispatch.is_none());
    let c3 = Candidate::from_declared(&ctx, &name, Site::Declared, with_ext(Some(str_ty)));
    assert!(c3.dispatch.is_none());
}

#[test]
fn from_declared_substitutes_and_erases_class_type_params_in_all_positions() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T extends Number> { public void f() {} }\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let f_idx = member_index_named(db.db(), box_tid, "f");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let t_param = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_tid,
            index: 0,
        },
        Nullability::NotNull,
    );
    let int_ty = bare(db.db(), int_tid, Nullability::NotNull);
    let box_int = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let raw_box = bare(db.db(), box_tid, Nullability::NotNull);
    let make_decl = || Declared {
        method_name: SmolStr::new("f"),
        type_params: Some(make_own_type_params(host_tid, &["U"], vec![vec![t_param]])),
        params: vec![t_param],
        result: CandidateResult::declared(t_param),
        varargs: false,
        polymorphic_signature: true,
        throws: vec![0],
        thrown: vec![t_param],
        extended: Some(t_param),
    };
    let c_sub = Candidate::from_declared(
        &ctx,
        &member(box_tid, f_idx),
        Site::Receiver(Receiver::written(box_int)),
        make_decl(),
    );
    assert!(
        matches!(c_sub.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    assert!(
        matches!(c_sub.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    assert!(
        matches!(c_sub.thrown[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    assert!(
        matches!(c_sub.extended.expect("ext").kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    let own = c_sub.type_params.as_ref().expect("own");
    assert!(
        matches!(own.bounds[0][0].kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    let c_raw = Candidate::from_declared(
        &ctx,
        &member(box_tid, f_idx),
        Site::Receiver(Receiver::written(raw_box)),
        make_decl(),
    );
    assert!(c_raw.type_params.is_none());
    assert!(c_raw.throws.is_empty());
    assert!(c_raw.polymorphic_signature);
    assert!(
        matches!(c_raw.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)
    );
    assert!(
        matches!(c_raw.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)
    );
    assert!(
        matches!(c_raw.thrown[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)
    );
    assert!(
        matches!(c_raw.extended.expect("ext").kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)
    );
}

#[test]
fn vararg_handling_in_java_and_kotlin_and_cross_language_calls() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java(
        "package p;\n\
         public class JavaVar {\n\
             public void log(String... args) {}\n\
             public void mix(int head, Object... rest) {}\n\
         }\n\
         public class JavaHost { void run() {} }",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class KtVar {\n\
             fun log(vararg args: String) {}\n\
             fun mix(head: Int, vararg rest: String) {}\n\
         }\n\
         fun driver() {}\n",
    );
    db.seal_workspace();
    let jv_tid = resolve_class(db.db(), "p", "JavaVar");
    let kv_tid = resolve_class(db.db(), "p", "KtVar");
    let j_str = resolve_class(db.db(), "java.lang", "String");
    let j_obj = resolve_class(db.db(), "java.lang", "Object");
    let k_str = resolve_class(db.db(), "kotlin", "String");
    let k_int = resolve_class(db.db(), "kotlin", "Int");
    let j_ctx = context_for(db.db(), java_sf, 1, 0);
    let k_ctx = context_for(db.db(), kt_sf, 1, 0);
    let j_log = Candidate::of(
        &j_ctx,
        &member(jv_tid, member_index_named(db.db(), jv_tid, "log")),
        Site::Declared,
    )
    .expect("j_log");
    assert!(j_log.varargs);
    assert_eq!(j_log.fixed_arity(), 0);
    assert!(j_log.takes_arity(0) && j_log.takes_arity(3));
    assert!(
        matches!(j_log.params[0].kind(db.db()), TypeKind::Array(e) if matches!(e.kind(db.db()), TypeKind::Applied { base, .. } if *base == j_str))
    );
    let j_mix = Candidate::of(
        &j_ctx,
        &member(jv_tid, member_index_named(db.db(), jv_tid, "mix")),
        Site::Declared,
    )
    .expect("j_mix");
    assert!(j_mix.varargs);
    assert_eq!(j_mix.fixed_arity(), 1);
    assert!(!j_mix.takes_arity(0) && j_mix.takes_arity(1) && j_mix.takes_arity(4));
    assert_eq!(j_mix.params[0], prim_ty(db.db(), PrimitiveType::Int));
    assert!(
        matches!(j_mix.params[1].kind(db.db()), TypeKind::Array(e) if matches!(e.kind(db.db()), TypeKind::Applied { base, .. } if *base == j_obj))
    );
    let k_log = Candidate::of(
        &k_ctx,
        &member(kv_tid, member_index_named(db.db(), kv_tid, "log")),
        Site::Declared,
    )
    .expect("k_log");
    assert!(k_log.varargs);
    assert_eq!(k_log.params.len(), 1);
    assert!(
        matches!(k_log.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == k_str)
    );
    let k_mix = Candidate::of(
        &k_ctx,
        &member(kv_tid, member_index_named(db.db(), kv_tid, "mix")),
        Site::Declared,
    )
    .expect("k_mix");
    assert!(k_mix.varargs);
    assert_eq!(k_mix.params.len(), 2);
    assert!(
        matches!(k_mix.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == k_int)
    );
    assert!(
        matches!(k_mix.params[1].kind(db.db()), TypeKind::Applied { base, .. } if *base == k_str)
    );
    // Kotlin reading a Java varargs method unwraps the Java array param through `vararg_array`.
    let k_calls_j = Candidate::of(
        &k_ctx,
        &member(jv_tid, member_index_named(db.db(), jv_tid, "log")),
        Site::Declared,
    )
    .expect("k_calls_j");
    assert!(k_calls_j.varargs);
    assert_eq!(k_calls_j.params.len(), 1);
    assert!(matches!(
        k_calls_j.params[0].kind(db.db()),
        TypeKind::Array(_)
    ));
}

#[test]
fn throws_type_param_indices_tracks_own_params_and_ignores_concrete_and_class_params() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Thrower<C extends Exception> {\n\
             public <E extends Exception> void one() throws E {}\n\
             public <A, E1 extends Exception, E2 extends Throwable> void multi() throws E1, RuntimeException, E2 {}\n\
             public void concreteOnly() throws Exception, RuntimeException {}\n\
             public void classParamOnly() throws C {}\n\
         }\n\
         class Host { void run() {} }",
    );
    let th_tid = resolve_class(db.db(), "p", "Thrower");
    let exc_tid = resolve_class(db.db(), "java.lang", "Exception");
    let rt_tid = resolve_class(db.db(), "java.lang", "RuntimeException");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let one_idx = member_index_named(db.db(), th_tid, "one");
    let multi_idx = member_index_named(db.db(), th_tid, "multi");
    let conc_idx = member_index_named(db.db(), th_tid, "concreteOnly");
    let cls_idx = member_index_named(db.db(), th_tid, "classParamOnly");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let c_one = Candidate::of(&ctx, &member(th_tid, one_idx), Site::Declared).expect("one");
    let one_owner =
        method_type_param_owner(db.db(), sf.file_id(db.db()), th_tid, one_idx).expect("one_owner");
    assert_eq!(c_one.throws, vec![0]);
    assert_eq!(c_one.thrown.len(), 1);
    assert!(
        matches!(c_one.thrown[0].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == one_owner)
    );
    let c_multi = Candidate::of(&ctx, &member(th_tid, multi_idx), Site::Declared).expect("multi");
    let multi_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), th_tid, multi_idx)
        .expect("multi_owner");
    assert_eq!(c_multi.throws, vec![1, 2]);
    assert_eq!(c_multi.thrown.len(), 3);
    assert!(
        matches!(c_multi.thrown[0].kind(db.db()), TypeKind::TypeParam { owner, index: 1 } if *owner == multi_owner)
    );
    assert!(
        matches!(c_multi.thrown[1].kind(db.db()), TypeKind::Applied { base, .. } if *base == rt_tid)
    );
    assert!(
        matches!(c_multi.thrown[2].kind(db.db()), TypeKind::TypeParam { owner, index: 2 } if *owner == multi_owner)
    );
    let c_conc = Candidate::of(&ctx, &member(th_tid, conc_idx), Site::Declared).expect("conc");
    assert!(c_conc.throws.is_empty());
    assert_eq!(c_conc.thrown.len(), 2);
    assert!(
        matches!(c_conc.thrown[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == exc_tid)
    );
    assert!(
        matches!(c_conc.thrown[1].kind(db.db()), TypeKind::Applied { base, .. } if *base == rt_tid)
    );
    let c_cls = Candidate::of(&ctx, &member(th_tid, cls_idx), Site::Declared).expect("cls");
    assert!(c_cls.throws.is_empty());
    assert_eq!(c_cls.thrown.len(), 1);
    assert!(
        matches!(c_cls.thrown[0].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == th_tid)
    );
}

#[test]
fn throws_and_thrown_are_cleared_and_erased_on_raw_receiver() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> {\n\
             public <E extends RuntimeException> void boom() throws E {}\n\
         }\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let rt_tid = resolve_class(db.db(), "java.lang", "RuntimeException");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let boom_idx = member_index_named(db.db(), box_tid, "boom");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let raw_box = bare(db.db(), box_tid, Nullability::NotNull);
    let cand = Candidate::of(
        &ctx,
        &member(box_tid, boom_idx),
        Site::Receiver(Receiver::written(raw_box)),
    )
    .expect("boom");
    assert!(cand.type_params.is_none());
    assert!(cand.throws.is_empty());
    assert_eq!(cand.thrown.len(), 1);
    assert!(
        matches!(cand.thrown[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == rt_tid)
    );
}

#[test]
fn changed_signatures_rewrites_generic_receiver_method_params_and_preserves_substitution() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Box<T> {\n\
             public T combine(int a, T b) { return b; }\n\
         }\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let comb_idx = member_index_named(db.db(), box_tid, "combine");
    let mut ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let long_ty = prim_ty(db.db(), PrimitiveType::Long);
    let str_ty = bare(db.db(), str_tid, Nullability::NotNull);
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let mut methods = FxHashMap::default();
    methods.insert(
        MemberId::new(box_tid, comb_idx),
        ChangedMethod {
            parameters: vec![Some(long_ty), None],
            variadic: None,
            result: None,
        },
    );
    ctx.changed_signatures = Some(Arc::new(ChangedSignatures {
        methods,
        bodies: FxHashMap::default(),
        overloads: Vec::new(),
        followed: FxHashSet::default(),
    }));
    let cand = Candidate::of(
        &ctx,
        &member(box_tid, comb_idx),
        Site::Receiver(Receiver::written(box_str)),
    )
    .expect("comb");
    assert_eq!(cand.params.len(), 2);
    assert_eq!(cand.params[0], long_ty);
    assert!(
        matches!(cand.params[1].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
}

#[test]
fn new_overload_for_constructor_replaces_params_and_keeps_unit_result() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Item { public Item(int a) {} }\n\
         class Host { void run() {} }",
    );
    let item_tid = resolve_class(db.db(), "p", "Item");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let ctor_idx = member_index_named(db.db(), item_tid, "<init>");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid, Nullability::Unknown);
    let ov = overload_of(item_tid, ctor_idx, None, vec![str_ty, str_ty], false, false);
    let cand = Candidate::new_overload(&ctx, &ov, Site::Declared).expect("ctor ov");
    assert_eq!(cand.method_name.as_str(), "<init>");
    assert_eq!(cand.params, vec![str_ty, str_ty]);
    assert_eq!(cand.result.probe(), unit_ty(db.db()));
    assert!(!cand.varargs);
}

#[test]
fn new_overload_with_implicit_self_substitutes_enclosing_subclass_args() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Base<T> { public T build(int a) { return null; } }\n\
         class StrSub extends Base<String> { void run() {} }",
    );
    let base_tid = resolve_class(db.db(), "p", "Base");
    let sub_tid = resolve_class(db.db(), "p", "StrSub");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let build_idx = member_index_named(db.db(), base_tid, "build");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), sub_tid, "run"));
    let long_ty = prim_ty(db.db(), PrimitiveType::Long);
    let ov = overload_of(
        base_tid,
        build_idx,
        Some("build"),
        vec![long_ty],
        false,
        false,
    );
    let cand = Candidate::new_overload(&ctx, &ov, Site::ImplicitSelf).expect("build");
    assert_eq!(cand.params, vec![long_ty]);
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
}

#[test]
fn changed_signatures_turns_java_kotlin_array_variadic_parameter_into_array() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class KtLogger { fun write(a: Int, b: String) {} }\n\
         fun driver() {}\n",
    );
    let log_tid = resolve_class(db.db(), "p", "KtLogger");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let arr_tid = resolve_class(db.db(), "kotlin", "Array");
    let write_idx = member_index_named(db.db(), log_tid, "write");
    let mut ctx = context_for(db.db(), sf, 1, 0);
    let str_nn = bare(db.db(), str_tid, Nullability::NotNull);
    let kt_arr = applied_ty(
        db.db(),
        arr_tid,
        &[TypeArg::Invariant(str_nn)],
        Nullability::NotNull,
    );
    let mut methods = FxHashMap::default();
    methods.insert(
        MemberId::new(log_tid, write_idx),
        ChangedMethod {
            parameters: vec![None, Some(kt_arr)],
            variadic: Some(true),
            result: None,
        },
    );
    ctx.changed_signatures = Some(Arc::new(ChangedSignatures {
        methods,
        bodies: FxHashMap::default(),
        overloads: Vec::new(),
        followed: FxHashSet::default(),
    }));
    let cand = Candidate::of(&ctx, &member(log_tid, write_idx), Site::Declared).expect("write");
    assert!(cand.varargs);
    assert_eq!(cand.params.len(), 2);
    assert!(matches!(cand.params[1].kind(db.db()), TypeKind::Array(e) if *e == str_nn));
}

#[test]
fn from_declared_handles_top_level_name_without_owner_at_receiver_site() {
    let (db, sf) = setup_kotlin("package p\nfun f(x: Int): Int = x\nfun driver() {}\n");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let ctx = context_for(db.db(), sf, 1, 0);
    let int_ty = bare(db.db(), int_tid, Nullability::NotNull);
    let name = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 0,
    };
    let decl = Declared {
        method_name: SmolStr::new("f"),
        type_params: None,
        params: vec![int_ty],
        result: CandidateResult::declared(int_ty),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        extended: None,
    };
    let cand =
        Candidate::from_declared(&ctx, &name, Site::Receiver(Receiver::written(int_ty)), decl);
    assert!(cand.cls_subst.is_none());
    assert!(cand.dispatch.is_none());
    assert_eq!(cand.params, vec![int_ty]);
    assert_eq!(cand.result.probe(), int_ty);
    assert!(!cand.declared_in_class_file(&ctx));
    assert!(!cand.has_erased_generic_signature(&ctx));
}

#[test]
fn candidate_helper_methods_fixed_arity_takes_arity_and_own_type_params() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Helper {\n\
             public <A, B> void pair(A a, B... bs) {}\n\
             public void fixed(int a, int b) {}\n\
         }\n\
         class Host { void run() {} }",
    );
    let h_tid = resolve_class(db.db(), "p", "Helper");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let pair_idx = member_index_named(db.db(), h_tid, "pair");
    let fixed_idx = member_index_named(db.db(), h_tid, "fixed");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let c_pair = Candidate::of(&ctx, &member(h_tid, pair_idx), Site::Declared).expect("pair");
    assert!(c_pair.is_generic());
    assert!(c_pair.type_args_fit());
    assert_eq!(c_pair.fixed_arity(), 1);
    assert!(!c_pair.takes_arity(0));
    assert!(c_pair.takes_arity(1));
    assert!(c_pair.takes_arity(4));
    let (own_owner, own_len) = c_pair.own_type_params().expect("own");
    assert_eq!(own_len, 2);
    assert_eq!(
        own_owner,
        method_type_param_owner(db.db(), sf.file_id(db.db()), h_tid, pair_idx).expect("m_owner")
    );
    let c_fixed = Candidate::of(&ctx, &member(h_tid, fixed_idx), Site::Declared).expect("fixed");
    assert!(!c_fixed.is_generic());
    assert!(c_fixed.own_type_params().is_none());
    assert_eq!(c_fixed.fixed_arity(), 2);
    assert!(!c_fixed.takes_arity(1) && c_fixed.takes_arity(2) && !c_fixed.takes_arity(3));
}

#[test]
fn new_overload_on_raw_receiver_erases_new_parameters_and_result() {
    let (db, sf) = setup_java(
        "package p;\n\
         import java.util.List;\n\
         class Box<T extends Number> { public T get() { return null; } }\n\
         class Host { void run() {} }",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let get_idx = member_index_named(db.db(), box_tid, "get");
    let ctx = context_for(db.db(), sf, 1, member_index_named(db.db(), host_tid, "run"));
    let str_ty = bare(db.db(), str_tid, Nullability::Unknown);
    let list_str = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let raw_box = bare(db.db(), box_tid, Nullability::NotNull);
    let ov = overload_of(box_tid, get_idx, Some("get"), vec![list_str], false, false);
    let cand = Candidate::new_overload(&ctx, &ov, Site::Receiver(Receiver::written(raw_box)))
        .expect("raw ov");
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::Applied { base, args, .. } if *base == list_tid && args.is_empty())
    );
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == num_tid)
    );
}

#[test]
fn changed_signatures_preserves_throws_and_from_declared_strips_java_nullability() {
    let (db, sf) = setup_java(
        "package p;\n\
         class Safe { public <E extends Exception> void run(int x) throws E {} }\n\
         class Host { <T> void go() {} }",
    );
    let safe_tid = resolve_class(db.db(), "p", "Safe");
    let host_tid = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let run_idx = member_index_named(db.db(), safe_tid, "run");
    let go_idx = member_index_named(db.db(), host_tid, "go");
    let mut ctx = context_for(db.db(), sf, 1, go_idx);
    let long_ty = prim_ty(db.db(), PrimitiveType::Long);
    let mut methods = FxHashMap::default();
    methods.insert(
        MemberId::new(safe_tid, run_idx),
        ChangedMethod {
            parameters: vec![Some(long_ty)],
            variadic: None,
            result: None,
        },
    );
    ctx.changed_signatures = Some(Arc::new(ChangedSignatures {
        methods,
        bodies: FxHashMap::default(),
        overloads: Vec::new(),
        followed: FxHashSet::default(),
    }));
    let c_run = Candidate::of(&ctx, &member(safe_tid, run_idx), Site::Declared).expect("run");
    assert_eq!(
        (c_run.params, c_run.throws, c_run.thrown.len()),
        (vec![long_ty], vec![0], 1)
    );
    let m_owner =
        method_type_param_owner(db.db(), sf.file_id(db.db()), host_tid, go_idx).expect("m_owner");
    let str_nn = bare(db.db(), str_tid, Nullability::NotNull);
    let arr_nn = Type::new(db.db(), TypeKind::Array(str_nn), Nullability::NotNull);
    let tp_nn = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: m_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let decl = Declared {
        method_name: SmolStr::new("go"),
        type_params: Some(make_own_type_params(m_owner, &["T"], vec![vec![]])),
        params: vec![
            str_nn,
            arr_nn,
            tp_nn,
            prim_ty(db.db(), PrimitiveType::Double),
        ],
        result: CandidateResult::declared(unit_ty(db.db())),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        extended: None,
    };
    let c_decl = Candidate::from_declared(&ctx, &member(host_tid, go_idx), Site::Declared, decl);
    assert_eq!(c_decl.params[0].nullability(db.db()), Nullability::Unknown);
    assert_eq!(c_decl.params[1].nullability(db.db()), Nullability::Unknown);
    assert_eq!(c_decl.params[2].nullability(db.db()), Nullability::Unknown);
    assert_eq!(c_decl.params[3].nullability(db.db()), Nullability::NotNull);
}
