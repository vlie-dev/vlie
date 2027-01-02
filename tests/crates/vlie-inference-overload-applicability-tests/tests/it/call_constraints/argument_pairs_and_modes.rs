// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `argument_pairs`, `single_vararg_binds_array`,
//! `completion_mode`, `retry_for`, `solve` compatibility constraints,
//! `Solution::types_or_error`, and `Influence::reaches`.

use vlie_hir_queries::ExprId;
use vlie_inference_constraints::CompletionMode;
use vlie_inference_context::context::Invocation;
use vlie_inference_overload_applicability::call_constraints::{
    Influence, Problem, Retry, Solution, argument_pairs, completion_mode, retry_for,
    single_vararg_binds_array, solve,
};
use vlie_salsa::TypeId;
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeKind};

use super::{
    body_exprs, ext_fn_ty, fn_ty, inv, japp, java_ctx, java_db, jcls, kcls, kotlin_ctx, kotlin_db,
    suspend_fn_ty, tparam,
};
use crate::common::{array_ty, prim_ty, resolve_class};

fn empty_solution<'db>(types: Vec<Option<Type<'db>>>) -> Solution<'db> {
    let n = types.len();
    Solution {
        types,
        informed: vec![false; n],
        inconsistent: false,
        violates_declared_bound: false,
        declared_bound_violations: Vec::new(),
        denotable: vec![true; n],
        mismatched_argument: None,
        unsettled: false,
        pcla_bounds: Vec::new(),
        pcla_substitutions: Vec::new(),
        nested: Vec::new(),
        inputs: vec![None; n],
        resolutions: vec![None; n],
        influence: Influence::default(),
        target_irreducible: false,
        target_contradicted: false,
        completed_partially: false,
        unchecked_conversion: false,
        nested_unchecked: Vec::new(),
    }
}

fn make_invocation<'db>(
    owner: TypeId<'db>,
    unchecked_args: Vec<(ExprId<'db>, Type<'db>)>,
    unchecked_bound: bool,
) -> Invocation<'db> {
    Invocation {
        polymorphic_signature: false,
        member: (owner, 0),
        vararg_element: None,
        method_type_params: None,
        signature_parameters: None,
        signature_result: None,
        unchecked_args,
        unchecked_bound,
    }
}

#[test]
fn argument_pairs_fixed_exact_match_zips_in_order() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let n = jcls(db, "java.lang", "Number");
    let o = jcls(db, "java.lang", "Object");

    assert_eq!(
        argument_pairs(&ctx, &[o, n], &[s, i], false),
        vec![(o, s), (n, i)]
    );
}

#[test]
fn argument_pairs_fixed_empty_params_and_args() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let s = jcls(db, "java.lang", "String");

    assert!(argument_pairs(&ctx, &[], &[], false).is_empty());
    assert!(argument_pairs(&ctx, &[], &[s], false).is_empty());
    assert!(argument_pairs(&ctx, &[s], &[], false).is_empty());
}

#[test]
fn argument_pairs_fixed_truncates_when_arities_differ() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let o = jcls(db, "java.lang", "Object");

    assert_eq!(argument_pairs(&ctx, &[o, i, s], &[s], false), vec![(o, s)]);
    assert_eq!(argument_pairs(&ctx, &[o], &[s, i], false), vec![(o, s)]);
}

#[test]
fn argument_pairs_varargs_zero_trailing_arguments() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let s = jcls(db, "java.lang", "String");
    let o_arr = array_ty(db, jcls(db, "java.lang", "Object"));

    assert_eq!(argument_pairs(&ctx, &[s, o_arr], &[s], true), vec![(s, s)]);
    assert!(argument_pairs(&ctx, &[o_arr], &[], true).is_empty());
}

#[test]
fn argument_pairs_varargs_expands_multiple_elements() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let n = jcls(db, "java.lang", "Number");
    let o = jcls(db, "java.lang", "Object");
    let o_arr = array_ty(db, o);

    assert_eq!(
        argument_pairs(&ctx, &[s, o_arr], &[s, i, n], true),
        vec![(s, s), (o, i), (o, n)]
    );
}

#[test]
fn argument_pairs_varargs_single_non_array_expands_to_element() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let s = jcls(db, "java.lang", "String");
    let o = jcls(db, "java.lang", "Object");
    let o_arr = array_ty(db, o);

    assert_eq!(argument_pairs(&ctx, &[o_arr], &[s], true), vec![(o, s)]);
}

