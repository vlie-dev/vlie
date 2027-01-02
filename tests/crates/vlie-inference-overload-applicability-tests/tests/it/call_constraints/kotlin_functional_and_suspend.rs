// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `as_function_type` (Java & Kotlin SAM conversion, extension
//! SAMs, `FunctionN` applied arguments), `lift_function_arg`,
//! `suspend_converted`, and Kotlin `JoinedKind::Lambda`.

use vlie_inference_context::state::{BranchResult, JoinedLambda};
use vlie_inference_overload_applicability::call_constraints::{
    Joined, JoinedKind, LambdaResult, Retry, as_function_type, solve, solve_joint,
};
use vlie_salsa::Db;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use super::{
    body_exprs, ext_fn_ty, fn_ty, inv, japp, java_ctx, java_db, jcls, kapp, kcls, kotlin_ctx,
    kotlin_db, kotlin_problem, nested_call, suspend_fn_ty, tparam,
};
use crate::common::{array_ty, prim_ty, resolve_class, unit_ty};

fn java_sam_fn_ty<'db>(db: &'db dyn Db, params: &[Type<'db>], ret: Type<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: params.into(),
            ret,
            suspend: false,
        },
        Nullability::Unknown,
    )
}

fn k_lambda<'db>(
    pair: usize,
    params: Option<Vec<Type<'db>>>,
    results: Vec<LambdaResult<'db>>,
) -> Joined<'db> {
    Joined {
        pair,
        kind: JoinedKind::Lambda(JoinedLambda { params, results }),
    }
}

#[test]
fn as_function_type_java_sam_interfaces_matching_arity() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let n = jcls(db, "java.lang", "Number");
    let void_ty = unit_ty(db);

    let fn_si = japp(db, "java.util.function", "Function", &[inv(s), inv(i)]);
    assert_eq!(
        as_function_type(&ctx, fn_si, fn_ty(db, &[s], i)),
        java_sam_fn_ty(db, &[s], i)
    );

    let bifn = japp(
        db,
        "java.util.function",
        "BiFunction",
        &[inv(s), inv(i), inv(n)],
    );
    assert_eq!(
        as_function_type(&ctx, bifn, fn_ty(db, &[s, i], n)),
        java_sam_fn_ty(db, &[s, i], n)
    );

    let supplier = japp(db, "java.util.function", "Supplier", &[inv(s)]);
    assert_eq!(
        as_function_type(&ctx, supplier, fn_ty(db, &[], s)),
        java_sam_fn_ty(db, &[], s)
    );

    let consumer = japp(db, "java.util.function", "Consumer", &[inv(s)]);
    assert_eq!(
        as_function_type(&ctx, consumer, fn_ty(db, &[s], void_ty)),
        java_sam_fn_ty(db, &[s], void_ty)
    );

    let runnable = jcls(db, "java.lang", "Runnable");
    assert_eq!(
        as_function_type(&ctx, runnable, fn_ty(db, &[], void_ty)),
        java_sam_fn_ty(db, &[], void_ty)
    );
}

#[test]
fn as_function_type_leaves_non_applied_mismatched_arity_and_non_sam_unchanged() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let tp0 = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let fn_si = japp(db, "java.util.function", "Function", &[inv(s), inv(i)]);
    let multi = japp(db, "test", "MultiAbstract", &[inv(s)]);
    let box_s = japp(db, "test", "Box", &[inv(s)]);
    let lam1 = fn_ty(db, &[s], i);
    let lam0 = fn_ty(db, &[], i);
    let lam2 = fn_ty(db, &[s, i], i);

    assert_eq!(as_function_type(&ctx, tp0, lam1), tp0);
    assert_eq!(as_function_type(&ctx, lam1, lam1), lam1);
    assert_eq!(
        as_function_type(&ctx, array_ty(db, s), lam1),
        array_ty(db, s)
    );
    assert_eq!(
        as_function_type(&ctx, prim_ty(db, PrimitiveType::Int), lam1),
        prim_ty(db, PrimitiveType::Int)
    );
    assert_eq!(
        as_function_type(&ctx, Type::new_error(db), lam1),
        Type::new_error(db)
    );

    assert_eq!(as_function_type(&ctx, fn_si, lam0), fn_si);
    assert_eq!(as_function_type(&ctx, fn_si, lam2), fn_si);
    assert_eq!(as_function_type(&ctx, fn_si, s), fn_si);
    assert_eq!(as_function_type(&ctx, fn_si, Type::new_error(db)), fn_si);

    assert_eq!(as_function_type(&ctx, multi, lam1), multi);
    assert_eq!(as_function_type(&ctx, box_s, lam1), box_s);
    assert_eq!(as_function_type(&ctx, s, lam1), s);
}

