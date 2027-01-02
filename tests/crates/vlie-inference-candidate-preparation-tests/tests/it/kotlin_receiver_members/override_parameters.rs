// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `same_override_parameters` in `kotlin_receiver_members`.

use vlie_inference_candidate_preparation::kotlin_receiver_members::same_override_parameters;
use vlie_inference_context::state::{Receiver, Site};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, PrimitiveType, TypeArg};

use crate::common::{
    applied_ty, array_ty, context_for, make_candidate, member_index_named, prim_ty, resolve_class,
};

use super::{candidate_for, setup_db};

#[test]
fn same_override_parameters_handles_arity_mismatch_zero_params_and_simple_types() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class Sample {\n\
             fun zeroA() {}\n\
             fun zeroB() {}\n\
             fun oneInt(x: Int) {}\n\
             fun oneStr(x: String) {}\n\
             fun oneNullableStr(x: String?) {}\n\
             fun two(x: Int, y: String) {}\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 1, 0);
    let sample = resolve_class(db.db(), "p", "Sample");

    let zero_a = candidate_for(
        &ctx,
        sample,
        member_index_named(db.db(), sample, "zeroA"),
        Site::Declared,
    );
    let zero_b = candidate_for(
        &ctx,
        sample,
        member_index_named(db.db(), sample, "zeroB"),
        Site::Declared,
    );
    let one_int = candidate_for(
        &ctx,
        sample,
        member_index_named(db.db(), sample, "oneInt"),
        Site::Declared,
    );
    let one_str = candidate_for(
        &ctx,
        sample,
        member_index_named(db.db(), sample, "oneStr"),
        Site::Declared,
    );
    let one_nstr = candidate_for(
        &ctx,
        sample,
        member_index_named(db.db(), sample, "oneNullableStr"),
        Site::Declared,
    );
    let two = candidate_for(
        &ctx,
        sample,
        member_index_named(db.db(), sample, "two"),
        Site::Declared,
    );

    assert!(same_override_parameters(
        &ctx,
        (&zero_a, &[]),
        (&zero_b, &[])
    ));
    assert!(!same_override_parameters(
        &ctx,
        (&one_int, &one_int.params),
        (&two, &two.params)
    ));
    assert!(!same_override_parameters(
        &ctx,
        (&one_int, &one_int.params),
        (&one_str, &one_str.params)
    ));
    assert!(same_override_parameters(
        &ctx,
        (&one_str, &one_str.params),
        (&one_nstr, &one_nstr.params)
    ));
}

#[test]
fn same_override_parameters_matches_kotlin_and_java_mapped_and_distinguishes_boxed_java_int() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class JavaOverloads {\n\
             public void takeString(String s) {}\n\
             public void takePrimInt(int n) {}\n\
             public void takeBoxedInt(Integer n) {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class KtOverloads {\n\
             fun takeString(s: String) {}\n\
             fun takeInt(n: Int) {}\n\
             fun takeNullableInt(n: Int?) {}\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 1, 0);
    let java_cls = resolve_class(db.db(), "p", "JavaOverloads");
    let kt_cls = resolve_class(db.db(), "p", "KtOverloads");

    let j_str = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "takeString"),
        Site::Declared,
    );
    let k_str = candidate_for(
        &ctx,
        kt_cls,
        member_index_named(db.db(), kt_cls, "takeString"),
        Site::Declared,
    );
    assert!(same_override_parameters(
        &ctx,
        (&k_str, &k_str.params),
        (&j_str, &j_str.params)
    ));

    let j_prim = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "takePrimInt"),
        Site::Declared,
    );
    let j_boxed = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "takeBoxedInt"),
        Site::Declared,
    );
    let k_int = candidate_for(
        &ctx,
        kt_cls,
        member_index_named(db.db(), kt_cls, "takeInt"),
        Site::Declared,
    );
    let k_nint = candidate_for(
        &ctx,
        kt_cls,
        member_index_named(db.db(), kt_cls, "takeNullableInt"),
        Site::Declared,
    );

    // Java `int` vs Java `Integer` have distinct JVM descriptors.
    assert!(!same_override_parameters(
        &ctx,
        (&j_prim, &j_prim.params),
        (&j_boxed, &j_boxed.params)
    ));
    // Kotlin `Int` (non-null) matches Java `int`; Kotlin `Int?` matches Java `Integer`.
    assert!(same_override_parameters(
        &ctx,
        (&k_int, &k_int.params),
        (&j_prim, &j_prim.params)
    ));
    assert!(same_override_parameters(
        &ctx,
        (&k_nint, &k_nint.params),
        (&j_boxed, &j_boxed.params)
    ));
}

