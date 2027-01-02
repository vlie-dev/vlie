// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exhaustive matrix tests for `map_candidate_arguments`, covering every `CandidateMapping`
//! variant (`Mapped`, `Unmapped`, `NamedArgumentsNotAllowed`, `UnmappedNamedArguments`,
//! `ShapeError`, `NonVarargSpread`, `SpreadOfNullableArray`, `SpreadOfNonArray`) and every
//! `ArgumentMappingError` variant across `call: None`, already-mapped signatures, matched
//! metadata, mismatched metadata fallback, and `parameters: None` Java/function-value paths.

use smol_str::SmolStr;
use vlie_inference_candidate_preparation::kotlin_call_mapping::{
    CandidateMapping, effective_kotlin_parameters, map_candidate_arguments,
};
use vlie_inference_context::state::KotlinArgumentMapping;
use vlie_item_tree::ArgumentMappingError;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};

use super::{
    find_all_kt_calls, find_kt_call, kotlin_db, kt_array_ty, kt_class_ty, kt_out_array_ty,
    member_candidate, mixed_db, set_spread_inner_ty, top_level_candidate,
};
use crate::common;

#[test]
fn map_candidate_arguments_without_call_expr_returns_unmapped_for_fixed_and_varargs() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun fixed(a: Int, b: String) {}\n\
         fun varied(head: Int, vararg rest: String) {}\n\
         fun caller(arr: Array<String>) { varied(1, *arr) }\n",
    );
    let ctx = common::context_for(db.db(), sf, 2, 0);
    let (_, varied_args) = find_kt_call(&ctx, "varied");
    let kt_int = ctx.value_type(PrimitiveType::Int);
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let kt_out_arr = kt_out_array_ty(db.db(), kt_str, Nullability::NotNull);

    // Fixed arity match -> (Unmapped, Some(params)).
    let (_, mut fixed_ok) = top_level_candidate(&ctx, sf, 0);
    let (m_ok, eff_ok) = map_candidate_arguments(&ctx, &mut fixed_ok, None, None, &[], 2);
    assert!(matches!(m_ok, CandidateMapping::Unmapped));
    assert_eq!(eff_ok, Some(vec![kt_int, kt_str]));

    // Fixed arity mismatch -> (Unmapped, None).
    let (_, mut fixed_bad) = top_level_candidate(&ctx, sf, 0);
    let (m_bad, eff_bad) = map_candidate_arguments(&ctx, &mut fixed_bad, None, None, &[], 1);
    assert!(matches!(m_bad, CandidateMapping::Unmapped));
    assert!(eff_bad.is_none());

    // Varargs with `vararg_is_element == true`, arity >= fixed, with spread arg in tail.
    let (var_name, mut var_spread) = top_level_candidate(&ctx, sf, 1);
    let (var_params, var_is_elem) =
        effective_kotlin_parameters(&ctx, &var_name).expect("varied params");
    assert!(var_is_elem);
    let (m_vs, eff_vs) = map_candidate_arguments(
        &ctx,
        &mut var_spread,
        Some((&var_params, var_is_elem)),
        None,
        &varied_args,
        2,
    );
    assert!(matches!(m_vs, CandidateMapping::Unmapped));
    assert_eq!(eff_vs, Some(vec![kt_int, kt_out_arr]));

    // Varargs with arity < fixed -> (Unmapped, None).
    let (_, mut var_short) = top_level_candidate(&ctx, sf, 1);
    let (m_short, eff_short) = map_candidate_arguments(&ctx, &mut var_short, None, None, &[], 0);
    assert!(matches!(m_short, CandidateMapping::Unmapped));
    assert!(eff_short.is_none());

    // Varargs with empty params defensive edge -> (Unmapped, None).
    let (_, mut var_empty) = top_level_candidate(&ctx, sf, 1);
    var_empty.params.clear();
    let (m_empty, eff_empty) = map_candidate_arguments(&ctx, &mut var_empty, None, None, &[], 0);
    assert!(matches!(m_empty, CandidateMapping::Unmapped));
    assert!(eff_empty.is_none());
}