#[test]
fn argument_pairs_varargs_single_matching_array_binds_whole_array() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let s_arr = array_ty(db, jcls(db, "java.lang", "String"));
    let o_arr = array_ty(db, jcls(db, "java.lang", "Object"));
    let int_arr = array_ty(db, prim_ty(db, PrimitiveType::Int));

    assert_eq!(
        argument_pairs(&ctx, &[o_arr], &[s_arr], true),
        vec![(o_arr, s_arr)]
    );
    assert_eq!(
        argument_pairs(&ctx, &[int_arr], &[int_arr], true),
        vec![(int_arr, int_arr)]
    );
}

#[test]
fn argument_pairs_varargs_single_mismatched_primitive_array_expands_to_element() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let o = jcls(db, "java.lang", "Object");
    let o_arr = array_ty(db, o);
    let byte_arr = array_ty(db, prim_ty(db, PrimitiveType::Byte));
    let int_arr = array_ty(db, prim_ty(db, PrimitiveType::Int));
    let p_long = prim_ty(db, PrimitiveType::Long);
    let long_arr = array_ty(db, p_long);

    assert_eq!(
        argument_pairs(&ctx, &[o_arr], &[byte_arr], true),
        vec![(o, byte_arr)]
    );
    assert_eq!(
        argument_pairs(&ctx, &[long_arr], &[int_arr], true),
        vec![(p_long, int_arr)]
    );
}

#[test]
fn argument_pairs_varargs_two_arrays_both_expand_to_element() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let o = jcls(db, "java.lang", "Object");
    let s_arr = array_ty(db, jcls(db, "java.lang", "String"));
    let o_arr = array_ty(db, o);

    assert_eq!(
        argument_pairs(&ctx, &[o_arr], &[s_arr, s_arr], true),
        vec![(o, s_arr), (o, s_arr)]
    );
}

#[test]
fn argument_pairs_varargs_edge_cases_empty_params_and_non_array_last() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let o = jcls(db, "java.lang", "Object");

    assert!(argument_pairs(&ctx, &[], &[s], true).is_empty());
    assert_eq!(argument_pairs(&ctx, &[o, s], &[s, i], true), vec![(o, s)]);
    assert_eq!(
        argument_pairs(&ctx, &[o, i, array_ty(db, s)], &[s], true),
        vec![(o, s)]
    );
}

#[test]
fn argument_pairs_kotlin_trailing_lambda_binds_last_param_with_omitted_defaults() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let b = kcls(db, "kotlin", "Boolean");
    let lam = fn_ty(db, &[s], i);

    assert_eq!(
        argument_pairs(&ctx, &[s, b, lam], &[lam], false),
        vec![(lam, lam)]
    );
    assert_eq!(
        argument_pairs(&ctx, &[s, b, i, lam], &[s, lam], false),
        vec![(s, s), (lam, lam)]
    );
}

#[test]
fn argument_pairs_kotlin_trailing_lambda_only_triggers_when_shorter_and_non_vararg() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let b = kcls(db, "kotlin", "Boolean");
    let lam = fn_ty(db, &[s], i);
    let lam_arr = array_ty(db, lam);

    assert_eq!(
        argument_pairs(&ctx, &[s, b, lam], &[s, b, lam], false),
        vec![(s, s), (b, b), (lam, lam)]
    );
    assert_eq!(
        argument_pairs(&ctx, &[s, b, lam], &[s], false),
        vec![(s, s)]
    );
    assert_eq!(
        argument_pairs(&ctx, &[s, b, lam_arr], &[lam], true),
        vec![(s, lam)]
    );
}

#[test]
fn argument_pairs_java_does_not_shift_trailing_lambda_and_drops_bare_type_param_fn() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let tp0 = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let fn_iface = japp(db, "java.util.function", "Function", &[inv(s), inv(i)]);
    let lam = fn_ty(db, &[s], i);

    assert_eq!(
        argument_pairs(&ctx, &[tp0, s], &[lam, s], false),
        vec![(s, s)]
    );
    assert_eq!(
        argument_pairs(&ctx, &[fn_iface], &[lam], false),
        vec![(fn_iface, lam)]
    );
    assert_eq!(argument_pairs(&ctx, &[tp0], &[s], false), vec![(tp0, s)]);
    assert_eq!(
        argument_pairs(&ctx, &[lam], &[lam], false),
        vec![(lam, lam)]
    );
    assert_eq!(
        argument_pairs(&ctx, &[s, fn_iface], &[lam], false),
        vec![(s, lam)]
    );
}