#[test]
fn same_override_parameters_matches_kotlin_vararg_against_java_vararg_and_arrays() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class JavaArrays {\n\
             public void strVararg(String... xs) {}\n\
             public void strArray(String[] xs) {}\n\
             public void strSingle(String x) {}\n\
             public void intVararg(int... xs) {}\n\
             public void intArray(int[] xs) {}\n\
             public void boxedIntArray(Integer[] xs) {}\n\
             public void mixed(int head, String... tail) {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class KtVarargs {\n\
             fun strVararg(vararg xs: String) {}\n\
             fun intVararg(vararg xs: Int) {}\n\
             fun mixed(head: Int, vararg tail: String) {}\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 1, 0);
    let java_cls = resolve_class(db.db(), "p", "JavaArrays");
    let kt_cls = resolve_class(db.db(), "p", "KtVarargs");

    let kt_str_v = candidate_for(
        &ctx,
        kt_cls,
        member_index_named(db.db(), kt_cls, "strVararg"),
        Site::Declared,
    );
    let j_str_v = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "strVararg"),
        Site::Declared,
    );
    let j_str_arr = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "strArray"),
        Site::Declared,
    );
    let j_str_one = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "strSingle"),
        Site::Declared,
    );

    assert!(kt_str_v.varargs);
    assert!(same_override_parameters(
        &ctx,
        (&kt_str_v, &kt_str_v.params),
        (&j_str_v, &j_str_v.params)
    ));
    assert!(same_override_parameters(
        &ctx,
        (&kt_str_v, &kt_str_v.params),
        (&j_str_arr, &j_str_arr.params)
    ));
    assert!(!same_override_parameters(
        &ctx,
        (&kt_str_v, &kt_str_v.params),
        (&j_str_one, &j_str_one.params)
    ));

    // Primitive `vararg xs: Int` erases to `int[]`, matching `int...` / `int[]` and NOT `Integer[]`.
    let kt_int_v = candidate_for(
        &ctx,
        kt_cls,
        member_index_named(db.db(), kt_cls, "intVararg"),
        Site::Declared,
    );
    let j_int_v = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "intVararg"),
        Site::Declared,
    );
    let j_int_arr = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "intArray"),
        Site::Declared,
    );
    let j_boxed_arr = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "boxedIntArray"),
        Site::Declared,
    );

    assert!(same_override_parameters(
        &ctx,
        (&kt_int_v, &kt_int_v.params),
        (&j_int_v, &j_int_v.params)
    ));
    assert!(same_override_parameters(
        &ctx,
        (&kt_int_v, &kt_int_v.params),
        (&j_int_arr, &j_int_arr.params)
    ));
    assert!(!same_override_parameters(
        &ctx,
        (&kt_int_v, &kt_int_v.params),
        (&j_boxed_arr, &j_boxed_arr.params)
    ));

    // Mixed fixed + vararg parameters match across Kotlin and Java.
    let kt_mixed = candidate_for(
        &ctx,
        kt_cls,
        member_index_named(db.db(), kt_cls, "mixed"),
        Site::Declared,
    );
    let j_mixed = candidate_for(
        &ctx,
        java_cls,
        member_index_named(db.db(), java_cls, "mixed"),
        Site::Declared,
    );
    assert!(same_override_parameters(
        &ctx,
        (&kt_mixed, &kt_mixed.params),
        (&j_mixed, &j_mixed.params)
    ));
}

#[test]
fn same_override_parameters_handles_generic_vararg_and_local_vararg_candidates() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class JavaGenericArr {\n\
             public void takeIntArray(int[] xs) {}\n\
             public void takeObjArray(Object[] xs) {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class KtGenericVararg<T> {\n\
             fun take(vararg xs: T) {}\n\
         }\n\
         fun caller(x: Int) {\n\
             val local = x\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 1, 0);
    let kt_gen = resolve_class(db.db(), "p", "KtGenericVararg");
    let java_arr = resolve_class(db.db(), "p", "JavaGenericArr");
    let kt_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let recv = applied_ty(
        db.db(),
        kt_gen,
        &[TypeArg::Invariant(kt_int)],
        Nullability::NotNull,
    );
    let kt_take = candidate_for(
        &ctx,
        kt_gen,
        member_index_named(db.db(), kt_gen, "take"),
        Site::Receiver(Receiver::written(recv)),
    );
    let j_prim_arr = candidate_for(
        &ctx,
        java_arr,
        member_index_named(db.db(), java_arr, "takeIntArray"),
        Site::Declared,
    );
    // `KtGenericVararg<Int>.take(vararg xs: T)` has non-primitive declared `T`,
    // so its erased vararg parameter is NOT primitive `int[]`.
    assert!(!same_override_parameters(
        &ctx,
        (&kt_take, &kt_take.params),
        (&j_prim_arr, &j_prim_arr.params)
    ));

    // `ResolvedName::Local` with `varargs = true` skips source param lookup and uses array erasure.
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .expect("local binding")
        .0;
    let prim_int = prim_ty(db.db(), PrimitiveType::Int);
    let int_arr = array_ty(db.db(), prim_int);
    let mut local_cand = make_candidate(
        ResolvedName::Local(binding),
        "localFn",
        vec![int_arr],
        prim_int,
    );
    local_cand.varargs = true;
    assert!(same_override_parameters(
        &ctx,
        (&local_cand, &[int_arr]),
        (&j_prim_arr, &j_prim_arr.params)
    ));
}