#[test]
fn as_function_type_kotlin_fun_interface_extension_suspend_and_plain_interface() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let lam1 = fn_ty(db, &[s], i);
    let lam0 = fn_ty(db, &[], i);
    let lam2 = fn_ty(db, &[s, i], i);
    let ext_lam = ext_fn_ty(db, Some(s), &[], i, false);

    let kt_sam = kapp(db, "test", "KtSam", &[inv(s), inv(i)]);
    assert_eq!(as_function_type(&ctx, kt_sam, lam1), fn_ty(db, &[s], i));

    let nullable_sam = kt_sam.or_null(db);
    assert_eq!(
        as_function_type(&ctx, nullable_sam, lam1),
        fn_ty(db, &[s], i).or_null(db)
    );

    let plain_iface = kapp(db, "test", "KtPlainIface", &[inv(s), inv(i)]);
    assert_eq!(as_function_type(&ctx, plain_iface, lam1), plain_iface);

    let ext_sam = kapp(db, "test", "KtExtSam", &[inv(s), inv(i)]);
    assert_eq!(as_function_type(&ctx, ext_sam, ext_lam), ext_lam);
    assert_eq!(as_function_type(&ctx, ext_sam, lam1), ext_lam);
    assert_eq!(as_function_type(&ctx, ext_sam, lam0), ext_sam);
    assert_eq!(as_function_type(&ctx, ext_sam, lam2), ext_sam);

    let sus_sam = kapp(db, "test", "KtSuspendSam", &[inv(s), inv(i)]);
    assert_eq!(
        as_function_type(&ctx, sus_sam, lam1),
        suspend_fn_ty(db, &[s], i)
    );
}

#[test]
fn as_function_type_kotlin_lifts_function_n_kfunction_and_subclass_arguments() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let kt_sam = kapp(db, "test", "KtSam", &[inv(s), inv(i)]);
    let expected = fn_ty(db, &[s], i);

    let fn1 = kapp(db, "kotlin", "Function1", &[inv(s), inv(i)]);
    let kfn1 = kapp(db, "kotlin.reflect", "KFunction1", &[inv(s), inv(i)]);
    let sub_fn1 = kcls(db, "test", "SubFn1");
    let fn2 = kapp(db, "kotlin", "Function2", &[inv(s), inv(s), inv(i)]);

    assert_eq!(as_function_type(&ctx, kt_sam, fn1), expected);
    assert_eq!(as_function_type(&ctx, kt_sam, kfn1), expected);
    assert_eq!(as_function_type(&ctx, kt_sam, sub_fn1), expected);
    assert_eq!(as_function_type(&ctx, kt_sam, fn2), kt_sam);
}

#[test]
fn kotlin_lift_function_arg_relates_function_n_kfunction_and_subclass_via_solve() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let b = kcls(db, "kotlin", "Boolean");

    let fn_param = fn_ty(db, &[t], r);
    let sam_param = kapp(db, "test", "KtSam", &[inv(t), inv(r)]);
    let fn1 = kapp(db, "kotlin", "Function1", &[inv(s), inv(i)]);
    let kfn1 = kapp(db, "kotlin.reflect", "KFunction1", &[inv(s), inv(i)]);
    let sub_fn1 = kcls(db, "test", "SubFn1");

    for param in [fn_param, sam_param] {
        for arg in [fn1, kfn1, sub_fn1] {
            let sol = solve(
                &ctx,
                &kotlin_problem(owner, vec![vec![], vec![]], vec![(param, arg)], None),
            );
            assert!(!sol.inconsistent);
            assert_eq!(sol.types, vec![Some(s), Some(i)]);
        }
    }

    let fn2_param = fn_ty(db, &[t, r], b);
    let fn2_arg = kapp(db, "kotlin", "Function2", &[inv(s), inv(i), inv(b)]);
    let sol2 = solve(
        &ctx,
        &kotlin_problem(
            owner,
            vec![vec![], vec![]],
            vec![(fn2_param, fn2_arg)],
            None,
        ),
    );
    assert!(!sol2.inconsistent);
    assert_eq!(sol2.types, vec![Some(s), Some(i)]);
}