#[test]
fn argument_pairs_kotlin_keeps_bare_type_param_with_function_argument() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let tp0 = tparam(db, owner, 0, Nullability::NotNull);
    let lam = fn_ty(db, &[], kcls(db, "kotlin", "String"));

    assert_eq!(
        argument_pairs(&ctx, &[tp0], &[lam], false),
        vec![(tp0, lam)]
    );
}

#[test]
fn argument_pairs_java_varargs_drops_bare_type_param_function_elements() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let tp0 = tparam(db, owner, 0, Nullability::Unknown);
    let tp_arr = array_ty(db, tp0);
    let s = jcls(db, "java.lang", "String");
    let lam = fn_ty(db, &[], s);

    assert_eq!(
        argument_pairs(&ctx, &[tp_arr], &[s, lam], true),
        vec![(tp0, s)]
    );
}

#[test]
fn single_vararg_binds_array_rejects_non_arrays() {
    let (_db_owner, _sf) = java_db();
    let db = _db_owner.db();
    let s = jcls(db, "java.lang", "String");
    let o = jcls(db, "java.lang", "Object");
    let o_arr = array_ty(db, o);
    let err = Type::new_error(db);

    assert!(!single_vararg_binds_array(db, s, o_arr));
    assert!(!single_vararg_binds_array(db, o_arr, o));
    assert!(!single_vararg_binds_array(db, s, o));
    assert!(!single_vararg_binds_array(db, err, o_arr));
    assert!(!single_vararg_binds_array(db, o_arr, err));
}

#[test]
fn single_vararg_binds_array_reference_arrays_match() {
    let (_db_owner, _sf) = java_db();
    let db = _db_owner.db();
    let owner = resolve_class(db, "test", "Helper");
    let tp0 = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let n = jcls(db, "java.lang", "Number");
    let o = jcls(db, "java.lang", "Object");

    assert!(single_vararg_binds_array(
        db,
        array_ty(db, s),
        array_ty(db, s)
    ));
    assert!(single_vararg_binds_array(
        db,
        array_ty(db, s),
        array_ty(db, o)
    ));
    assert!(single_vararg_binds_array(
        db,
        array_ty(db, i),
        array_ty(db, n)
    ));
    assert!(single_vararg_binds_array(
        db,
        array_ty(db, s),
        array_ty(db, tp0)
    ));
    assert!(single_vararg_binds_array(
        db,
        array_ty(db, tp0),
        array_ty(db, o)
    ));
}

#[test]
fn single_vararg_binds_array_primitive_matching_and_mismatching() {
    let (_db_owner, _sf) = java_db();
    let db = _db_owner.db();
    let owner = resolve_class(db, "test", "Helper");
    let tp0 = tparam(db, owner, 0, Nullability::Unknown);
    let o = jcls(db, "java.lang", "Object");
    let boxed_int = jcls(db, "java.lang", "Integer");
    let p_byte = prim_ty(db, PrimitiveType::Byte);
    let p_int = prim_ty(db, PrimitiveType::Int);
    let p_long = prim_ty(db, PrimitiveType::Long);
    let p_bool = prim_ty(db, PrimitiveType::Boolean);

    assert!(single_vararg_binds_array(
        db,
        array_ty(db, p_int),
        array_ty(db, p_int)
    ));
    assert!(single_vararg_binds_array(
        db,
        array_ty(db, p_byte),
        array_ty(db, p_byte)
    ));
    assert!(single_vararg_binds_array(
        db,
        array_ty(db, p_bool),
        array_ty(db, p_bool)
    ));

    assert!(!single_vararg_binds_array(
        db,
        array_ty(db, p_byte),
        array_ty(db, o)
    ));
    assert!(!single_vararg_binds_array(
        db,
        array_ty(db, p_byte),
        array_ty(db, tp0)
    ));
    assert!(!single_vararg_binds_array(
        db,
        array_ty(db, p_byte),
        array_ty(db, p_int)
    ));
    assert!(!single_vararg_binds_array(
        db,
        array_ty(db, p_int),
        array_ty(db, p_long)
    ));
    assert!(!single_vararg_binds_array(
        db,
        array_ty(db, o),
        array_ty(db, p_int)
    ));
    assert!(!single_vararg_binds_array(
        db,
        array_ty(db, boxed_int),
        array_ty(db, p_int)
    ));
    assert!(!single_vararg_binds_array(
        db,
        array_ty(db, tp0),
        array_ty(db, p_int)
    ));
}

