// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `apply_expected_argument_mapping` (pre-typing `MappingMode::Expected`):
//! explicit type-argument count validation on functions vs constructors, positional/named
//! reordering, omitted defaults, trailing lambdas, varargs positional/named/spread expected
//! types without post-typing spread validation, and Java callee handling.

use vlie_inference_candidate_preparation::kotlin_call_mapping::apply_expected_argument_mapping;
use vlie_item_tree::CONSTRUCTOR_NAME;
use vlie_type_model::{InferTy, Nullability, PrimitiveType};

use super::{
    find_all_kt_calls, find_kt_call, kotlin_db, kt_class_ty, kt_out_array_ty, member_candidate,
    mixed_db, set_spread_inner_ty, top_level_candidate,
};
use crate::common;

#[test]
fn apply_expected_rejects_mismatched_explicit_type_arg_count_on_functions_but_allows_matching() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun <T> genericOne(x: T) {}\n\
         fun plainOne(x: Int) {}\n\
         fun caller() {\n\
             genericOne<String>(\"ok\")\n\
             genericOne<String, Int>(\"tooMany\")\n\
             plainOne<String>(1)\n\
         }\n",
    );
    let ctx = common::context_for(db.db(), sf, 2, 0);
    let gen_calls = find_all_kt_calls(&ctx, "genericOne");
    assert_eq!(gen_calls.len(), 2);

    // Matching explicit type arg count (1 == 1) succeeds.
    let (_, mut cand_ok) = top_level_candidate(&ctx, sf, 0);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut cand_ok,
        gen_calls[0].0,
        &gen_calls[0].1,
    ));

    // Too many explicit type args (2 != 1) fails without mutating candidate.
    let (_, mut cand_bad) = top_level_candidate(&ctx, sf, 0);
    let original_len = cand_bad.params.len();
    assert!(!apply_expected_argument_mapping(
        &ctx,
        &mut cand_bad,
        gen_calls[1].0,
        &gen_calls[1].1,
    ));
    assert_eq!(cand_bad.params.len(), original_len);
    assert!(cand_bad.kotlin_mapping.is_none());

    // Explicit type args on a non-generic function are rejected.
    let (plain_call, plain_args) = find_kt_call(&ctx, "plainOne");
    let (_, mut plain_cand) = top_level_candidate(&ctx, sf, 1);
    assert!(!apply_expected_argument_mapping(
        &ctx,
        &mut plain_cand,
        plain_call,
        &plain_args,
    ));
}

#[test]
fn apply_expected_bypasses_function_type_arg_count_check_for_constructors() {
    let (db, sf) = kotlin_db(
        "package k\n\
         class Box<T>(val item: T, val label: String = \"box\")\n\
         fun caller() { Box<String>(label = \"hi\", item = \"v\") }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "Box");
    let (_, mut ctor) = member_candidate(&ctx, "k", "Box", CONSTRUCTOR_NAME);
    assert_eq!(ctor.method_name.as_str(), CONSTRUCTOR_NAME);
    assert!(apply_expected_argument_mapping(
        &ctx, &mut ctor, call, &args
    ));
    let mapping = ctor
        .kotlin_mapping
        .as_ref()
        .expect("expected reordered mapping");
    assert_eq!(mapping.omitted_defaults, 0);
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    assert_eq!(ctor.params[0], kt_str);
}

#[test]
fn apply_expected_reorders_named_arguments_and_omits_defaults() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun configure(host: String = \"localhost\", port: Int = 80, tls: Boolean = false) {}\n\
         fun caller() {\n\
             configure(tls = true, host = \"example.com\")\n\
             configure()\n\
             configure(\"a\", 443, true)\n\
         }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let calls = find_all_kt_calls(&ctx, "configure");
    assert_eq!(calls.len(), 3);

    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let kt_bool = ctx.value_type(PrimitiveType::Boolean);

    // 1. Reordered named args omitting `port`: params become [Boolean, String], omitted_defaults = 1.
    let (_, mut c0) = top_level_candidate(&ctx, sf, 0);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut c0,
        calls[0].0,
        &calls[0].1
    ));
    assert_eq!(c0.params, vec![kt_bool, kt_str]);
    let m0 = c0.kotlin_mapping.as_ref().expect("expected kotlin_mapping");
    assert_eq!(m0.omitted_defaults, 1);
    assert!(!m0.varargs);

    // 2. All defaults omitted: params become empty, omitted_defaults = 3.
    let (_, mut c1) = top_level_candidate(&ctx, sf, 0);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut c1,
        calls[1].0,
        &calls[1].1
    ));
    assert!(c1.params.is_empty());
    let m1 = c1.kotlin_mapping.as_ref().expect("expected kotlin_mapping");
    assert_eq!(m1.omitted_defaults, 3);

    // 3. All positional in order: ordered_plain fast path keeps kotlin_mapping None!
    let (_, mut c2) = top_level_candidate(&ctx, sf, 0);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut c2,
        calls[2].0,
        &calls[2].1
    ));
    assert_eq!(c2.params.len(), 3);
    assert!(c2.kotlin_mapping.is_none());
}

