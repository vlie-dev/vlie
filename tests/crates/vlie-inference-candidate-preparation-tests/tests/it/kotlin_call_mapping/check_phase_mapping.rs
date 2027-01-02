// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `map_arguments` (post-typing `MappingMode::Check`): `LastArgument::InOrder` vs
//! `ToLastParameter`, spread validation for arrays/nullable arrays/non-arrays/literals/vars/errors,
//! `record_lowering_facts` `declaration_params`, Java overrides with inherited names/defaults,
//! and parameter-metadata mismatch fallback.

use vlie_inference_candidate_preparation::kotlin_call_mapping::map_arguments;
use vlie_item_tree::LastArgument;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};

use super::{
    find_all_kt_calls, find_kt_call, kotlin_db, kt_array_ty, kt_class_ty, kt_out_array_ty,
    member_candidate, mixed_db, set_spread_inner_ty, top_level_candidate,
};
use crate::common;

#[test]
fn map_arguments_respects_last_argument_in_order_vs_to_last_parameter() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun run(a: Int, b: String = \"d\", fn: () -> Unit) {}\n\
         fun caller() { run(1) {} }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "run");
    assert_eq!(args.len(), 2);

    // With LastArgument::InOrder, the 2nd arg binds to `b` and required `fn` is missing -> false.
    let (_, mut cand_in_order) = top_level_candidate(&ctx, sf, 0);
    assert!(!map_arguments(
        &ctx,
        &mut cand_in_order,
        call,
        &args,
        LastArgument::InOrder,
    ));

    // With LastArgument::ToLastParameter, the 2nd arg binds to `fn` and `b` uses default -> true.
    let (_, mut cand_trailing) = top_level_candidate(&ctx, sf, 0);
    let fn_ty = cand_trailing.params[2];
    let kt_int = ctx.value_type(PrimitiveType::Int);
    assert!(map_arguments(
        &ctx,
        &mut cand_trailing,
        call,
        &args,
        LastArgument::ToLastParameter,
    ));
    assert_eq!(cand_trailing.params, vec![kt_int, fn_ty]);
    assert_eq!(
        cand_trailing
            .kotlin_mapping
            .as_ref()
            .expect("mapping")
            .omitted_defaults,
        1
    );
}

#[test]
fn map_arguments_validates_spread_operands_in_check_mode() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun accept(vararg xs: String) {}\n\
         fun caller(x: Any) {\n\
             accept(*x)\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "accept");
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let arr_non_null = kt_array_ty(db.db(), kt_str, Nullability::NotNull);
    let arr_nullable = kt_array_ty(db.db(), kt_str, Nullability::Nullable);

    // 1. Non-null array -> accepted.
    set_spread_inner_ty(&mut ctx, args[0], InferTy::Resolved(arr_non_null));
    let (_, mut c1) = top_level_candidate(&ctx, sf, 0);
    assert!(map_arguments(
        &ctx,
        &mut c1,
        call,
        &args,
        LastArgument::InOrder
    ));

    // 2. Nullable array -> rejected in Check mode.
    set_spread_inner_ty(&mut ctx, args[0], InferTy::Resolved(arr_nullable));
    let (_, mut c2) = top_level_candidate(&ctx, sf, 0);
    assert!(!map_arguments(
        &ctx,
        &mut c2,
        call,
        &args,
        LastArgument::InOrder
    ));

    // 3. Non-array resolved type (String) -> rejected.
    set_spread_inner_ty(&mut ctx, args[0], InferTy::Resolved(kt_str));
    let (_, mut c3) = top_level_candidate(&ctx, sf, 0);
    assert!(!map_arguments(
        &ctx,
        &mut c3,
        call,
        &args,
        LastArgument::InOrder
    ));

    // 4. Numeric literals -> rejected.
    for lit in [
        InferTy::IntLiteral,
        InferTy::LongLiteral,
        InferTy::FloatLiteral,
        InferTy::DoubleLiteral,
    ] {
        set_spread_inner_ty(&mut ctx, args[0], lit);
        let (_, mut c_lit) = top_level_candidate(&ctx, sf, 0);
        assert!(!map_arguments(
            &ctx,
            &mut c_lit,
            call,
            &args,
            LastArgument::InOrder
        ));
    }

    // 5. Unsolved inference variable -> allowed (not prematurely rejected).
    let fresh = ctx.table.fresh_var();
    set_spread_inner_ty(&mut ctx, args[0], fresh);
    let (_, mut c_var) = top_level_candidate(&ctx, sf, 0);
    assert!(map_arguments(
        &ctx,
        &mut c_var,
        call,
        &args,
        LastArgument::InOrder
    ));

    // 6. Error type -> allowed.
    set_spread_inner_ty(
        &mut ctx,
        args[0],
        InferTy::Resolved(Type::new_error(db.db())),
    );
    let (_, mut c_err) = top_level_candidate(&ctx, sf, 0);
    assert!(map_arguments(
        &ctx,
        &mut c_err,
        call,
        &args,
        LastArgument::InOrder
    ));
}