#[test]
fn kotlin_lift_function_arg_works_inside_joined_nested_call() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Box");
    let inner_owner = resolve_class(db, "test", "Pair");
    let out_t = tparam(db, outer_owner, 0, Nullability::NotNull);
    let in_t = tparam(db, inner_owner, 0, Nullability::NotNull);
    let in_r = tparam(db, inner_owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let sam_param = kapp(db, "test", "KtSam", &[inv(in_t), inv(in_r)]);
    let fn1 = kapp(db, "kotlin", "Function1", &[inv(s), inv(i)]);

    let inner = nested_call(
        exprs[0],
        inner_owner,
        vec![vec![], vec![]],
        vec![(sam_param, fn1)],
        in_r,
    );
    let p = kotlin_problem(
        outer_owner,
        vec![vec![]],
        vec![(out_t, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(
        &ctx,
        &p,
        &[Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(inner)),
        }],
        Retry::WithoutTarget,
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(i)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(s), Some(i)])]);
}

#[test]
fn kotlin_suspend_conversion_converts_plain_lambda_function_n_and_subclass() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");

    let sus_param = suspend_fn_ty(db, &[t], r);
    let sus_sam = kapp(db, "test", "KtSuspendSam", &[inv(t), inv(r)]);
    let plain_lam = fn_ty(db, &[s], i);
    let fn1 = kapp(db, "kotlin", "Function1", &[inv(s), inv(i)]);
    let sub_fn1 = kcls(db, "test", "SubFn1");

    for param in [sus_param, sus_sam] {
        for arg in [plain_lam, fn1, sub_fn1] {
            let sol = solve(
                &ctx,
                &kotlin_problem(owner, vec![vec![], vec![]], vec![(param, arg)], None),
            );
            assert!(!sol.inconsistent);
            assert_eq!(sol.types, vec![Some(s), Some(i)]);
        }
    }
}

#[test]
fn kotlin_suspend_conversion_converts_bounded_type_param_direct_subclass_and_sibling() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let fn_owner = resolve_class(db, "test", "GenericFnOwner");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let f_direct = tparam(db, fn_owner, 0, Nullability::NotNull);
    let g_subclass = tparam(db, fn_owner, 1, Nullability::NotNull);
    let h_sibling = tparam(db, fn_owner, 2, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let sus_param = suspend_fn_ty(db, &[t], r);

    for arg in [f_direct, g_subclass, h_sibling] {
        let sol = solve(
            &ctx,
            &kotlin_problem(owner, vec![vec![], vec![]], vec![(sus_param, arg)], None),
        );
        assert!(!sol.inconsistent);
        assert_eq!(sol.types, vec![Some(s), Some(i)]);
    }
}

#[test]
fn kotlin_suspend_conversion_rejects_reverse_nested_and_arity_mismatch() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let fn_owner = resolve_class(db, "test", "GenericFnOwner");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let f_direct = tparam(db, fn_owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");

    let non_sus_param = fn_ty(db, &[t], r);
    let sus_arg = suspend_fn_ty(db, &[s], i);
    assert!(
        solve(
            &ctx,
            &kotlin_problem(
                owner,
                vec![vec![], vec![]],
                vec![(non_sus_param, sus_arg)],
                None
            )
        )
        .inconsistent
    );

    let box_sus_param = kapp(db, "test", "Box", &[inv(suspend_fn_ty(db, &[t], r))]);
    let box_plain_arg = kapp(db, "test", "Box", &[inv(fn_ty(db, &[s], i))]);
    assert!(
        solve(
            &ctx,
            &kotlin_problem(
                owner,
                vec![vec![], vec![]],
                vec![(box_sus_param, box_plain_arg)],
                None
            )
        )
        .inconsistent
    );

    let sus_two_param = suspend_fn_ty(db, &[t, r], i);
    assert!(
        solve(
            &ctx,
            &kotlin_problem(
                owner,
                vec![vec![], vec![]],
                vec![(sus_two_param, f_direct)],
                None
            )
        )
        .inconsistent
    );
}

