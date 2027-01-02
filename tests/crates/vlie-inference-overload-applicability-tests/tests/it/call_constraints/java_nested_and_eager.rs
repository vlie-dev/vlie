// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Java `JoinedKind::Call`, `JoinedKind::Branches`,
//! `Minimize::ToCheck` retention, `nested_unchecked`, `resolves_eagerly`,
//! `capture_propagated_return`, and return-type `capture_bound`.

use vlie_inference_context::state::BranchResult;
use vlie_inference_overload_applicability::call_constraints::{
    Joined, JoinedKind, LambdaResult, NestedCall, Retry, resolves_eagerly, solve, solve_joint,
};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::{
    body_exprs, contra, cov, inv, japp, java_ctx, java_db, java_problem, jcls, kapp, kcls,
    kotlin_ctx, kotlin_db, kotlin_problem, nested_call, tparam,
};
use crate::common::{prim_ty, resolve_class};

fn join_call_at<'db>(pair: usize, call: NestedCall<'db>) -> Joined<'db> {
    Joined {
        pair,
        kind: JoinedKind::Call(Box::new(call)),
    }
}

#[test]
fn java_joined_nested_call_propagates_arguments_outward() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);

    let inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![(u, s)], box_u);
    let p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(box_t, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(&ctx, &p, &[join_call_at(0, inner)], Retry::WithoutTarget);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(s)])]);
    assert!(sol.nested_unchecked.is_empty());
}

#[test]
fn java_joined_nested_call_receives_outer_target_inward() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);
    let box_s = japp(db, "test", "Box", &[inv(s)]);

    let inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![], box_u);
    let p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(box_t, Type::new_error(db))],
        Some((box_t, box_s)),
    );
    let sol = solve_joint(&ctx, &p, &[join_call_at(0, inner)], Retry::WithoutTarget);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(s)])]);
}

#[test]
fn java_joined_chained_doubly_nested_calls_solve_both_levels() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let mid_owner = resolve_class(db, "test", "Pair");
    let leaf_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let m = tparam(db, mid_owner, 0, Nullability::Unknown);
    let l = tparam(db, leaf_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_m = japp(db, "test", "Box", &[inv(m)]);
    let box_l = japp(db, "test", "Box", &[inv(l)]);

    let leaf = nested_call(exprs[0], leaf_owner, vec![vec![]], vec![(l, s)], box_l);
    let mut mid = nested_call(
        exprs[1],
        mid_owner,
        vec![vec![]],
        vec![(box_m, Type::new_error(db))],
        box_m,
    );
    mid.joined.push(join_call_at(0, leaf));
    let p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(box_t, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(&ctx, &p, &[join_call_at(0, mid)], Retry::WithoutTarget);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s)]);
    assert_eq!(
        sol.nested,
        vec![(exprs[1], vec![Some(s)]), (exprs[0], vec![Some(s)])]
    );
}

#[test]
fn java_joined_nested_call_exact_bindings_pin_variable_and_ignore_error() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let obj = jcls(db, "java.lang", "Object");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);
    let p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(box_t, Type::new_error(db))],
        None,
    );

    let mut inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![(u, s)], box_u);
    inner.exact = vec![(0, obj)];
    let sol = solve_joint(&ctx, &p, &[join_call_at(0, inner)], Retry::WithoutTarget);
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(obj)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(obj)])]);

    let mut inner_err = nested_call(exprs[1], inner_owner, vec![vec![]], vec![(u, s)], box_u);
    inner_err.exact = vec![(0, Type::new_error(db))];
    let sol_err = solve_joint(
        &ctx,
        &p,
        &[join_call_at(0, inner_err)],
        Retry::WithoutTarget,
    );
    assert!(!sol_err.inconsistent);
    assert_eq!(sol_err.types, vec![Some(s)]);
    assert_eq!(sol_err.nested, vec![(exprs[1], vec![Some(s)])]);
}