#[test]
fn single_vararg_binds_array_multidimensional_arrays() {
    let (_db_owner, _sf) = java_db();
    let db = _db_owner.db();
    let s1 = array_ty(db, jcls(db, "java.lang", "String"));
    let s2 = array_ty(db, s1);
    let s3 = array_ty(db, s2);
    let o1 = array_ty(db, jcls(db, "java.lang", "Object"));
    let o2 = array_ty(db, o1);
    let o3 = array_ty(db, o2);
    let i1 = array_ty(db, prim_ty(db, PrimitiveType::Int));
    let i2 = array_ty(db, i1);
    let l2 = array_ty(db, array_ty(db, prim_ty(db, PrimitiveType::Long)));

    assert!(single_vararg_binds_array(db, s2, s2));
    assert!(single_vararg_binds_array(db, s2, o2));
    assert!(single_vararg_binds_array(db, s3, o3));
    assert!(single_vararg_binds_array(db, i2, i2));
    assert!(single_vararg_binds_array(db, i2, o1));

    assert!(!single_vararg_binds_array(db, s1, s2));
    assert!(!single_vararg_binds_array(db, o1, s2));
    assert!(!single_vararg_binds_array(db, s2, o3));
    assert!(!single_vararg_binds_array(db, i1, i2));
    assert!(!single_vararg_binds_array(db, i2, l2));
    assert!(!single_vararg_binds_array(db, i2, o2));
}

#[test]
fn single_vararg_binds_array_multidim_allows_error_infer_var_and_type_param_elements() {
    let (_db_owner, _sf) = java_db();
    let db = _db_owner.db();
    let owner = resolve_class(db, "test", "Helper");
    let s2 = array_ty(db, array_ty(db, jcls(db, "java.lang", "String")));
    let i2 = array_ty(db, array_ty(db, prim_ty(db, PrimitiveType::Int)));

    let err_arr = array_ty(db, Type::new_error(db));
    let iv_arr = array_ty(
        db,
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(1),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        ),
    );
    let tp_arr = array_ty(db, tparam(db, owner, 0, Nullability::Unknown));

    for elem_arr in [err_arr, iv_arr, tp_arr] {
        assert!(single_vararg_binds_array(db, elem_arr, s2));
        assert!(single_vararg_binds_array(db, elem_arr, i2));
    }
}

#[test]
fn single_vararg_binds_array_all_eight_primitives_self_match_and_cross_mismatch() {
    let (_db_owner, _sf) = java_db();
    let db = _db_owner.db();
    let all = [
        PrimitiveType::Boolean,
        PrimitiveType::Byte,
        PrimitiveType::Short,
        PrimitiveType::Char,
        PrimitiveType::Int,
        PrimitiveType::Long,
        PrimitiveType::Float,
        PrimitiveType::Double,
    ];
    for (idx_a, &pa) in all.iter().enumerate() {
        for (idx_b, &pb) in all.iter().enumerate() {
            let a = array_ty(db, prim_ty(db, pa));
            let b = array_ty(db, prim_ty(db, pb));
            assert_eq!(
                single_vararg_binds_array(db, a, b),
                idx_a == idx_b,
                "mismatch for {pa:?}[] vs {pb:?}[]"
            );
        }
    }
}

#[test]
fn single_vararg_binds_array_nested_type_param_and_primitive_matrix() {
    let (_db_owner, _sf) = java_db();
    let db = _db_owner.db();
    let owner = resolve_class(db, "test", "Helper");
    let tp0 = tparam(db, owner, 0, Nullability::Unknown);
    let tp_2d = array_ty(db, array_ty(db, tp0));
    let int_2d = array_ty(db, array_ty(db, prim_ty(db, PrimitiveType::Int)));
    let dbl_2d = array_ty(db, array_ty(db, prim_ty(db, PrimitiveType::Double)));
    let tp_3d = array_ty(db, tp_2d);
    let int_3d = array_ty(db, int_2d);

    assert!(!single_vararg_binds_array(db, int_2d, tp_2d));
    assert!(!single_vararg_binds_array(db, tp_2d, int_2d));
    assert!(single_vararg_binds_array(db, tp_2d, tp_2d));
    assert!(!single_vararg_binds_array(db, int_2d, dbl_2d));
    assert!(!single_vararg_binds_array(db, int_3d, tp_3d));
    assert!(single_vararg_binds_array(db, int_3d, tp_2d));
}