#[test]
fn map_candidate_arguments_short_circuits_when_signature_already_has_kotlin_mapping() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun f(a: Int, b: String = \"d\") {}\n\
         fun caller() { f(1) }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "f");
    let kt_int = ctx.value_type(PrimitiveType::Int);

    let (_, mut cand) = top_level_candidate(&ctx, sf, 0);
    cand.params = vec![kt_int];
    cand.kotlin_mapping = Some(KotlinArgumentMapping {
        omitted_defaults: 1,
        varargs: false,
        vararg_element: None,
        declaration_params: None,
    });

    // Matching arity returns (Mapped, Some(params)).
    let (m_match, eff_match) = map_candidate_arguments(&ctx, &mut cand, None, Some(call), &args, 1);
    assert!(matches!(m_match, CandidateMapping::Mapped));
    assert_eq!(eff_match, Some(vec![kt_int]));

    // Different arity returns (Mapped, None).
    let (m_diff, eff_diff) = map_candidate_arguments(&ctx, &mut cand, None, Some(call), &args, 2);
    assert!(matches!(m_diff, CandidateMapping::Mapped));
    assert!(eff_diff.is_none());
}

#[test]
fn map_candidate_arguments_reports_every_argument_mapping_error_variant() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun tri(a: Int, b: String, c: () -> Unit) {}\n\
         fun empty() {}\n\
         fun varFn(vararg fns: () -> Unit) {}\n\
         fun caller() {\n\
             tri(b = \"x\", 1, {})\n\
             tri(nope = 1, b = \"x\", c = {})\n\
             tri(1, a = 2, c = {})\n\
             tri(1, \"x\", {}, 99)\n\
             tri(1, \"x\", {}) {}\n\
             tri(a = 1, c = {})\n\
             empty() {}\n\
             varFn {}\n\
         }\n",
    );
    let ctx = common::context_for(db.db(), sf, 3, 0);
    let tri_calls = find_all_kt_calls(&ctx, "tri");
    assert_eq!(tri_calls.len(), 6);
    let (empty_call, empty_args) = find_kt_call(&ctx, "empty");
    let (var_call, var_args) = find_kt_call(&ctx, "varFn");

    let (tri_name, _) = top_level_candidate(&ctx, sf, 0);
    let (tri_params, tri_elem) = effective_kotlin_parameters(&ctx, &tri_name).expect("tri params");
    let (empty_name, _) = top_level_candidate(&ctx, sf, 1);
    let (empty_params, empty_elem) =
        effective_kotlin_parameters(&ctx, &empty_name).expect("empty params");
    let (var_name, _) = top_level_candidate(&ctx, sf, 2);
    let (var_params, var_elem) = effective_kotlin_parameters(&ctx, &var_name).expect("var params");

    // 1. MixingNamedAndPositional { arg_index: 1 }
    let (_, mut c0) = top_level_candidate(&ctx, sf, 0);
    let (m0, e0) = map_candidate_arguments(
        &ctx,
        &mut c0,
        Some((&tri_params, tri_elem)),
        Some(tri_calls[0].0),
        &tri_calls[0].1,
        tri_calls[0].1.len(),
    );
    assert!(e0.is_none());
    assert!(matches!(
        m0,
        CandidateMapping::ShapeError(ArgumentMappingError::MixingNamedAndPositional {
            arg_index: 1
        })
    ));

    // 2. UnknownNamedArgument { arg_index: 0, name: "nope" }
    let (_, mut c1) = top_level_candidate(&ctx, sf, 0);
    let (m1, _) = map_candidate_arguments(
        &ctx,
        &mut c1,
        Some((&tri_params, tri_elem)),
        Some(tri_calls[1].0),
        &tri_calls[1].1,
        tri_calls[1].1.len(),
    );
    assert!(matches!(
        m1,
        CandidateMapping::ShapeError(ArgumentMappingError::UnknownNamedArgument { arg_index: 0, ref name })
            if name.as_str() == "nope"
    ));

    // 3. ArgumentPassedTwice { arg_index: 1, name: "a" }
    let (_, mut c2) = top_level_candidate(&ctx, sf, 0);
    let (m2, _) = map_candidate_arguments(
        &ctx,
        &mut c2,
        Some((&tri_params, tri_elem)),
        Some(tri_calls[2].0),
        &tri_calls[2].1,
        tri_calls[2].1.len(),
    );
    assert!(matches!(
        m2,
        CandidateMapping::ShapeError(ArgumentMappingError::ArgumentPassedTwice { arg_index: 1, ref name })
            if name.as_str() == "a"
    ));

    // 4. TooManyArguments { arg_index: 3 }
    let (_, mut c3) = top_level_candidate(&ctx, sf, 0);
    let (m3, _) = map_candidate_arguments(
        &ctx,
        &mut c3,
        Some((&tri_params, tri_elem)),
        Some(tri_calls[3].0),
        &tri_calls[3].1,
        tri_calls[3].1.len(),
    );
    assert!(matches!(
        m3,
        CandidateMapping::ShapeError(ArgumentMappingError::TooManyArguments { arg_index: 3 })
    ));

    // 5. TrailingLambdaAlreadyBound { arg_index: 3, name: "c" }
    let (_, mut c4) = top_level_candidate(&ctx, sf, 0);
    let (m4, _) = map_candidate_arguments(
        &ctx,
        &mut c4,
        Some((&tri_params, tri_elem)),
        Some(tri_calls[4].0),
        &tri_calls[4].1,
        tri_calls[4].1.len(),
    );
    assert!(matches!(
        m4,
        CandidateMapping::ShapeError(ArgumentMappingError::TrailingLambdaAlreadyBound { arg_index: 3, ref name })
            if name.as_str() == "c"
    ));

    // 6. NoValueForParameter { param_index: 1, name: "b" }
    let (_, mut c5) = top_level_candidate(&ctx, sf, 0);
    let (m5, _) = map_candidate_arguments(
        &ctx,
        &mut c5,
        Some((&tri_params, tri_elem)),
        Some(tri_calls[5].0),
        &tri_calls[5].1,
        tri_calls[5].1.len(),
    );
    assert!(matches!(
        m5,
        CandidateMapping::ShapeError(ArgumentMappingError::NoValueForParameter { param_index: 1, ref name })
            if name.as_str() == "b"
    ));

    // 7. Trailing lambda on 0-param function -> TooManyArguments { arg_index: 0 }
    let (_, mut c_empty) = top_level_candidate(&ctx, sf, 1);
    let (m_empty, _) = map_candidate_arguments(
        &ctx,
        &mut c_empty,
        Some((&empty_params, empty_elem)),
        Some(empty_call),
        &empty_args,
        empty_args.len(),
    );
    assert!(matches!(
        m_empty,
        CandidateMapping::ShapeError(ArgumentMappingError::TooManyArguments { arg_index: 0 })
    ));

    // 8. VarargOutsideParentheses { arg_index: 0, name: "fns" }
    let (_, mut c_var) = top_level_candidate(&ctx, sf, 2);
    let (m_var, _) = map_candidate_arguments(
        &ctx,
        &mut c_var,
        Some((&var_params, var_elem)),
        Some(var_call),
        &var_args,
        var_args.len(),
    );
    assert!(matches!(
        m_var,
        CandidateMapping::ShapeError(ArgumentMappingError::VarargOutsideParentheses { arg_index: 0, ref name })
            if name.as_str() == "fns"
    ));
}