#[test]
fn java_joined_nested_call_minimization_drops_unreachable_and_keeps_throws_and_pending() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let v = tparam(db, inner_owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let exc = jcls(db, "java.lang", "Exception");
    let rt = jcls(db, "java.lang", "RuntimeException");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);
    let p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(box_t, Type::new_error(db))],
        None,
    );

    let dropped_inner = nested_call(
        exprs[0],
        inner_owner,
        vec![vec![], vec![]],
        vec![(u, s), (v, i)],
        box_u,
    );
    let sol_dropped = solve_joint(
        &ctx,
        &p,
        &[join_call_at(0, dropped_inner)],
        Retry::WithoutTarget,
    );
    assert!(!sol_dropped.inconsistent);
    assert_eq!(sol_dropped.types, vec![Some(s)]);
    assert_eq!(sol_dropped.nested, vec![(exprs[0], vec![Some(s), None])]);

    let mut throws_inner = nested_call(
        exprs[1],
        inner_owner,
        vec![vec![], vec![exc]],
        vec![(u, s)],
        box_u,
    );
    throws_inner.throws = vec![1];
    let sol_throws = solve_joint(
        &ctx,
        &p,
        &[join_call_at(0, throws_inner)],
        Retry::WithoutTarget,
    );
    assert!(!sol_throws.inconsistent);
    assert_eq!(sol_throws.nested, vec![(exprs[1], vec![Some(s), Some(rt)])]);

    let mut pending_inner = nested_call(
        exprs[2],
        inner_owner,
        vec![vec![], vec![]],
        vec![(u, s), (v, i)],
        box_u,
    );
    pending_inner.pending = vec![(1, exprs[3])];
    let sol_pending = solve_joint(
        &ctx,
        &p,
        &[join_call_at(0, pending_inner)],
        Retry::WithoutTarget,
    );
    assert!(!sol_pending.inconsistent);
    assert_eq!(sol_pending.nested, vec![(exprs[2], vec![Some(s), Some(i)])]);
}

#[test]
fn java_joined_nested_unchecked_tracks_nested_separately_from_outer() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let list_u = japp(db, "java.util", "List", &[inv(u)]);
    let raw_list = jcls(db, "java.util", "List");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);

    let unchecked_inner = nested_call(
        exprs[0],
        inner_owner,
        vec![vec![]],
        vec![(list_u, raw_list)],
        box_u,
    );
    let checked_inner = nested_call(exprs[1], inner_owner, vec![vec![]], vec![(u, s)], box_u);
    let p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(box_t, Type::new_error(db)), (box_t, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(
        &ctx,
        &p,
        &[
            join_call_at(0, unchecked_inner),
            join_call_at(1, checked_inner),
        ],
        Retry::WithoutTarget,
    );
    assert!(!sol.unchecked_conversion);
    assert_eq!(sol.nested_unchecked, vec![exprs[0]]);
}

#[test]
fn java_outer_unchecked_does_not_taint_clean_nested_call() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let a = tparam(db, outer_owner, 0, Nullability::Unknown);
    let b = tparam(db, outer_owner, 1, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let list_a = japp(db, "java.util", "List", &[inv(a)]);
    let raw_list = jcls(db, "java.util", "List");
    let box_b = japp(db, "test", "Box", &[inv(b)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);

    let clean_inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![(u, s)], box_u);
    let p = java_problem(
        outer_owner,
        vec![vec![], vec![]],
        vec![(list_a, raw_list), (box_b, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(
        &ctx,
        &p,
        &[join_call_at(1, clean_inner)],
        Retry::WithoutTarget,
    );

    assert!(!sol.inconsistent);
    assert!(sol.unchecked_conversion);
    assert!(sol.nested_unchecked.is_empty());
    assert_eq!(sol.types[1], Some(s));
}

#[test]
fn joined_branches_combines_types_nested_calls_and_nullable_targets() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let i = jcls(db, "java.lang", "Integer");
    let l = jcls(db, "java.lang", "Long");
    let num = jcls(db, "java.lang", "Number");

    let inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![(u, l)], u);
    let p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(t, Type::new_error(db))],
        None,
    );
    let joined = vec![Joined {
        pair: 0,
        kind: JoinedKind::Branches(vec![
            BranchResult {
                value: LambdaResult::Type(i),
                nullable_target: false,
            },
            BranchResult {
                value: LambdaResult::Call(Box::new(inner)),
                nullable_target: false,
            },
            BranchResult {
                value: LambdaResult::Branches(Box::new([])),
                nullable_target: false,
            },
        ]),
    }];
    let sol = solve_joint(&ctx, &p, &joined, Retry::WithoutTarget);
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(num)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(l)])]);
}