#[test]
fn kotlin_suspend_conversion_in_nested_call_and_receiver_function() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Box");
    let inner_owner = resolve_class(db, "test", "Pair");
    let fn_owner = resolve_class(db, "test", "GenericFnOwner");
    let out_t = tparam(db, outer_owner, 0, Nullability::NotNull);
    let in_t = tparam(db, inner_owner, 0, Nullability::NotNull);
    let in_r = tparam(db, inner_owner, 1, Nullability::NotNull);
    let f_direct = tparam(db, fn_owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let sus_param = suspend_fn_ty(db, &[in_t], in_r);

    let inner = nested_call(
        exprs[0],
        inner_owner,
        vec![vec![], vec![]],
        vec![(sus_param, f_direct)],
        in_r,
    );
    let p = kotlin_problem(
        outer_owner,
        vec![vec![]],
        vec![(out_t, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(
        &ctx,
        &p,
        &[Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(inner)),
        }],
        Retry::WithoutTarget,
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(i)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(s), Some(i)])]);

    let sus_ext = ext_fn_ty(db, Some(in_t), &[], in_r, true);
    let plain_ext = ext_fn_ty(db, Some(s), &[], i, false);
    let ext_sol = solve(
        &ctx,
        &kotlin_problem(
            inner_owner,
            vec![vec![], vec![]],
            vec![(sus_ext, plain_ext)],
            None,
        ),
    );
    assert!(!ext_sol.inconsistent);
    assert_eq!(ext_sol.types, vec![Some(s), Some(i)]);
}

#[test]
fn kotlin_joined_lambda_contravariant_parameter_subtyping() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let animal = kcls(db, "test", "Animal");
    let dog = kcls(db, "test", "Dog");
    let s = kcls(db, "kotlin", "String");
    let fn_tr = fn_ty(db, &[t], r);

    let ok_p = kotlin_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, dog), (fn_tr, Type::new_error(db))],
        None,
    );
    let ok_sol = solve_joint(
        &ctx,
        &ok_p,
        &[k_lambda(1, Some(vec![animal]), vec![LambdaResult::Type(s)])],
        Retry::Never,
    );
    assert!(!ok_sol.inconsistent);
    assert_eq!(ok_sol.types, vec![Some(dog), Some(s)]);

    let bad_p = kotlin_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, animal), (fn_tr, Type::new_error(db))],
        None,
    );
    let bad_sol = solve_joint(
        &ctx,
        &bad_p,
        &[k_lambda(1, Some(vec![dog]), vec![LambdaResult::Type(s)])],
        Retry::Never,
    );
    assert!(bad_sol.inconsistent);
}

#[test]
fn kotlin_joined_lambda_implicit_reduces_immediately_and_computes_result_lub() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let dog = kcls(db, "test", "Dog");
    let cat = kcls(db, "test", "Cat");
    let animal = kcls(db, "test", "Animal");
    let s = kcls(db, "kotlin", "String");
    let fn_tr = fn_ty(db, &[t], r);

    let p = kotlin_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, s), (fn_tr, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(
        &ctx,
        &p,
        &[k_lambda(
            1,
            None,
            vec![LambdaResult::Type(dog), LambdaResult::Type(cat)],
        )],
        Retry::WithoutTarget,
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s), Some(animal)]);
}

#[test]
fn kotlin_joined_lambda_branches_with_nullable_target_and_nested_call() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Pair");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::NotNull);
    let r = tparam(db, outer_owner, 1, Nullability::NotNull);
    let u = tparam(db, inner_owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let s_null = s.or_null(db);
    let i = kcls(db, "kotlin", "Int");
    let fn_tr = fn_ty(db, &[t], r);

    let inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![(u, s)], u);
    let p = kotlin_problem(
        outer_owner,
        vec![vec![], vec![]],
        vec![(t, i), (fn_tr, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(
        &ctx,
        &p,
        &[k_lambda(
            1,
            None,
            vec![LambdaResult::Branches(Box::new([
                BranchResult {
                    value: LambdaResult::Type(s_null),
                    nullable_target: true,
                },
                BranchResult {
                    value: LambdaResult::Call(Box::new(inner)),
                    nullable_target: false,
                },
            ]))],
        )],
        Retry::WithoutTarget,
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(i), Some(s)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(s)])]);
}