#[test]
fn map_candidate_arguments_reports_exact_spread_error_variants() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun sink(head: Int, vararg rest: String) {}\n\
         fun caller(x: Any) {\n\
             sink(*x, \"ok\")\n\
             sink(1, *x)\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 1, 0);
    let calls = find_all_kt_calls(&ctx, "sink");
    assert_eq!(calls.len(), 2);
    let (name, _) = top_level_candidate(&ctx, sf, 0);
    let (params, is_elem) = effective_kotlin_parameters(&ctx, &name).expect("params");
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);

    // 1. Spread on non-vararg slot 0 -> NonVarargSpread { arg_index: 0 }.
    let (_, mut c0) = top_level_candidate(&ctx, sf, 0);
    let (m0, e0) = map_candidate_arguments(
        &ctx,
        &mut c0,
        Some((&params, is_elem)),
        Some(calls[0].0),
        &calls[0].1,
        calls[0].1.len(),
    );
    assert!(e0.is_none());
    assert!(matches!(
        m0,
        CandidateMapping::NonVarargSpread { arg_index: 0 }
    ));

    // 2. Spread of nullable array at slot 1 -> SpreadOfNullableArray { arg_index: 1 }.
    let nullable_arr = kt_array_ty(db.db(), kt_str, Nullability::Nullable);
    set_spread_inner_ty(&mut ctx, calls[1].1[1], InferTy::Resolved(nullable_arr));
    let (_, mut c1) = top_level_candidate(&ctx, sf, 0);
    let (m1, e1) = map_candidate_arguments(
        &ctx,
        &mut c1,
        Some((&params, is_elem)),
        Some(calls[1].0),
        &calls[1].1,
        calls[1].1.len(),
    );
    assert!(e1.is_none());
    assert!(matches!(
        m1,
        CandidateMapping::SpreadOfNullableArray { arg_index: 1 }
    ));

    // 3. Spread of non-array resolved type -> SpreadOfNonArray.
    set_spread_inner_ty(&mut ctx, calls[1].1[1], InferTy::Resolved(kt_str));
    let (_, mut c2) = top_level_candidate(&ctx, sf, 0);
    let (m2, e2) = map_candidate_arguments(
        &ctx,
        &mut c2,
        Some((&params, is_elem)),
        Some(calls[1].0),
        &calls[1].1,
        calls[1].1.len(),
    );
    assert!(e2.is_none());
    assert!(matches!(m2, CandidateMapping::SpreadOfNonArray));

    // 4. Spread of literal -> SpreadOfNonArray.
    set_spread_inner_ty(&mut ctx, calls[1].1[1], InferTy::DoubleLiteral);
    let (_, mut c3) = top_level_candidate(&ctx, sf, 0);
    let (m3, _) = map_candidate_arguments(
        &ctx,
        &mut c3,
        Some((&params, is_elem)),
        Some(calls[1].0),
        &calls[1].1,
        calls[1].1.len(),
    );
    assert!(matches!(m3, CandidateMapping::SpreadOfNonArray));

    // 5. Spread of non-null array -> Mapped with Kotlin array expected type at slot 1.
    let ok_arr = kt_array_ty(db.db(), kt_str, Nullability::NotNull);
    set_spread_inner_ty(&mut ctx, calls[1].1[1], InferTy::Resolved(ok_arr));
    let (_, mut c4) = top_level_candidate(&ctx, sf, 0);
    let (m4, e4) = map_candidate_arguments(
        &ctx,
        &mut c4,
        Some((&params, is_elem)),
        Some(calls[1].0),
        &calls[1].1,
        calls[1].1.len(),
    );
    assert!(matches!(m4, CandidateMapping::Mapped));
    let kt_int = ctx.value_type(PrimitiveType::Int);
    let kt_out_arr = kt_out_array_ty(db.db(), kt_str, Nullability::NotNull);
    assert_eq!(e4, Some(vec![kt_int, kt_out_arr]));

    // 6. Spread of Error type or unsolved InferTy::Var -> Mapped (does not spuriously reject).
    set_spread_inner_ty(
        &mut ctx,
        calls[1].1[1],
        InferTy::Resolved(Type::new_error(db.db())),
    );
    let (_, mut c5) = top_level_candidate(&ctx, sf, 0);
    let (m5, _) = map_candidate_arguments(
        &ctx,
        &mut c5,
        Some((&params, is_elem)),
        Some(calls[1].0),
        &calls[1].1,
        calls[1].1.len(),
    );
    assert!(matches!(m5, CandidateMapping::Mapped));

    let var_ty = ctx.table.fresh_var();
    set_spread_inner_ty(&mut ctx, calls[1].1[1], var_ty);
    let (_, mut c6) = top_level_candidate(&ctx, sf, 0);
    let (m6, _) = map_candidate_arguments(
        &ctx,
        &mut c6,
        Some((&params, is_elem)),
        Some(calls[1].0),
        &calls[1].1,
        calls[1].1.len(),
    );
    assert!(matches!(m6, CandidateMapping::Mapped));
}