#[test]
fn kotlin_joined_branches_nullable_target_keeps_elvis_lhs_from_making_t_nullable() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let s_null = s.or_null(db);
    let p = kotlin_problem(owner, vec![vec![]], vec![(t, Type::new_error(db))], None);

    let elvis_sol = solve_joint(
        &ctx,
        &p,
        &[Joined {
            pair: 0,
            kind: JoinedKind::Branches(vec![
                BranchResult {
                    value: LambdaResult::Type(s_null),
                    nullable_target: true,
                },
                BranchResult {
                    value: LambdaResult::Type(s),
                    nullable_target: false,
                },
            ]),
        }],
        Retry::WithoutTarget,
    );
    assert!(!elvis_sol.inconsistent);
    assert_eq!(elvis_sol.types, vec![Some(s)]);

    let plain_sol = solve_joint(
        &ctx,
        &p,
        &[Joined {
            pair: 0,
            kind: JoinedKind::Branches(vec![
                BranchResult {
                    value: LambdaResult::Type(s_null),
                    nullable_target: false,
                },
                BranchResult {
                    value: LambdaResult::Type(s),
                    nullable_target: false,
                },
            ]),
        }],
        Retry::WithoutTarget,
    );
    assert!(!plain_sol.inconsistent);
    assert_eq!(plain_sol.types, vec![Some(s_null)]);
}

#[test]
fn resolves_eagerly_false_for_kotlin_non_type_param_and_foreign_owner() {
    let (_kdb_owner, ksf) = kotlin_db();
    let kdb = _kdb_owner.db();
    let kctx = kotlin_ctx(kdb, ksf);
    let kexprs = body_exprs(&kctx);
    let kowner = resolve_class(kdb, "test", "Box");
    let kt = tparam(kdb, kowner, 0, Nullability::NotNull);
    let ks = kcls(kdb, "kotlin", "String");
    let kbox_star = kapp(kdb, "test", "Box", &[TypeArg::Star]);
    let kbox_s = kapp(kdb, "test", "Box", &[inv(ks)]);
    let kcall = nested_call(kexprs[0], kowner, vec![vec![]], vec![(kt, kbox_star)], kt);
    assert!(!resolves_eagerly(&kctx, &kcall, kbox_s));

    let (_jdb_owner, jsf) = java_db();
    let jdb = _jdb_owner.db();
    let jctx = java_ctx(jdb, jsf);
    let jexprs = body_exprs(&jctx);
    let owner = resolve_class(jdb, "test", "Helper");
    let other_owner = resolve_class(jdb, "test", "Box");
    let t = tparam(jdb, owner, 0, Nullability::Unknown);
    let foreign_t = tparam(jdb, other_owner, 0, Nullability::Unknown);
    let i = jcls(jdb, "java.lang", "Integer");
    let p_int = prim_ty(jdb, PrimitiveType::Int);
    let box_t = japp(jdb, "test", "Box", &[inv(t)]);

    assert!(!resolves_eagerly(
        &jctx,
        &nested_call(jexprs[0], owner, vec![vec![]], vec![(t, i)], box_t),
        p_int
    ));
    assert!(!resolves_eagerly(
        &jctx,
        &nested_call(jexprs[1], owner, vec![vec![]], vec![(t, i)], foreign_t),
        p_int
    ));
}

#[test]
fn resolves_eagerly_primitive_target_with_wrapper_vs_non_wrapper_bound() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let i = jcls(db, "java.lang", "Integer");
    let s = jcls(db, "java.lang", "String");
    let p_int = prim_ty(db, PrimitiveType::Int);
    let p_long = prim_ty(db, PrimitiveType::Long);

    let wrapper_call = nested_call(exprs[0], owner, vec![vec![]], vec![(t, i)], t);
    assert!(resolves_eagerly(&ctx, &wrapper_call, p_int));
    assert!(resolves_eagerly(&ctx, &wrapper_call, p_long));

    let string_call = nested_call(exprs[1], owner, vec![vec![]], vec![(t, s)], t);
    assert!(!resolves_eagerly(&ctx, &string_call, p_int));
}