#[test]
fn map_arguments_populates_declaration_params_when_recording_lowering_facts() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun format(prefix: String = \"\", vararg items: String) {}\n\
         fun caller() {\n\
             format(\"a\", \"b\")\n\
             format(items = arrayOf())\n\
         }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 1, 0);
    let calls = find_all_kt_calls(&ctx, "format");
    assert_eq!(calls.len(), 2);

    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let kt_out_str_arr = kt_out_array_ty(db.db(), kt_str, Nullability::NotNull);

    // With record_lowering_facts == false -> declaration_params is None.
    let (_, mut c_no_facts) = top_level_candidate(&ctx, sf, 0);
    assert!(map_arguments(
        &ctx,
        &mut c_no_facts,
        calls[0].0,
        &calls[0].1,
        LastArgument::InOrder,
    ));
    assert!(
        c_no_facts
            .kotlin_mapping
            .as_ref()
            .expect("mapping")
            .declaration_params
            .is_none()
    );

    // With record_lowering_facts == true -> declaration_params preserves declaration order
    // AND lifts Kotlin vararg element slot to its Kotlin array type!
    ctx.record_lowering_facts = true;
    let (_, mut c_with_facts) = top_level_candidate(&ctx, sf, 0);
    assert!(map_arguments(
        &ctx,
        &mut c_with_facts,
        calls[1].0,
        &calls[1].1,
        LastArgument::InOrder,
    ));
    let mapping = c_with_facts.kotlin_mapping.as_ref().expect("mapping");
    assert_eq!(mapping.omitted_defaults, 1);
    assert!(mapping.varargs);
    assert_eq!(mapping.vararg_element, Some(kt_str));
    assert_eq!(
        mapping.declaration_params.as_deref(),
        Some([kt_str, kt_out_str_arr].as_slice())
    );
    assert_eq!(c_with_facts.params, vec![kt_out_str_arr]);
}

#[test]
fn map_arguments_handles_mixed_positional_spread_and_positional_in_vararg() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun join(vararg parts: String, sep: String = \",\") {}\n\
         fun caller(mid: Array<String>) { join(\"a\", *mid, \"z\", sep = \":\") }\n",
    );
    let mut ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "join");
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let kt_str_arr = kt_array_ty(db.db(), kt_str, Nullability::NotNull);
    let kt_out_str_arr = kt_out_array_ty(db.db(), kt_str, Nullability::NotNull);

    set_spread_inner_ty(&mut ctx, args[1], InferTy::Resolved(kt_str_arr));
    let (_, mut cand) = top_level_candidate(&ctx, sf, 0);
    assert!(map_arguments(
        &ctx,
        &mut cand,
        call,
        &args,
        LastArgument::InOrder,
    ));
    assert_eq!(cand.params, vec![kt_str, kt_out_str_arr, kt_str, kt_str]);
    assert!(!cand.varargs);
}

#[test]
fn map_arguments_zero_vararg_elements_shrinks_params_to_fixed_prefix() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun tag(head: Int, vararg labels: String) {}\n\
         fun caller() { tag(1) }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "tag");
    let (_, mut cand) = top_level_candidate(&ctx, sf, 0);
    let kt_int = ctx.value_type(PrimitiveType::Int);
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    assert!(map_arguments(
        &ctx,
        &mut cand,
        call,
        &args,
        LastArgument::InOrder
    ));
    assert_eq!(cand.params, vec![kt_int]);
    let mapping = cand.kotlin_mapping.as_ref().expect("mapping");
    assert!(mapping.varargs);
    assert_eq!(mapping.vararg_element, Some(kt_str));
}