#[test]
fn kotlin_joined_lambda_against_kt_sam_unit_sam_error_param_and_arity_mismatch() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let dog = kcls(db, "test", "Dog");
    let animal = kcls(db, "test", "Animal");

    let sam_tr = kapp(db, "test", "KtSam", &[inv(t), inv(r)]);
    let p_sam = kotlin_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, dog), (sam_tr, Type::new_error(db))],
        None,
    );
    let sol_sam = solve_joint(
        &ctx,
        &p_sam,
        &[k_lambda(1, Some(vec![animal]), vec![LambdaResult::Type(i)])],
        Retry::WithoutTarget,
    );
    assert!(!sol_sam.inconsistent);
    assert_eq!(sol_sam.types, vec![Some(dog), Some(i)]);

    let unit_sam = kapp(db, "test", "KtUnitSam", &[inv(t)]);
    let p_unit = kotlin_problem(
        owner,
        vec![vec![]],
        vec![(t, s), (unit_sam, Type::new_error(db))],
        None,
    );
    let sol_unit = solve_joint(
        &ctx,
        &p_unit,
        &[k_lambda(1, None, vec![LambdaResult::Type(i)])],
        Retry::WithoutTarget,
    );
    assert!(!sol_unit.inconsistent);
    assert_eq!(sol_unit.types, vec![Some(s)]);

    let fn_tr = fn_ty(db, &[t], r);
    let p_fn = kotlin_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, s), (fn_tr, Type::new_error(db))],
        None,
    );
    let sol_err_param = solve_joint(
        &ctx,
        &p_fn,
        &[k_lambda(
            1,
            Some(vec![Type::new_error(db)]),
            vec![LambdaResult::Type(i)],
        )],
        Retry::WithoutTarget,
    );
    assert!(!sol_err_param.inconsistent);
    assert_eq!(sol_err_param.types, vec![Some(s), Some(i)]);

    let sol_wrong_arity = solve_joint(
        &ctx,
        &p_fn,
        &[k_lambda(1, Some(vec![s, i]), vec![LambdaResult::Type(i)])],
        Retry::WithoutTarget,
    );
    assert!(!sol_wrong_arity.inconsistent);
    assert_eq!(sol_wrong_arity.types[0], Some(s));
    assert!(!sol_wrong_arity.informed[1]);
}

#[test]
fn kotlin_joined_lambda_nested_call_result_non_sam_and_unit_function_return() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Pair");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::NotNull);
    let r = tparam(db, outer_owner, 1, Nullability::NotNull);
    let u = tparam(db, inner_owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let box_u = kapp(db, "test", "Box", &[inv(u)]);
    let box_s = kapp(db, "test", "Box", &[inv(s)]);
    let fn_tr = fn_ty(db, &[t], r);

    let inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![(u, s)], box_u);
    let p_call = kotlin_problem(
        outer_owner,
        vec![vec![], vec![]],
        vec![(t, i), (fn_tr, Type::new_error(db))],
        None,
    );
    let sol_call = solve_joint(
        &ctx,
        &p_call,
        &[k_lambda(1, None, vec![LambdaResult::Call(Box::new(inner))])],
        Retry::WithoutTarget,
    );
    assert!(!sol_call.inconsistent);
    assert_eq!(sol_call.types, vec![Some(i), Some(box_s)]);
    assert_eq!(sol_call.nested, vec![(exprs[0], vec![Some(s)])]);

    let plain = kapp(db, "test", "KtPlainIface", &[inv(s), inv(s)]);
    let p_plain = kotlin_problem(
        inner_owner,
        vec![vec![]],
        vec![(plain, Type::new_error(db)), (u, s)],
        None,
    );
    let sol_plain = solve_joint(
        &ctx,
        &p_plain,
        &[k_lambda(0, Some(vec![s]), vec![LambdaResult::Type(s)])],
        Retry::WithoutTarget,
    );
    assert!(!sol_plain.inconsistent);
    assert_eq!(sol_plain.types, vec![Some(s)]);

    let fn_u_unit = fn_ty(db, &[u], unit_ty(db));
    let p_unit = kotlin_problem(
        inner_owner,
        vec![vec![]],
        vec![(u, s), (fn_u_unit, Type::new_error(db))],
        None,
    );
    let sol_unit = solve_joint(
        &ctx,
        &p_unit,
        &[k_lambda(1, None, vec![LambdaResult::Type(i)])],
        Retry::WithoutTarget,
    );
    assert!(!sol_unit.inconsistent);
    assert_eq!(sol_unit.types, vec![Some(s)]);
}