#[test]
fn resolves_eagerly_wildcard_lower_bound_conflicting_generic_lowers_and_raw() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let obj = jcls(db, "java.lang", "Object");
    let box_s = japp(db, "test", "Box", &[inv(s)]);
    let box_i = japp(db, "test", "Box", &[inv(i)]);
    let box_ext_obj = japp(db, "test", "Box", &[cov(obj)]);
    let raw_sub = jcls(db, "test", "RawSub");

    let box_cls = resolve_class(db, "test", "Box");
    let mref_cap = crate::call_constraints::cap_ty(
        db,
        box_cls,
        0,
        obj,
        None,
        vlie_type_model::CaptureSite::MethodReference(0),
        Nullability::Unknown,
    );
    let box_mref_cap = japp(db, "test", "Box", &[inv(mref_cap)]);
    let wc_call = nested_call(exprs[0], owner, vec![vec![]], vec![(t, box_mref_cap)], t);
    assert!(resolves_eagerly(&ctx, &wc_call, box_s));
    assert!(!resolves_eagerly(&ctx, &wc_call, box_ext_obj));

    let conflicting_call = nested_call(
        exprs[1],
        owner,
        vec![vec![]],
        vec![(t, box_s), (t, box_i)],
        t,
    );
    assert!(resolves_eagerly(&ctx, &conflicting_call, obj));

    let raw_call = nested_call(exprs[2], owner, vec![vec![]], vec![(t, raw_sub)], t);
    assert!(resolves_eagerly(&ctx, &raw_call, box_s));

    let ordinary_call = nested_call(exprs[3], owner, vec![vec![]], vec![(t, s)], t);
    assert!(!resolves_eagerly(&ctx, &ordinary_call, obj));
}

#[test]
fn java_eager_return_observed_via_solve_with_primitive_and_wildcard_targets() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let i = jcls(db, "java.lang", "Integer");
    let s = jcls(db, "java.lang", "String");
    let p_int = prim_ty(db, PrimitiveType::Int);
    let p_long = prim_ty(db, PrimitiveType::Long);
    let box_star = japp(db, "test", "Box", &[TypeArg::Star]);
    let box_s = japp(db, "test", "Box", &[inv(s)]);

    let unbox_ok = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, i)], Some((t, p_int))),
    );
    assert!(!unbox_ok.inconsistent);
    assert_eq!(unbox_ok.types, vec![Some(i)]);

    let widen_ok = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, i)], Some((t, p_long))),
    );
    assert!(!widen_ok.inconsistent);
    assert_eq!(widen_ok.types, vec![Some(i)]);

    let wc_mismatch = solve_joint(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, box_star)], Some((t, box_s))),
        &[],
        Retry::Never,
    );
    assert!(wc_mismatch.inconsistent);
}