#[test]
fn map_candidate_arguments_handles_mismatched_metadata_length_defensive_fallback() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class JHost {\n\
               public static void pair(int a, String b) {}\n\
           }\n"],
        &["package m\n\
           fun ktPair(a: Int, b: String) {}\n\
           fun caller() {\n\
               JHost.pair(1, b = \"s\")\n\
               JHost.pair(1, \"s\")\n\
               ktPair(1, b = \"s\")\n\
               ktPair(1, \"s\")\n\
           }\n"],
    );
    let ctx = common::context_for(db.db(), kt_sfs[0], 1, 0);
    let (kt_name, _) = top_level_candidate(&ctx, kt_sfs[0], 0);
    let (kt_params, _) = effective_kotlin_parameters(&ctx, &kt_name).expect("ktPair params");
    // Pass a 1-element slice for a 2-param signature to trigger the length-mismatch fallback.
    let short_slice = &kt_params[..1];

    let j_calls = find_all_kt_calls(&ctx, "pair");
    let k_calls = find_all_kt_calls(&ctx, "ktPair");

    // 1. Java candidate + named arg at index 1 -> NamedArgumentsNotAllowed { arg_index: 1 }.
    let (_, mut j_named) = member_candidate(&ctx, "m", "JHost", "pair");
    let (mj_n, ej_n) = map_candidate_arguments(
        &ctx,
        &mut j_named,
        Some((short_slice, false)),
        Some(j_calls[0].0),
        &j_calls[0].1,
        j_calls[0].1.len(),
    );
    assert!(ej_n.is_none());
    assert!(matches!(
        mj_n,
        CandidateMapping::NamedArgumentsNotAllowed { arg_index: 1 }
    ));

    // 2. Java candidate + positional args -> (Unmapped, Some(params)).
    let (_, mut j_pos) = member_candidate(&ctx, "m", "JHost", "pair");
    let (mj_p, ej_p) = map_candidate_arguments(
        &ctx,
        &mut j_pos,
        Some((short_slice, false)),
        Some(j_calls[1].0),
        &j_calls[1].1,
        j_calls[1].1.len(),
    );
    assert!(matches!(mj_p, CandidateMapping::Unmapped));
    assert_eq!(ej_p.as_ref().map(Vec::len), Some(2));

    // 3. Kotlin candidate + named arg -> UnmappedNamedArguments.
    let (_, mut k_named) = top_level_candidate(&ctx, kt_sfs[0], 0);
    let (mk_n, ek_n) = map_candidate_arguments(
        &ctx,
        &mut k_named,
        Some((short_slice, true)),
        Some(k_calls[0].0),
        &k_calls[0].1,
        k_calls[0].1.len(),
    );
    assert!(ek_n.is_none());
    assert!(matches!(mk_n, CandidateMapping::UnmappedNamedArguments));

    // 4. Kotlin candidate + positional args -> (Unmapped, Some(params)).
    let (_, mut k_pos) = top_level_candidate(&ctx, kt_sfs[0], 0);
    let (mk_p, ek_p) = map_candidate_arguments(
        &ctx,
        &mut k_pos,
        Some((short_slice, true)),
        Some(k_calls[1].0),
        &k_calls[1].1,
        k_calls[1].1.len(),
    );
    assert!(matches!(mk_p, CandidateMapping::Unmapped));
    assert_eq!(ek_p.as_ref().map(Vec::len), Some(2));
}