#[test]
fn apply_expected_maps_trailing_lambda_to_last_parameter_across_omitted_defaults() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun build(name: String, retries: Int = 3, block: (Int) -> String) {}\n\
         fun caller() {\n\
             build(\"job\") { \"ok\" }\n\
         }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "build");
    assert_eq!(args.len(), 2);
    let (_, mut cand) = top_level_candidate(&ctx, sf, 0);
    let expected_block_ty = cand.params[2];
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);

    assert!(apply_expected_argument_mapping(
        &ctx, &mut cand, call, &args
    ));
    assert_eq!(cand.params, vec![kt_str, expected_block_ty]);
    let mapping = cand.kotlin_mapping.as_ref().expect("expected mapping");
    assert_eq!(mapping.omitted_defaults, 1);
}

#[test]
fn apply_expected_supplies_element_and_array_types_for_vararg_positional_named_and_spread() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun collectStr(vararg xs: String) {}\n\
         fun collectInt(vararg ns: Int) {}\n\
         fun caller(arr: Array<String>, nums: IntArray, bad: Int) {\n\
             collectStr(\"a\", \"b\")\n\
             collectStr(xs = arr)\n\
             collectStr(*arr)\n\
             collectStr(*bad)\n\
             collectInt(1, 2)\n\
             collectInt(*nums)\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 2, 0);
    let str_calls = find_all_kt_calls(&ctx, "collectStr");
    let int_calls = find_all_kt_calls(&ctx, "collectInt");
    assert_eq!(str_calls.len(), 4);
    assert_eq!(int_calls.len(), 2);

    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let kt_out_str_arr = kt_out_array_ty(db.db(), kt_str, Nullability::NotNull);
    let kt_int = ctx.value_type(PrimitiveType::Int);
    let kt_int_arr = kt_class_ty(db.db(), "kotlin", "IntArray", Nullability::NotNull);

    // 1. Positional strings -> element type `String` for each.
    let (_, mut s0) = top_level_candidate(&ctx, sf, 0);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut s0,
        str_calls[0].0,
        &str_calls[0].1
    ));
    assert_eq!(s0.params, vec![kt_str, kt_str]);
    assert!(!s0.varargs);
    assert_eq!(
        s0.kotlin_mapping.as_ref().expect("mapping").vararg_element,
        Some(kt_str)
    );

    // 2. Named vararg -> Kotlin array expected type `Array<out String>`.
    let (_, mut s1) = top_level_candidate(&ctx, sf, 0);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut s1,
        str_calls[1].0,
        &str_calls[1].1
    ));
    assert_eq!(s1.params, vec![kt_out_str_arr]);

    // 3. Spread -> Kotlin array expected type `Array<out String>`.
    let (_, mut s2) = top_level_candidate(&ctx, sf, 0);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut s2,
        str_calls[2].0,
        &str_calls[2].1
    ));
    assert_eq!(s2.params, vec![kt_out_str_arr]);

    // 4. Spread of non-array (`bad: Int`) STILL succeeds in Expected mode (spread check is Check-only!).
    set_spread_inner_ty(&mut ctx, str_calls[3].1[0], InferTy::Resolved(kt_int));
    let (_, mut s3) = top_level_candidate(&ctx, sf, 0);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut s3,
        str_calls[3].0,
        &str_calls[3].1
    ));
    assert_eq!(s3.params, vec![kt_out_str_arr]);

    // 5. Primitive vararg positional -> `Int` element type.
    let (_, mut i0) = top_level_candidate(&ctx, sf, 1);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut i0,
        int_calls[0].0,
        &int_calls[0].1
    ));
    assert_eq!(i0.params, vec![kt_int, kt_int]);

    // 6. Primitive vararg spread -> `IntArray` expected type.
    let (_, mut i1) = top_level_candidate(&ctx, sf, 1);
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut i1,
        int_calls[1].0,
        &int_calls[1].1
    ));
    assert_eq!(i1.params, vec![kt_int_arr]);
}