#[test]
fn java_capture_propagated_return_captures_ground_star_and_keeps_improper_covariant() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let a = tparam(db, outer_owner, 1, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let obj = jcls(db, "java.lang", "Object");

    let inner_pair_star = japp(db, "test", "Pair", &[inv(u), TypeArg::Star]);
    let outer_pair_ta = japp(db, "test", "Pair", &[inv(t), inv(a)]);
    let inner_ground = nested_call(
        exprs[0],
        inner_owner,
        vec![vec![]],
        vec![(u, s)],
        inner_pair_star,
    );
    let p_ground = java_problem(
        outer_owner,
        vec![vec![], vec![]],
        vec![(outer_pair_ta, Type::new_error(db))],
        None,
    );
    let sol_ground = solve_joint(
        &ctx,
        &p_ground,
        &[join_call_at(0, inner_ground)],
        Retry::WithoutTarget,
    );
    assert!(!sol_ground.inconsistent);
    assert_eq!(sol_ground.types, vec![Some(s), Some(obj)]);
    assert_eq!(sol_ground.denotable, vec![true, false]);
    assert!(matches!(
        sol_ground.inputs[1].map(|ty| ty.kind(db)),
        Some(TypeKind::Captured { .. })
    ));

    let inner_box_cov_u = japp(db, "test", "Box", &[cov(u)]);
    let outer_box_cov_t = japp(db, "test", "Box", &[cov(t)]);
    let inner_cov = nested_call(
        exprs[1],
        inner_owner,
        vec![vec![]],
        vec![(u, s)],
        inner_box_cov_u,
    );
    let p_cov = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(outer_box_cov_t, Type::new_error(db))],
        None,
    );
    let sol_cov = solve_joint(
        &ctx,
        &p_cov,
        &[join_call_at(0, inner_cov)],
        Retry::WithoutTarget,
    );
    assert!(!sol_cov.inconsistent);
    assert_eq!(sol_cov.types, vec![Some(s)]);
    assert_eq!(sol_cov.denotable, vec![true]);

    let mixed_ret = japp(db, "test", "Pair", &[cov(u), TypeArg::Star]);
    let mixed_param = japp(db, "test", "Pair", &[cov(t), inv(a)]);
    let inner_mixed = nested_call(exprs[2], inner_owner, vec![vec![]], vec![(u, s)], mixed_ret);
    let p_mixed = java_problem(
        outer_owner,
        vec![vec![], vec![]],
        vec![(mixed_param, Type::new_error(db))],
        None,
    );
    let sol_mixed = solve_joint(
        &ctx,
        &p_mixed,
        &[join_call_at(0, inner_mixed)],
        Retry::WithoutTarget,
    );
    assert!(!sol_mixed.inconsistent);
    assert_eq!(sol_mixed.types, vec![Some(s), Some(obj)]);
    assert_eq!(sol_mixed.denotable, vec![true, false]);
}

#[test]
fn java_return_type_capture_bound_star_covariant_contravariant_and_declared_bound() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let i = jcls(db, "java.lang", "Integer");
    let num = jcls(db, "java.lang", "Number");
    let s = jcls(db, "java.lang", "String");

    let box_star = japp(db, "test", "Box", &[TypeArg::Star]);
    let box_s = japp(db, "test", "Box", &[inv(s)]);
    let p_star = java_problem(owner, vec![vec![]], vec![(t, s)], Some((box_star, box_s)));
    let strict_star = solve_joint(&ctx, &p_star, &[], Retry::Never);
    assert!(strict_star.inconsistent);
    assert!(strict_star.target_irreducible);
    let retried_star = solve(&ctx, &p_star);
    assert!(!retried_star.inconsistent);
    assert!(!retried_star.target_contradicted);
    assert_eq!(retried_star.types, vec![Some(s)]);

    let box_cov_t = japp(db, "test", "Box", &[cov(t)]);
    let box_cov_num = japp(db, "test", "Box", &[cov(num)]);
    assert!(
        !solve_joint(
            &ctx,
            &java_problem(
                owner,
                vec![vec![]],
                vec![(t, i)],
                Some((box_cov_t, box_cov_num))
            ),
            &[],
            Retry::Never
        )
        .inconsistent
    );
    assert!(
        solve_joint(
            &ctx,
            &java_problem(
                owner,
                vec![vec![]],
                vec![(t, s)],
                Some((box_cov_t, box_cov_num))
            ),
            &[],
            Retry::Never
        )
        .inconsistent
    );

    let box_contra_t = japp(db, "test", "Box", &[contra(t)]);
    let box_contra_i = japp(db, "test", "Box", &[contra(i)]);
    assert!(
        !solve_joint(
            &ctx,
            &java_problem(
                owner,
                vec![vec![]],
                vec![(t, num)],
                Some((box_contra_t, box_contra_i))
            ),
            &[],
            Retry::Never
        )
        .inconsistent
    );
    // With T fixed to String (via invariant Box<T> = Box<String>), Box<? super String> does NOT fit Box<? super Integer>.
    let box_t_inv = japp(db, "test", "Box", &[inv(t)]);
    assert!(
        solve_joint(
            &ctx,
            &java_problem(
                owner,
                vec![vec![]],
                vec![(box_t_inv, box_s)],
                Some((box_contra_t, box_contra_i))
            ),
            &[],
            Retry::Never
        )
        .inconsistent
    );

    let bounded_star = japp(db, "test", "BoundedNumBox", &[TypeArg::Star]);
    let bounded_cov_num = japp(db, "test", "BoundedNumBox", &[cov(num)]);
    let bounded_cov_str = japp(db, "test", "BoundedNumBox", &[cov(s)]);
    assert!(
        !solve_joint(
            &ctx,
            &java_problem(
                owner,
                vec![vec![]],
                vec![(t, s)],
                Some((bounded_star, bounded_cov_num))
            ),
            &[],
            Retry::Never
        )
        .inconsistent
    );
    assert!(
        solve_joint(
            &ctx,
            &java_problem(
                owner,
                vec![vec![]],
                vec![(t, s)],
                Some((bounded_star, bounded_cov_str))
            ),
            &[],
            Retry::Never
        )
        .inconsistent
    );
}