#[test]
fn completion_mode_standalone_is_always_full() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let e0 = body_exprs(&ctx)[0];
    let s = jcls(db, "java.lang", "String");
    let err = Type::new_error(db);

    assert_eq!(completion_mode(&ctx, e0, None), CompletionMode::Full);
    assert_eq!(completion_mode(&ctx, e0, Some(s)), CompletionMode::Full);
    assert_eq!(completion_mode(&ctx, e0, Some(err)), CompletionMode::Full);
}

#[test]
fn completion_mode_call_argument_without_proper_target_is_applicability() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    let e0 = body_exprs(&ctx)[0];
    ctx.call_arguments.insert(e0);

    let err = Type::new_error(db);
    let err_box = japp(db, "test", "Box", &[inv(err)]);
    let postponed = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(7),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let postponed_box = japp(db, "test", "Box", &[inv(postponed)]);

    for target in [
        None,
        Some(err),
        Some(err_box),
        Some(postponed),
        Some(postponed_box),
    ] {
        assert_eq!(
            completion_mode(&ctx, e0, target),
            CompletionMode::Applicability
        );
    }
}

#[test]
fn completion_mode_call_argument_with_proper_target_is_full() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    let e0 = body_exprs(&ctx)[0];
    ctx.call_arguments.insert(e0);

    let s = jcls(db, "java.lang", "String");
    let s_box = japp(db, "test", "Box", &[inv(s)]);

    assert_eq!(completion_mode(&ctx, e0, Some(s)), CompletionMode::Full);
    assert_eq!(completion_mode(&ctx, e0, Some(s_box)), CompletionMode::Full);
}

#[test]
fn completion_mode_lambda_result_mirrors_argument_position() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    let e0 = body_exprs(&ctx)[0];
    ctx.lambda_results.insert(e0);

    let s = jcls(db, "java.lang", "String");
    let err = Type::new_error(db);

    assert_eq!(
        completion_mode(&ctx, e0, None),
        CompletionMode::Applicability
    );
    assert_eq!(
        completion_mode(&ctx, e0, Some(err)),
        CompletionMode::Applicability
    );
    assert_eq!(completion_mode(&ctx, e0, Some(s)), CompletionMode::Full);
}

#[test]
fn completion_mode_receiver_overrides_argument_and_lambda_result() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let (e0, e1) = (exprs[0], exprs[1]);

    ctx.call_arguments.insert(e0);
    ctx.call_receivers.insert(e0);
    assert_eq!(completion_mode(&ctx, e0, None), CompletionMode::Full);

    ctx.lambda_results.insert(e1);
    ctx.call_receivers.insert(e1);
    assert_eq!(completion_mode(&ctx, e1, None), CompletionMode::Full);
}

#[test]
fn completion_mode_unchecked_and_checked_invocations() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let (e0, e1, e2, e3) = (exprs[0], exprs[1], exprs[2], exprs[3]);
    let owner = resolve_class(db, "test", "Helper");
    let s = jcls(db, "java.lang", "String");

    for expr in [e0, e1, e2, e3] {
        ctx.call_arguments.insert(expr);
    }
    ctx.unchecked_reduction_invocations.insert(e0);
    ctx.in_progress
        .invocations
        .insert(e1, make_invocation(owner, Vec::new(), true));
    ctx.in_progress
        .invocations
        .insert(e2, make_invocation(owner, vec![(e0, s)], false));
    ctx.in_progress
        .invocations
        .insert(e3, make_invocation(owner, Vec::new(), false));

    assert_eq!(completion_mode(&ctx, e0, None), CompletionMode::Full);
    assert_eq!(completion_mode(&ctx, e1, None), CompletionMode::Full);
    assert_eq!(completion_mode(&ctx, e2, None), CompletionMode::Full);
    assert_eq!(
        completion_mode(&ctx, e3, None),
        CompletionMode::Applicability
    );
}