#[test]
fn map_candidate_arguments_without_parameters_covers_java_and_kotlin_fixed_and_varargs() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class JApi {\n\
               public static void fixed(int a, String b) {}\n\
               public static void varied(int head, String... rest) {}\n\
           }\n"],
        &["package m\n\
           fun ktFn(a: Int, b: String) {}\n\
           fun caller(x: Any) {\n\
               JApi.fixed(a = 1, b = \"s\")\n\
               ktFn(a = 1, b = \"s\")\n\
               JApi.fixed(1)\n\
               JApi.fixed(1, \"s\", 3)\n\
               JApi.fixed(*x, \"s\")\n\
               JApi.fixed(1, \"s\")\n\
               JApi.varied()\n\
               JApi.varied(*x, \"a\")\n\
               JApi.varied(1, *x)\n\
           }\n"],
    );
    let mut ctx = common::context_for(db.db(), kt_sfs[0], 1, 0);
    ctx.record_lowering_facts = true;
    let fixed_calls = find_all_kt_calls(&ctx, "fixed");
    let varied_calls = find_all_kt_calls(&ctx, "varied");
    let (kt_call, kt_args) = find_kt_call(&ctx, "ktFn");
    assert_eq!(fixed_calls.len(), 5);
    assert_eq!(varied_calls.len(), 3);

    // 1. Java named arg with parameters: None -> NamedArgumentsNotAllowed { arg_index: 0 }.
    let (_, mut j_named) = member_candidate(&ctx, "m", "JApi", "fixed");
    let (m, _) = map_candidate_arguments(
        &ctx,
        &mut j_named,
        None,
        Some(fixed_calls[0].0),
        &fixed_calls[0].1,
        fixed_calls[0].1.len(),
    );
    assert!(matches!(
        m,
        CandidateMapping::NamedArgumentsNotAllowed { arg_index: 0 }
    ));

    // 2. Non-Java named arg with parameters: None -> UnmappedNamedArguments.
    let (_, mut k_named) = top_level_candidate(&ctx, kt_sfs[0], 0);
    let (m, _) = map_candidate_arguments(
        &ctx,
        &mut k_named,
        None,
        Some(kt_call),
        &kt_args,
        kt_args.len(),
    );
    assert!(matches!(m, CandidateMapping::UnmappedNamedArguments));

    // 3. Non-vararg too few args -> NoValueForParameter { param_index: 1, name: "" }.
    let (_, mut j_few) = member_candidate(&ctx, "m", "JApi", "fixed");
    let (m, _) = map_candidate_arguments(
        &ctx,
        &mut j_few,
        None,
        Some(fixed_calls[1].0),
        &fixed_calls[1].1,
        fixed_calls[1].1.len(),
    );
    assert!(matches!(
        m,
        CandidateMapping::ShapeError(ArgumentMappingError::NoValueForParameter { param_index: 1, ref name })
            if *name == SmolStr::default()
    ));

    // 4. Non-vararg too many args -> TooManyArguments { arg_index: 2 }.
    let (_, mut j_many) = member_candidate(&ctx, "m", "JApi", "fixed");
    let (m, _) = map_candidate_arguments(
        &ctx,
        &mut j_many,
        None,
        Some(fixed_calls[2].0),
        &fixed_calls[2].1,
        fixed_calls[2].1.len(),
    );
    assert!(matches!(
        m,
        CandidateMapping::ShapeError(ArgumentMappingError::TooManyArguments { arg_index: 2 })
    ));

    // 5. Non-vararg spread -> NonVarargSpread { arg_index: 0 }.
    let (_, mut j_spread) = member_candidate(&ctx, "m", "JApi", "fixed");
    let (m, _) = map_candidate_arguments(
        &ctx,
        &mut j_spread,
        None,
        Some(fixed_calls[3].0),
        &fixed_calls[3].1,
        fixed_calls[3].1.len(),
    );
    assert!(matches!(
        m,
        CandidateMapping::NonVarargSpread { arg_index: 0 }
    ));

    // 6. Non-vararg exact positional -> (Mapped, Some(params)).
    let (_, mut j_ok) = member_candidate(&ctx, "m", "JApi", "fixed");
    let (m, eff) = map_candidate_arguments(
        &ctx,
        &mut j_ok,
        None,
        Some(fixed_calls[4].0),
        &fixed_calls[4].1,
        fixed_calls[4].1.len(),
    );
    assert!(matches!(m, CandidateMapping::Mapped));
    assert_eq!(eff.as_ref().map(Vec::len), Some(2));

    // 7. Vararg arity < fixed -> NoValueForParameter { param_index: 0, name: "" }.
    let (_, mut v_short) = member_candidate(&ctx, "m", "JApi", "varied");
    let (m, _) = map_candidate_arguments(
        &ctx,
        &mut v_short,
        None,
        Some(varied_calls[0].0),
        &varied_calls[0].1,
        varied_calls[0].1.len(),
    );
    assert!(matches!(
        m,
        CandidateMapping::ShapeError(ArgumentMappingError::NoValueForParameter { param_index: 0, ref name })
            if name.is_empty()
    ));

    // 8. Vararg spread on fixed index 0 -> NonVarargSpread { arg_index: 0 }.
    let (_, mut v_fixed_spread) = member_candidate(&ctx, "m", "JApi", "varied");
    let (m, _) = map_candidate_arguments(
        &ctx,
        &mut v_fixed_spread,
        None,
        Some(varied_calls[1].0),
        &varied_calls[1].1,
        varied_calls[1].1.len(),
    );
    assert!(matches!(
        m,
        CandidateMapping::NonVarargSpread { arg_index: 0 }
    ));

    // 9. Vararg spread on tail: nullable -> SpreadOfNullableArray; non-array -> SpreadOfNonArray; valid -> Mapped!
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    set_spread_inner_ty(
        &mut ctx,
        varied_calls[2].1[1],
        InferTy::Resolved(kt_array_ty(db.db(), kt_str, Nullability::Nullable)),
    );
    let (_, mut v_null) = member_candidate(&ctx, "m", "JApi", "varied");
    let (m, _) = map_candidate_arguments(
        &ctx,
        &mut v_null,
        None,
        Some(varied_calls[2].0),
        &varied_calls[2].1,
        varied_calls[2].1.len(),
    );
    assert!(matches!(
        m,
        CandidateMapping::SpreadOfNullableArray { arg_index: 1 }
    ));

    set_spread_inner_ty(&mut ctx, varied_calls[2].1[1], InferTy::IntLiteral);
    let (_, mut v_non_arr) = member_candidate(&ctx, "m", "JApi", "varied");
    let (m, _) = map_candidate_arguments(
        &ctx,
        &mut v_non_arr,
        None,
        Some(varied_calls[2].0),
        &varied_calls[2].1,
        varied_calls[2].1.len(),
    );
    assert!(matches!(m, CandidateMapping::SpreadOfNonArray));

    set_spread_inner_ty(
        &mut ctx,
        varied_calls[2].1[1],
        InferTy::Resolved(kt_array_ty(db.db(), kt_str, Nullability::NotNull)),
    );
    let (_, mut v_ok) = member_candidate(&ctx, "m", "JApi", "varied");
    let orig_decl_params = v_ok.params.clone();
    let (m, eff) = map_candidate_arguments(
        &ctx,
        &mut v_ok,
        None,
        Some(varied_calls[2].0),
        &varied_calls[2].1,
        varied_calls[2].1.len(),
    );
    assert!(matches!(m, CandidateMapping::Mapped));
    assert_eq!(eff.as_ref().map(Vec::len), Some(2));
    assert!(!v_ok.varargs);
    let mapping = v_ok
        .kotlin_mapping
        .as_ref()
        .expect("expected vararg mapping");
    assert!(mapping.varargs);
    assert_eq!(
        mapping.declaration_params.as_deref(),
        Some(orig_decl_params.as_slice())
    );
}