#[test]
fn java_joined_nested_call_ignores_error_and_unrelated_arguments() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);

    let inner = nested_call(
        exprs[0],
        inner_owner,
        vec![vec![]],
        vec![(i, s), (u, Type::new_error(db)), (u, s)],
        box_u,
    );
    let p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(box_t, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(&ctx, &p, &[join_call_at(0, inner)], Retry::WithoutTarget);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(s)])]);
}

#[test]
fn java_capture_propagated_return_contravariant_wildcard_and_non_applied_return() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");

    let inner_contra = nested_call(
        exprs[0],
        inner_owner,
        vec![vec![]],
        vec![(u, i)],
        japp(db, "test", "Box", &[contra(u)]),
    );
    let p_contra = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(japp(db, "test", "Box", &[inv(t)]), Type::new_error(db))],
        None,
    );
    let sol_contra = solve_joint(
        &ctx,
        &p_contra,
        &[join_call_at(0, inner_contra)],
        Retry::WithoutTarget,
    );
    assert!(!sol_contra.inconsistent);
    assert_eq!(sol_contra.denotable, vec![false]);

    let arr_u = crate::common::array_ty(db, u);
    let arr_t = crate::common::array_ty(db, t);
    let inner_arr = nested_call(exprs[1], inner_owner, vec![vec![]], vec![(u, s)], arr_u);
    let p_arr = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(arr_t, Type::new_error(db))],
        None,
    );
    let sol_arr = solve_joint(
        &ctx,
        &p_arr,
        &[join_call_at(0, inner_arr)],
        Retry::WithoutTarget,
    );
    assert!(!sol_arr.inconsistent);
    assert_eq!(sol_arr.types, vec![Some(s)]);
    assert_eq!(sol_arr.nested, vec![(exprs[1], vec![Some(s)])]);
}

#[test]
fn java_nested_call_declared_bound_violation_fails_joint_solve() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let num = jcls(db, "java.lang", "Number");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);

    let inner = nested_call(exprs[0], inner_owner, vec![vec![num]], vec![(u, s)], box_u);
    let p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(box_t, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(&ctx, &p, &[join_call_at(0, inner)], Retry::Never);

    assert!(sol.inconsistent);
    assert!(sol.violates_declared_bound);
}

#[test]
fn resolves_eagerly_covers_additional_wrappers_and_nested_wrapper_chain() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);

    for (wrapper_name, prim) in [
        ("Boolean", PrimitiveType::Boolean),
        ("Byte", PrimitiveType::Byte),
        ("Short", PrimitiveType::Short),
        ("Character", PrimitiveType::Char),
        ("Long", PrimitiveType::Long),
        ("Float", PrimitiveType::Float),
        ("Double", PrimitiveType::Double),
    ] {
        let wrapper = jcls(db, "java.lang", wrapper_name);
        let call = nested_call(exprs[0], owner, vec![vec![]], vec![(t, wrapper)], t);
        assert!(
            resolves_eagerly(&ctx, &call, prim_ty(db, prim)),
            "expected eager resolution for {wrapper_name} -> {prim:?}"
        );
    }

    let inner = nested_call(
        exprs[1],
        inner_owner,
        vec![vec![]],
        vec![(u, jcls(db, "java.lang", "Double"))],
        u,
    );
    let mut chained = nested_call(
        exprs[2],
        owner,
        vec![vec![]],
        vec![(t, Type::new_error(db))],
        t,
    );
    chained.joined.push(join_call_at(0, inner));
    assert!(resolves_eagerly(
        &ctx,
        &chained,
        prim_ty(db, PrimitiveType::Double)
    ));
}