#[test]
fn completion_mode_kotlin_and_invocation_var_targets() {
    let (_kdb_owner, ksf) = kotlin_db();
    let kdb = _kdb_owner.db();
    let mut kctx = kotlin_ctx(kdb, ksf);
    let ke0 = body_exprs(&kctx)[0];
    let ks = kcls(kdb, "kotlin", "String");

    kctx.call_arguments.insert(ke0);
    assert_eq!(
        completion_mode(&kctx, ke0, None),
        CompletionMode::Applicability
    );
    assert_eq!(completion_mode(&kctx, ke0, Some(ks)), CompletionMode::Full);
    kctx.call_receivers.insert(ke0);
    assert_eq!(completion_mode(&kctx, ke0, None), CompletionMode::Full);

    let (_jdb_owner, jsf) = java_db();
    let jdb = _jdb_owner.db();
    let mut jctx = java_ctx(jdb, jsf);
    let je0 = body_exprs(&jctx)[0];
    jctx.call_arguments.insert(je0);
    let inv_var = Type::new(
        jdb,
        TypeKind::InferVar {
            id: InferVarId::new(11),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let builder_var = Type::new(
        jdb,
        TypeKind::InferVar {
            id: InferVarId::new(12),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    // Neither an invocation inference variable nor a builder receiver variable is a proper target type.
    assert_eq!(
        completion_mode(&jctx, je0, Some(inv_var)),
        CompletionMode::Applicability
    );
    assert_eq!(
        completion_mode(&jctx, je0, Some(builder_var)),
        CompletionMode::Applicability
    );
}

#[test]
fn retry_for_java_argument_and_lambda_result_returns_never() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let (e0, e1, e2) = (exprs[0], exprs[1], exprs[2]);

    assert_eq!(retry_for(&ctx, e0), Retry::WithoutTarget);
    ctx.call_arguments.insert(e1);
    assert_eq!(retry_for(&ctx, e1), Retry::Never);
    ctx.lambda_results.insert(e2);
    assert_eq!(retry_for(&ctx, e2), Retry::Never);
}

#[test]
fn retry_for_java_receiver_overrides_argument_and_lambda_result() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let (e0, e1) = (exprs[0], exprs[1]);

    ctx.call_arguments.insert(e0);
    ctx.call_receivers.insert(e0);
    assert_eq!(retry_for(&ctx, e0), Retry::WithoutTarget);

    ctx.lambda_results.insert(e1);
    ctx.call_receivers.insert(e1);
    assert_eq!(retry_for(&ctx, e1), Retry::WithoutTarget);
}

#[test]
fn retry_for_kotlin_always_returns_without_target() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let mut ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let (e0, e1, e2) = (exprs[0], exprs[1], exprs[2]);

    ctx.call_arguments.insert(e1);
    ctx.lambda_results.insert(e2);

    assert_eq!(retry_for(&ctx, e0), Retry::WithoutTarget);
    assert_eq!(retry_for(&ctx, e1), Retry::WithoutTarget);
    assert_eq!(retry_for(&ctx, e2), Retry::WithoutTarget);
}

#[test]
fn solve_applies_compatible_constraints_across_argument_and_target_sources() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let cs = jcls(db, "java.lang", "CharSequence");
    let t0 = tparam(db, owner, 0, Nullability::Unknown);

    // Compatible argument + return target constraints solve T = String consistently.
    let ok = solve(
        &ctx,
        &Problem {
            call: None,
            owner,
            declared_bounds: vec![vec![]],
            pairs: vec![(t0, s)],
            return_target: Some((t0, cs)),
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(!ok.inconsistent);
    assert_eq!(ok.types, vec![Some(s)]);

    // Incompatible argument pairs (`Box<Integer>` and `Box<String>` for `Box<T>`) mark inconsistent.
    let box_t = japp(db, "test", "Box", &[inv(t0)]);
    let bad = solve(
        &ctx,
        &Problem {
            call: None,
            owner,
            declared_bounds: vec![vec![]],
            pairs: vec![
                (box_t, japp(db, "test", "Box", &[inv(i)])),
                (box_t, japp(db, "test", "Box", &[inv(s)])),
            ],
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert!(bad.inconsistent);
}

#[test]
fn solution_types_or_error_maps_none_to_error_and_keeps_some() {
    let (_db_owner, _sf) = java_db();
    let db = _db_owner.db();
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let err = Type::new_error(db);

    assert_eq!(
        empty_solution(vec![Some(s), Some(i)]).types_or_error(db),
        vec![s, i]
    );
    assert_eq!(
        empty_solution(vec![Some(s), None, Some(i), None]).types_or_error(db),
        vec![s, err, i, err]
    );
    assert_eq!(
        empty_solution(vec![None, None]).types_or_error(db),
        vec![err, err]
    );
    assert!(empty_solution(Vec::new()).types_or_error(db).is_empty());
}

#[test]
fn influence_reaches_reflexive_direct_transitive_and_missing_keys() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let (e0, e1) = (exprs[0], exprs[1]);

    let empty = Influence::default();
    assert!(empty.reaches((None, 0), (None, 0)));
    assert!(empty.reaches((Some(e0), 2), (Some(e0), 2)));
    assert!(!empty.reaches((None, 0), (None, 1)));
    assert!(!empty.reaches((None, 0), (Some(e0), 0)));

    let k0 = (None, 0);
    let k1 = (None, 1);
    let k2 = (Some(e0), 0);
    let k3 = (Some(e1), 0);
    let unknown = (Some(e1), 9);

    let influence = Influence {
        keys: vec![k0, k1, k2, k3],
        reach: vec![vec![1, 2], vec![2], vec![], vec![0, 1, 2]],
    };
    assert!(influence.reaches(k0, k0));
    assert!(influence.reaches(k0, k1));
    assert!(influence.reaches(k0, k2));
    assert!(!influence.reaches(k0, k3));
    assert!(influence.reaches(k1, k2));
    assert!(!influence.reaches(k1, k0));
    assert!(!influence.reaches(k2, k0));
    assert!(influence.reaches(k3, k0));
    assert!(influence.reaches(k3, k2));
    assert!(!influence.reaches(k0, unknown));
    assert!(!influence.reaches(unknown, k0));
    assert!(influence.reaches(unknown, unknown));

    let short = Influence {
        keys: vec![k0, k1],
        reach: vec![],
    };
    assert!(short.reaches(k0, k0));
    assert!(!short.reaches(k0, k1));
}

#[test]
fn argument_pairs_varargs_kotlin_and_java_fixed_prefix_with_trailing_lambdas() {
    let (_kdb_owner, ksf) = kotlin_db();
    let kdb = _kdb_owner.db();
    let kctx = kotlin_ctx(kdb, ksf);
    let ks = kcls(kdb, "kotlin", "String");
    let ki = kcls(kdb, "kotlin", "Int");
    let kany = kcls(kdb, "kotlin", "Any");
    let ks_arr = array_ty(kdb, ks);
    let kany_arr = array_ty(kdb, kany);

    assert_eq!(
        argument_pairs(&kctx, &[kany_arr], &[ks_arr], true),
        vec![(kany_arr, ks_arr)]
    );
    assert_eq!(
        argument_pairs(&kctx, &[ks, kany_arr], &[ks, ks, kany], true),
        vec![(ks, ks), (kany, ks), (kany, kany)]
    );

    let ext_lam = ext_fn_ty(kdb, Some(ks), &[], ki, false);
    assert_eq!(
        argument_pairs(&kctx, &[ks, ki, ext_lam], &[ext_lam], false),
        vec![(ext_lam, ext_lam)]
    );

    let sus_lam = suspend_fn_ty(kdb, &[ks], ki);
    assert_eq!(
        argument_pairs(&kctx, &[ks, ki, sus_lam], &[ks, sus_lam], false),
        vec![(ks, ks), (sus_lam, sus_lam)]
    );

    let (_jdb_owner, jsf) = java_db();
    let jdb = _jdb_owner.db();
    let jctx = java_ctx(jdb, jsf);
    let ji = jcls(jdb, "java.lang", "Integer");
    let js = jcls(jdb, "java.lang", "String");
    let jo = jcls(jdb, "java.lang", "Object");
    let js_arr = array_ty(jdb, js);
    let jo_arr = array_ty(jdb, jo);
    let jb_arr = array_ty(jdb, prim_ty(jdb, PrimitiveType::Byte));

    assert_eq!(
        argument_pairs(&jctx, &[ji, jo_arr], &[ji, js_arr], true),
        vec![(ji, ji), (jo_arr, js_arr)]
    );
    assert_eq!(
        argument_pairs(&jctx, &[ji, jo_arr], &[ji, jb_arr], true),
        vec![(ji, ji), (jo, jb_arr)]
    );
}