#[test]
fn map_candidate_arguments_java_override_with_all_empty_inherited_names_returns_named_not_allowed()
{
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class JClash implements KA, KB {\n\
               @Override public void clash(String a) {}\n\
           }\n"],
        &["package m\n\
           interface KA { fun clash(left: String = \"l\") }\n\
           interface KB { fun clash(right: String = \"r\") }\n\
           fun caller(c: JClash) { c.clash(left = \"x\") }\n"],
    );
    let ctx = common::context_for(db.db(), kt_sfs[0], 2, 0);
    let (call, args) = find_kt_call(&ctx, "clash");
    let (name, mut cand) = member_candidate(&ctx, "m", "JClash", "clash");
    let (params, is_elem) =
        effective_kotlin_parameters(&ctx, &name).expect("expected inherited default metadata");
    assert!(params.iter().all(|p| p.name.is_empty()));

    let (outcome, effective) = map_candidate_arguments(
        &ctx,
        &mut cand,
        Some((&params, is_elem)),
        Some(call),
        &args,
        args.len(),
    );
    assert!(effective.is_none());
    assert!(matches!(
        outcome,
        CandidateMapping::NamedArgumentsNotAllowed { arg_index: 0 }
    ));
}

#[test]
fn map_candidate_arguments_respects_kotlin_source_vararg_array_element_type() {
    let (db, sf) = kotlin_db(
        "package m\n\
         fun caller(a: Array<String>) { sink(a) }\n\
         fun sink(vararg items: Array<String>) {}\n",
    );
    let ctx = common::context_for(db.db(), sf, 0, 0);
    let (call, args) = find_kt_call(&ctx, "sink");
    let str_ty = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let arr_str = kt_array_ty(db.db(), str_ty, Nullability::NotNull);

    // Real Kotlin source `fun sink(vararg items: Array<String>)` supplies `vararg_is_element == true`,
    // so `map_candidate_arguments` must keep `Array<String>` as the element type and never unwrap it
    // a second time to `String` (both with `call: Some(call)` and `call: None`).
    let (sink_name, mut cand) = top_level_candidate(&ctx, sf, 1);
    let (params, is_elem) = effective_kotlin_parameters(&ctx, &sink_name).expect("sink params");
    assert!(is_elem);

    let (outcome, effective) = map_candidate_arguments(
        &ctx,
        &mut cand,
        Some((&params, is_elem)),
        Some(call),
        &args,
        args.len(),
    );
    assert!(matches!(outcome, CandidateMapping::Mapped));
    assert_eq!(effective, Some(vec![arr_str]));
    let mapping = cand
        .kotlin_mapping
        .as_ref()
        .expect("expected vararg mapping");
    assert_eq!(mapping.vararg_element, Some(arr_str));

    let (_, mut cand_unmapped) = top_level_candidate(&ctx, sf, 1);
    let (outcome_unmapped, effective_unmapped) = map_candidate_arguments(
        &ctx,
        &mut cand_unmapped,
        Some((&params, is_elem)),
        None,
        &args,
        args.len(),
    );
    assert!(matches!(outcome_unmapped, CandidateMapping::Unmapped));
    assert_eq!(effective_unmapped, Some(vec![arr_str]));
}