#[test]
fn map_arguments_java_varargs_checks_spread_and_records_lowering_declaration_params() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class JVar {\n\
               public static void emit(int head, String... rest) {}\n\
           }\n"],
        &["package m\n\
           fun caller(arr: Array<String>) {\n\
               JVar.emit(1)\n\
               JVar.emit(1, \"x\", *arr)\n\
           }\n"],
    );
    let mut ctx = common::context_for(db.db(), kt_sfs[0], 0, 0);
    ctx.record_lowering_facts = true;
    let calls = find_all_kt_calls(&ctx, "emit");
    assert_eq!(calls.len(), 2);

    // 0 vararg elements succeeds and saves original declaration params.
    let (_, mut c0) = member_candidate(&ctx, "m", "JVar", "emit");
    let orig_params = c0.params.clone();
    assert!(map_arguments(
        &ctx,
        &mut c0,
        calls[0].0,
        &calls[0].1,
        LastArgument::InOrder,
    ));
    assert_eq!(c0.params.len(), 1);
    assert!(!c0.varargs);
    let m0 = c0.kotlin_mapping.as_ref().expect("mapping");
    assert!(m0.varargs);
    assert_eq!(
        m0.declaration_params.as_deref(),
        Some(orig_params.as_slice())
    );

    // Non-null spread succeeds.
    let kt_str = kt_class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let arr_ok = kt_array_ty(db.db(), kt_str, Nullability::NotNull);
    set_spread_inner_ty(&mut ctx, calls[1].1[2], InferTy::Resolved(arr_ok));
    let (_, mut c1) = member_candidate(&ctx, "m", "JVar", "emit");
    assert!(map_arguments(
        &ctx,
        &mut c1,
        calls[1].0,
        &calls[1].1,
        LastArgument::InOrder,
    ));
    assert_eq!(c1.params.len(), 3);

    // Nullable spread fails in Check mode for Java varargs.
    let arr_null = kt_array_ty(db.db(), kt_str, Nullability::Nullable);
    set_spread_inner_ty(&mut ctx, calls[1].1[2], InferTy::Resolved(arr_null));
    let (_, mut c2) = member_candidate(&ctx, "m", "JVar", "emit");
    assert!(!map_arguments(
        &ctx,
        &mut c2,
        calls[1].0,
        &calls[1].1,
        LastArgument::InOrder,
    ));

    // Non-array spread fails in Check mode for Java varargs.
    set_spread_inner_ty(&mut ctx, calls[1].1[2], InferTy::IntLiteral);
    let (_, mut c3) = member_candidate(&ctx, "m", "JVar", "emit");
    assert!(!map_arguments(
        &ctx,
        &mut c3,
        calls[1].0,
        &calls[1].1,
        LastArgument::InOrder,
    ));
}

#[test]
fn map_arguments_java_override_allows_inherited_named_args_and_rejects_conflicting_empty_names() {
    let (db, _java_sfs, kt_sfs) = mixed_db(
        &["package m;\n\
           public class JClean implements KClean {\n\
               @Override public void send(String a, int b) {}\n\
           }\n\
           public class JConflict implements KA, KB {\n\
               @Override public void clash(String a) {}\n\
           }\n"],
        &["package m\n\
           interface KClean { fun send(host: String = \"h\", port: Int = 80) }\n\
           interface KA { fun clash(left: String = \"l\") }\n\
           interface KB { fun clash(right: String = \"r\") }\n\
           fun caller(c: JClean, f: JConflict) {\n\
               c.send(port = 443)\n\
               f.clash(left = \"x\")\n\
               f.clash()\n\
           }\n"],
    );
    let ctx = common::context_for(db.db(), kt_sfs[0], 3, 0);

    // Java override with non-empty inherited names accepts named arg and omits defaulted `host`.
    let (send_call, send_args) = find_kt_call(&ctx, "send");
    let (_, mut send_cand) = member_candidate(&ctx, "m", "JClean", "send");
    assert!(map_arguments(
        &ctx,
        &mut send_cand,
        send_call,
        &send_args,
        LastArgument::InOrder,
    ));
    assert_eq!(send_cand.params.len(), 1);
    assert_eq!(
        send_cand
            .kotlin_mapping
            .as_ref()
            .expect("mapping")
            .omitted_defaults,
        1
    );

    // Java override whose inherited parameter names conflicted (all empty) rejects named args,
    // but still permits omitting the inherited default positionally!
    let clash_calls = find_all_kt_calls(&ctx, "clash");
    assert_eq!(clash_calls.len(), 2);
    let (_, mut clash_named) = member_candidate(&ctx, "m", "JConflict", "clash");
    assert!(!map_arguments(
        &ctx,
        &mut clash_named,
        clash_calls[0].0,
        &clash_calls[0].1,
        LastArgument::InOrder,
    ));
    let (_, mut clash_default) = member_candidate(&ctx, "m", "JConflict", "clash");
    assert!(map_arguments(
        &ctx,
        &mut clash_default,
        clash_calls[1].0,
        &clash_calls[1].1,
        LastArgument::InOrder,
    ));
    assert!(clash_default.params.is_empty());
    assert_eq!(
        clash_default
            .kotlin_mapping
            .as_ref()
            .expect("mapping")
            .omitted_defaults,
        1
    );
}

#[test]
fn map_arguments_rejects_candidate_when_metadata_param_length_disagrees_with_signature() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun two(a: Int, b: String) {}\n\
         fun caller() { two(1, \"s\") }\n",
    );
    let ctx = common::context_for(db.db(), sf, 1, 0);
    let (call, args) = find_kt_call(&ctx, "two");
    let (_, mut cand) = top_level_candidate(&ctx, sf, 0);
    // Artificially truncate candidate.params so params.len() != metadata.len().
    cand.params.pop();
    assert!(!map_arguments(
        &ctx,
        &mut cand,
        call,
        &args,
        LastArgument::InOrder
    ));
}