#[test]
fn as_function_type_kotlin_handles_suspend_function_n_and_zero_arity_kfunction() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");

    let kt_sam = kapp(db, "test", "KtSam", &[inv(s), inv(i)]);
    let sus_fn1 = kapp(
        db,
        "kotlin.coroutines",
        "SuspendFunction1",
        &[inv(s), inv(i)],
    );
    assert_eq!(as_function_type(&ctx, kt_sam, sus_fn1), fn_ty(db, &[s], i));

    let kt_sus_sam = kapp(db, "test", "KtSuspendSam", &[inv(s), inv(i)]);
    assert_eq!(
        as_function_type(&ctx, kt_sus_sam, sus_fn1),
        suspend_fn_ty(db, &[s], i)
    );

    let fn0 = kapp(db, "kotlin", "Function0", &[inv(s)]);
    let kfn0 = kapp(db, "kotlin.reflect", "KFunction0", &[inv(s)]);
    assert_eq!(as_function_type(&ctx, kt_sam, fn0), kt_sam);
    assert_eq!(as_function_type(&ctx, kt_sam, kfn0), kt_sam);

    let ext_sam = kapp(db, "test", "KtExtSam", &[inv(s), inv(i)]);
    let fn1 = kapp(db, "kotlin", "Function1", &[inv(s), inv(i)]);
    assert_eq!(
        as_function_type(&ctx, ext_sam, fn1),
        ext_fn_ty(db, Some(s), &[], i, false)
    );
}

#[test]
fn kotlin_lift_and_suspend_conversion_preserve_top_level_nullability() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");

    let fn1_null = kapp(db, "kotlin", "Function1", &[inv(s), inv(i)]).or_null(db);
    let fn_param = fn_ty(db, &[t], r);
    let fn_param_null = fn_param.or_null(db);

    let ok_lift = solve(
        &ctx,
        &kotlin_problem(
            owner,
            vec![vec![], vec![]],
            vec![(fn_param_null, fn1_null)],
            None,
        ),
    );
    assert!(!ok_lift.inconsistent);
    assert_eq!(ok_lift.types, vec![Some(s), Some(i)]);

    let bad_lift = solve(
        &ctx,
        &kotlin_problem(
            owner,
            vec![vec![], vec![]],
            vec![(fn_param, fn1_null)],
            None,
        ),
    );
    assert!(bad_lift.inconsistent);

    let plain_null = fn_ty(db, &[s], i).or_null(db);
    let sus_param = suspend_fn_ty(db, &[t], r);
    let sus_param_null = sus_param.or_null(db);

    let ok_sus = solve(
        &ctx,
        &kotlin_problem(
            owner,
            vec![vec![], vec![]],
            vec![(sus_param_null, plain_null)],
            None,
        ),
    );
    assert!(!ok_sus.inconsistent);
    assert_eq!(ok_sus.types, vec![Some(s), Some(i)]);

    let bad_sus = solve(
        &ctx,
        &kotlin_problem(
            owner,
            vec![vec![], vec![]],
            vec![(sus_param, plain_null)],
            None,
        ),
    );
    assert!(bad_sus.inconsistent);
}

#[test]
fn kotlin_joined_lambda_multi_param_contravariance_and_nested_branches_skipped() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let animal = kcls(db, "test", "Animal");
    let dog = kcls(db, "test", "Dog");
    let i = kcls(db, "kotlin", "Int");
    let fn2 = fn_ty(db, &[t, dog], r);

    let p = kotlin_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, dog), (fn2, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(
        &ctx,
        &p,
        &[k_lambda(
            1,
            Some(vec![animal, animal]),
            vec![LambdaResult::Branches(Box::new([
                BranchResult {
                    value: LambdaResult::Type(i),
                    nullable_target: false,
                },
                BranchResult {
                    value: LambdaResult::Branches(Box::new([])),
                    nullable_target: false,
                },
            ]))],
        )],
        Retry::Never,
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(dog), Some(i)]);
}