#[test]
fn map_candidate_arguments_keeps_local_function_vararg_array_element_without_double_unwrapping() {
    use vlie_inference_candidate_preparation::function_value_candidate::CandidateFunctionValueOps as _;
    use vlie_inference_context::state::Candidate;
    use vlie_name_resolution::ResolvedName;

    let (db, sf) = kotlin_db(
        "package m\n\
         fun caller(a: Array<String>) {\n\
             fun localSink(vararg items: Array<String>) {}\n\
             localSink(a)\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 0, 0);
    let (call, args) = find_kt_call(&ctx, "localSink");
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name.as_str() == "localSink")
        .expect("expected localSink binding")
        .0;
    let str_ty = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let arr_str = kt_array_ty(db.db(), str_ty, Nullability::NotNull);
    let out_arr_of_arr_str = kt_out_array_ty(db.db(), arr_str, Nullability::NotNull);
    let unit_ty = ctx.unit_type();
    let local_fn_ty = common::fn_ty(db.db(), None, &[out_arr_of_arr_str], unit_ty, false);
    ctx.binding_types
        .insert(binding, InferTy::Resolved(local_fn_ty));

    let name = ResolvedName::Local(binding);
    let mut cand = Candidate::function_value(&ctx, &name, local_fn_ty).expect("local candidate");
    assert!(cand.varargs);
    assert_eq!(cand.params, vec![arr_str]);

    let (params, is_elem) = effective_kotlin_parameters(&ctx, &name).expect("local params");
    assert!(is_elem);

    let (outcome, effective) = map_candidate_arguments(
        &ctx,
        &mut cand,
        Some((&params, is_elem)),
        Some(call),
        &args,
        args.len(),
    );
    assert!(matches!(outcome, CandidateMapping::Mapped));
    assert_eq!(effective, Some(vec![arr_str]));
    let mapping = cand.kotlin_mapping.as_ref().expect("vararg mapping");
    assert_eq!(mapping.vararg_element, Some(arr_str));
}