#[test]
fn apply_expected_rejects_spread_to_non_vararg_parameter_and_shape_errors() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun pair(a: Int, b: String) {}\n\
         fun caller(xs: IntArray) {\n\
             pair(*xs, \"s\")\n\
             pair(unknown = 1, b = \"s\")\n\
             pair(1, a = 2)\n\
             pair(1, \"s\", 3)\n\
             pair(1)\n\
             pair(b = \"s\", 1)\n\
         }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let calls = find_all_kt_calls(&ctx, "pair");
    assert_eq!(calls.len(), 6);

    for (idx, (call, args)) in calls.iter().enumerate() {
        let (_, mut cand) = top_level_candidate(&ctx, sf, 0);
        assert!(
            !apply_expected_argument_mapping(&ctx, &mut cand, *call, args),
            "expected call #{idx} to be rejected"
        );
    }
}

#[test]
fn apply_expected_supports_mixed_positional_and_in_position_named_arguments() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun triple(a: Int, b: String, c: Boolean) {}\n\
         fun caller() { triple(a = 1, \"mid\", c = true) }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "triple");
    let (_, mut cand) = top_level_candidate(&ctx, sf, 0);
    assert!(apply_expected_argument_mapping(
        &ctx, &mut cand, call, &args
    ));
    assert_eq!(cand.params.len(), 3);
    assert!(cand.kotlin_mapping.is_none());
}

#[test]
fn apply_expected_handles_non_trailing_vararg_with_named_suffix() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun join(vararg parts: String, sep: String = \",\") {}\n\
         fun caller() { join(\"a\", \"b\", sep = \"-\") }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "join");
    let (_, mut cand) = top_level_candidate(&ctx, sf, 0);
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    assert!(apply_expected_argument_mapping(
        &ctx, &mut cand, call, &args
    ));
    assert_eq!(cand.params, vec![kt_str, kt_str, kt_str]);
    let mapping = cand
        .kotlin_mapping
        .as_ref()
        .expect("expected vararg mapping");
    assert!(mapping.varargs);
    assert_eq!(mapping.omitted_defaults, 0);
    assert_eq!(mapping.vararg_element, Some(kt_str));
}

#[test]
fn apply_expected_handles_java_plain_and_varargs_callees() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class JApi {\n\
               public static void fixed(int a, String b) {}\n\
               public static void varied(int head, String... rest) {}\n\
           }\n"],
        &["package m\n\
           fun caller(arr: Array<String>) {\n\
               JApi.fixed(1, \"ok\")\n\
               JApi.fixed(a = 1, b = \"no\")\n\
               JApi.fixed(1)\n\
               JApi.varied(1, \"a\", \"b\")\n\
               JApi.varied(1, *arr)\n\
               JApi.varied(*arr, \"a\")\n\
           }\n"],
    );
    let ctx = common::context_for(db.db(), kt_sfs[0], 0, 0);
    let fixed_calls = find_all_kt_calls(&ctx, "fixed");
    let varied_calls = find_all_kt_calls(&ctx, "varied");
    assert_eq!(fixed_calls.len(), 3);
    assert_eq!(varied_calls.len(), 3);

    // Java fixed: positional ok, named rejected, wrong arity rejected.
    let (_, mut f0) = member_candidate(&ctx, "m", "JApi", "fixed");
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut f0,
        fixed_calls[0].0,
        &fixed_calls[0].1,
    ));
    let (_, mut f1) = member_candidate(&ctx, "m", "JApi", "fixed");
    assert!(!apply_expected_argument_mapping(
        &ctx,
        &mut f1,
        fixed_calls[1].0,
        &fixed_calls[1].1,
    ));
    let (_, mut f2) = member_candidate(&ctx, "m", "JApi", "fixed");
    assert!(!apply_expected_argument_mapping(
        &ctx,
        &mut f2,
        fixed_calls[2].0,
        &fixed_calls[2].1,
    ));

    // Java varargs: positional expanded, spread gets Kotlin array expected type, spread on fixed rejected.
    let (_, mut v0) = member_candidate(&ctx, "m", "JApi", "varied");
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut v0,
        varied_calls[0].0,
        &varied_calls[0].1,
    ));
    assert_eq!(v0.params.len(), 3);
    assert!(!v0.varargs);
    assert!(v0.kotlin_mapping.as_ref().expect("mapping").varargs);

    let (_, mut v1) = member_candidate(&ctx, "m", "JApi", "varied");
    assert!(apply_expected_argument_mapping(
        &ctx,
        &mut v1,
        varied_calls[1].0,
        &varied_calls[1].1,
    ));
    assert_eq!(v1.params.len(), 2);

    let (_, mut v2) = member_candidate(&ctx, "m", "JApi", "varied");
    assert!(!apply_expected_argument_mapping(
        &ctx,
        &mut v2,
        varied_calls[2].0,
        &varied_calls[2].1,
    ));
}
