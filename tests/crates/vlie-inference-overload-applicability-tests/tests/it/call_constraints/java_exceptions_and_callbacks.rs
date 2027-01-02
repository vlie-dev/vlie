// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `callback_exceptions`, `Exceptions`, `JoinedKind::Lambda`,
//! `JoinedKind::MethodRef`, `mismatched_argument`, and `Influence` reachability
//! in Java `solve` / `solve_joint`.

use std::cell::Cell;

use vlie_hir_queries::ExprId;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{BranchResult, JoinedLambda, ReferencedMethod};
use vlie_inference_context::walk_query_hooks::CallbackThrownProvider;
use vlie_inference_overload_applicability::call_constraints::{
    Exceptions, Joined, JoinedKind, JoinedReference, LambdaResult, Retry, callback_exceptions,
    solve, solve_joint,
};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::{
    body_exprs, contra, cov, inter_ty, inv, japp, java_ctx, java_db, java_problem, jcls, kcls,
    kotlin_ctx, kotlin_db, kotlin_problem, nested_call, tparam,
};
use crate::common::{prim_ty, resolve_class, unit_ty};

thread_local! {
    static CALLBACK_THROWN_ACTIVE: Cell<bool> = const { Cell::new(false) };
}

struct CallbackThrownGuard;

impl CallbackThrownGuard {
    fn activate() -> Self {
        CALLBACK_THROWN_ACTIVE.with(|flag| flag.set(true));
        Self
    }
}

impl Drop for CallbackThrownGuard {
    fn drop(&mut self) {
        CALLBACK_THROWN_ACTIVE.with(|flag| flag.set(false));
    }
}

fn provide_callback_thrown<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<Type<'db>>> {
    if !CALLBACK_THROWN_ACTIVE.with(Cell::get) {
        return None;
    }
    let ty = *ctx.in_progress.assignment_targets.get(&arg)?;
    Some(match ty.kind(ctx.db) {
        TypeKind::Unit => Vec::new(),
        TypeKind::Intersection(parts) => parts.to_vec(),
        _ => vec![ty],
    })
}

inventory::submit! {
    CallbackThrownProvider {
        callback_thrown: provide_callback_thrown,
    }
}

fn j_lambda<'db>(
    pair: usize,
    params: Option<Vec<Type<'db>>>,
    results: Vec<LambdaResult<'db>>,
) -> Joined<'db> {
    Joined {
        pair,
        kind: JoinedKind::Lambda(JoinedLambda { params, results }),
    }
}

fn j_mref_sig<'db>(pair: usize, params: &[Type<'db>], ret: Type<'db>) -> Joined<'db> {
    Joined {
        pair,
        kind: JoinedKind::MethodRef(JoinedReference::Signature {
            params: params.into(),
            ret,
        }),
    }
}

#[test]
fn callback_exceptions_returns_empty_when_hook_yields_nothing() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let s = jcls(db, "java.lang", "String");

    assert!(callback_exceptions(&ctx, &[s, s], &[exprs[0], exprs[1]]).is_empty());
}

#[test]
fn callback_exceptions_collects_matching_indices_and_thrown_lists() {
    let _guard = CallbackThrownGuard::activate();
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let s = jcls(db, "java.lang", "String");
    let io_exc = jcls(db, "java.io", "IOException");
    let sql_exc = jcls(db, "java.sql", "SQLException");
    let both = inter_ty(db, &[io_exc, sql_exc], Nullability::Unknown);

    let p0 = jcls(db, "java.lang", "Runnable");
    let p1 = japp(db, "java.util.function", "Supplier", &[inv(s)]);
    let p2 = jcls(db, "java.lang", "Object");
    let p3 = japp(db, "java.util.function", "Consumer", &[inv(s)]);

    ctx.in_progress.assignment_targets.insert(exprs[1], io_exc);
    ctx.in_progress.assignment_targets.insert(exprs[3], both);

    let out = callback_exceptions(
        &ctx,
        &[p0, p1, p2, p3],
        &[exprs[0], exprs[1], exprs[2], exprs[3]],
    );
    assert_eq!(
        out,
        vec![(1, p1, vec![io_exc]), (3, p3, vec![io_exc, sql_exc])]
    );
}

#[test]
fn callback_exceptions_preserves_empty_thrown_list_and_respects_shorter_slice() {
    let _guard = CallbackThrownGuard::activate();
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let io_exc = jcls(db, "java.io", "IOException");
    let r = jcls(db, "java.lang", "Runnable");

    ctx.in_progress
        .assignment_targets
        .insert(exprs[0], unit_ty(db));
    ctx.in_progress.assignment_targets.insert(exprs[1], io_exc);
    ctx.in_progress.assignment_targets.insert(exprs[2], io_exc);

    assert_eq!(
        callback_exceptions(&ctx, &[r], &[exprs[0], exprs[1]]),
        vec![(0, r, Vec::new())]
    );
    assert_eq!(
        callback_exceptions(&ctx, &[r, r, r], &[exprs[0], exprs[1]]),
        vec![(0, r, Vec::new()), (1, r, vec![io_exc])]
    );
}

#[test]
fn java_throws_type_param_defaults_falls_back_and_prefers_lower_bound() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let e = tparam(db, owner, 0, Nullability::Unknown);
    let exc = jcls(db, "java.lang", "Exception");
    let rt = jcls(db, "java.lang", "RuntimeException");
    let io_exc = jcls(db, "java.io", "IOException");
    let cls_e = japp(db, "java.lang", "Class", &[inv(e)]);
    let cls_io = japp(db, "java.lang", "Class", &[inv(io_exc)]);

    let mut default_rt = java_problem(owner, vec![vec![exc]], vec![], None);
    default_rt.exceptions.throws = vec![0];
    let sol_rt = solve(&ctx, &default_rt);
    assert!(!sol_rt.inconsistent);
    assert_eq!(sol_rt.types, vec![Some(rt)]);

    let mut checked_upper = java_problem(owner, vec![vec![io_exc]], vec![], None);
    checked_upper.exceptions.throws = vec![0];
    let sol_io = solve(&ctx, &checked_upper);
    assert!(!sol_io.inconsistent);
    assert_eq!(sol_io.types, vec![Some(io_exc)]);

    let mut with_lower = java_problem(owner, vec![vec![exc]], vec![(cls_e, cls_io)], None);
    with_lower.exceptions.throws = vec![0];
    let sol_lower = solve(&ctx, &with_lower);
    assert!(!sol_lower.inconsistent);
    assert_eq!(sol_lower.types, vec![Some(io_exc)]);
    assert_eq!(sol_lower.informed, vec![true]);

    let s = jcls(db, "java.lang", "String");
    let mut oob = java_problem(owner, vec![vec![]], vec![(e, s)], None);
    oob.exceptions.throws = vec![9];
    assert_eq!(solve(&ctx, &oob).types, vec![Some(s)]);
}

#[test]
fn java_callback_checked_exceptions_bound_open_throws_and_compute_lub() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let e = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let exc = jcls(db, "java.lang", "Exception");
    let rt = jcls(db, "java.lang", "RuntimeException");
    let io_exc = jcls(db, "java.io", "IOException");
    let sql_exc = jcls(db, "java.sql", "SQLException");
    let supplier = japp(db, "test", "ThrowingSupplier", &[inv(t), inv(e)]);

    let mut single = java_problem(owner, vec![vec![], vec![exc]], vec![], Some((t, s)));
    single.exceptions.callbacks = vec![(0, supplier, vec![io_exc])];
    let sol_single = solve(&ctx, &single);
    assert!(!sol_single.inconsistent);
    assert_eq!(sol_single.types, vec![Some(s), Some(io_exc)]);
    assert_eq!(sol_single.informed, vec![true, true]);

    let mut none_thrown = java_problem(owner, vec![vec![], vec![exc]], vec![], Some((t, s)));
    none_thrown.exceptions.callbacks = vec![(0, supplier, Vec::new())];
    let sol_none = solve(&ctx, &none_thrown);
    assert!(!sol_none.inconsistent);
    assert_eq!(sol_none.types, vec![Some(s), Some(rt)]);

    let mut multi = java_problem(owner, vec![vec![], vec![exc]], vec![], Some((t, s)));
    multi.exceptions.callbacks = vec![(0, supplier, vec![io_exc, sql_exc])];
    let sol_multi = solve(&ctx, &multi);
    assert!(!sol_multi.inconsistent);
    assert_eq!(sol_multi.types, vec![Some(s), Some(exc)]);
}

#[test]
fn java_callback_exception_covered_by_proper_clause_entry_does_not_bound_open_var() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let e = tparam(db, owner, 0, Nullability::Unknown);
    let exc = jcls(db, "java.lang", "Exception");
    let rt = jcls(db, "java.lang", "RuntimeException");
    let fnf = jcls(db, "java.io", "FileNotFoundException");
    let sql = jcls(db, "java.sql", "SQLException");
    let dual = japp(db, "test", "DualThrowing", &[inv(e)]);

    let mut covered_only = java_problem(owner, vec![vec![exc]], vec![], None);
    covered_only.exceptions.callbacks = vec![(0, dual, vec![fnf])];
    let sol_covered = solve(&ctx, &covered_only);
    assert!(!sol_covered.inconsistent);
    assert_eq!(sol_covered.types, vec![Some(rt)]);

    let mut mixed = java_problem(owner, vec![vec![exc]], vec![], None);
    mixed.exceptions.callbacks = vec![(0, dual, vec![fnf, sql])];
    let sol_mixed = solve(&ctx, &mixed);
    assert!(!sol_mixed.inconsistent);
    assert_eq!(sol_mixed.types, vec![Some(sql)]);
}

#[test]
fn java_callback_exceptions_ignores_non_functional_proper_only_and_kotlin_context() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let io_exc = jcls(db, "java.io", "IOException");
    let closed_supplier = japp(db, "test", "ThrowingSupplier", &[inv(s), inv(io_exc)]);

    let mut p = java_problem(owner, vec![vec![]], vec![(t, s)], None);
    p.exceptions.callbacks = vec![(0, s, vec![io_exc]), (1, closed_supplier, vec![io_exc])];
    let sol = solve(&ctx, &p);
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s)]);

    let (_kdb_owner, ksf) = kotlin_db();
    let kdb = _kdb_owner.db();
    let kctx = kotlin_ctx(kdb, ksf);
    let kowner = resolve_class(kdb, "test", "Box");
    let kt = tparam(kdb, kowner, 0, Nullability::NotNull);
    let ks = kcls(kdb, "kotlin", "String");
    let mut kp = kotlin_problem(kowner, vec![vec![]], vec![(kt, ks)], None);
    kp.exceptions = Exceptions {
        throws: vec![0],
        callbacks: vec![(0, ks, vec![ks])],
    };
    let ksol = solve(&kctx, &kp);
    assert!(!ksol.inconsistent);
    assert_eq!(ksol.types, vec![Some(ks)]);
}

#[test]
fn java_joined_explicit_lambda_constrains_parameters_return_and_handles_edge_cases() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let r = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let obj = jcls(db, "java.lang", "Object");
    let fn_tr = japp(db, "java.util.function", "Function", &[inv(t), inv(r)]);
    let p = java_problem(
        owner,
        vec![vec![], vec![]],
        vec![(fn_tr, Type::new_error(db))],
        None,
    );

    let ok = solve_joint(
        &ctx,
        &p,
        &[j_lambda(0, Some(vec![s]), vec![LambdaResult::Type(i)])],
        Retry::WithoutTarget,
    );
    assert!(!ok.inconsistent);
    assert_eq!(ok.types, vec![Some(s), Some(i)]);
    assert_eq!(ok.informed, vec![true, true]);

    let wrong_arity = solve_joint(
        &ctx,
        &p,
        &[j_lambda(0, Some(vec![s, i]), vec![LambdaResult::Type(i)])],
        Retry::WithoutTarget,
    );
    assert!(!wrong_arity.inconsistent);
    assert_eq!(wrong_arity.types, vec![Some(obj), Some(obj)]);

    let err_param = solve_joint(
        &ctx,
        &p,
        &[j_lambda(
            0,
            Some(vec![Type::new_error(db)]),
            vec![LambdaResult::Type(i)],
        )],
        Retry::WithoutTarget,
    );
    assert!(!err_param.inconsistent);
    assert_eq!(err_param.types, vec![Some(obj), Some(i)]);
}

#[test]
fn java_joined_implicit_stuck_lambda_releases_after_input_fixation() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let r = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let l = jcls(db, "java.lang", "Long");
    let num = jcls(db, "java.lang", "Number");
    let fn_tr = japp(db, "java.util.function", "Function", &[inv(t), inv(r)]);

    let p = java_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, s), (fn_tr, Type::new_error(db))],
        None,
    );
    let sol = solve_joint(
        &ctx,
        &p,
        &[j_lambda(
            1,
            None,
            vec![LambdaResult::Type(i), LambdaResult::Type(l)],
        )],
        Retry::WithoutTarget,
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s), Some(num)]);
    assert_eq!(sol.mismatched_argument, None);
}

#[test]
fn java_joined_explicit_lambda_against_wildcard_functional_target() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let r = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let num = jcls(db, "java.lang", "Number");
    let obj = jcls(db, "java.lang", "Object");
    let fn_wc = japp(db, "java.util.function", "Function", &[contra(t), cov(r)]);

    let ok_p = java_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, i), (fn_wc, Type::new_error(db))],
        None,
    );
    let ok_sol = solve_joint(
        &ctx,
        &ok_p,
        &[j_lambda(1, Some(vec![num]), vec![LambdaResult::Type(s)])],
        Retry::WithoutTarget,
    );
    assert!(!ok_sol.inconsistent);
    assert_eq!(ok_sol.types, vec![Some(i), Some(s)]);

    let bad_p = java_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, obj), (fn_wc, Type::new_error(db))],
        None,
    );
    let bad_sol = solve_joint(
        &ctx,
        &bad_p,
        &[j_lambda(1, Some(vec![s]), vec![LambdaResult::Type(i)])],
        Retry::WithoutTarget,
    );
    assert!(bad_sol.inconsistent);
}

#[test]
fn java_joined_lambda_void_target_nested_call_result_and_branches() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let r = tparam(db, outer_owner, 1, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let l = jcls(db, "java.lang", "Long");
    let num = jcls(db, "java.lang", "Number");
    let box_s = japp(db, "test", "Box", &[inv(s)]);

    let consumer_t = japp(db, "java.util.function", "Consumer", &[inv(t)]);
    let void_p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(t, s), (consumer_t, Type::new_error(db))],
        None,
    );
    let void_sol = solve_joint(
        &ctx,
        &void_p,
        &[j_lambda(1, None, vec![LambdaResult::Type(i)])],
        Retry::WithoutTarget,
    );
    assert!(!void_sol.inconsistent);
    assert_eq!(void_sol.types, vec![Some(s)]);

    let fn_tr = japp(db, "java.util.function", "Function", &[inv(t), inv(r)]);
    let inner_box_u = japp(db, "test", "Box", &[inv(u)]);
    let inner = nested_call(
        exprs[0],
        inner_owner,
        vec![vec![]],
        vec![(u, s)],
        inner_box_u,
    );
    let call_p = java_problem(
        outer_owner,
        vec![vec![], vec![]],
        vec![(t, i), (fn_tr, Type::new_error(db))],
        None,
    );
    let call_sol = solve_joint(
        &ctx,
        &call_p,
        &[j_lambda(1, None, vec![LambdaResult::Call(Box::new(inner))])],
        Retry::WithoutTarget,
    );
    assert!(!call_sol.inconsistent);
    assert_eq!(call_sol.types, vec![Some(i), Some(box_s)]);
    assert_eq!(call_sol.nested, vec![(exprs[0], vec![Some(s)])]);

    let branch_p = java_problem(
        outer_owner,
        vec![vec![], vec![]],
        vec![(t, s), (fn_tr, Type::new_error(db))],
        None,
    );
    let branch_sol = solve_joint(
        &ctx,
        &branch_p,
        &[j_lambda(
            1,
            None,
            vec![LambdaResult::Branches(Box::new([
                BranchResult {
                    value: LambdaResult::Type(i),
                    nullable_target: false,
                },
                BranchResult {
                    value: LambdaResult::Type(l),
                    nullable_target: false,
                },
            ]))],
        )],
        Retry::WithoutTarget,
    );
    assert!(!branch_sol.inconsistent);
    assert_eq!(branch_sol.types, vec![Some(s), Some(num)]);
}

#[test]
fn java_joined_stuck_lambda_mismatched_argument_vs_incorporation_conflict() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let r = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");

    let fn_tt = japp(db, "java.util.function", "Function", &[inv(t), inv(t)]);
    let p_mismatch = java_problem(
        owner,
        vec![vec![]],
        vec![(t, i), (fn_tt, Type::new_error(db))],
        None,
    );
    let sol_mismatch = solve_joint(
        &ctx,
        &p_mismatch,
        &[j_lambda(1, None, vec![LambdaResult::Type(s)])],
        Retry::Never,
    );
    assert!(sol_mismatch.inconsistent);
    assert_eq!(sol_mismatch.mismatched_argument, Some(1));

    let fn_tr = japp(db, "java.util.function", "Function", &[inv(t), inv(r)]);
    let p_inc = java_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, s), (fn_tr, Type::new_error(db))],
        Some((r, i)),
    );
    let sol_inc = solve_joint(
        &ctx,
        &p_inc,
        &[j_lambda(1, None, vec![LambdaResult::Type(s)])],
        Retry::Never,
    );
    assert!(sol_inc.inconsistent);
    assert_eq!(sol_inc.mismatched_argument, None);
}

#[test]
fn java_joined_method_ref_signature_releases_unboxes_and_flags_mismatched_argument() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let r = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let p_long = prim_ty(db, PrimitiveType::Long);
    let fn_tr = japp(db, "java.util.function", "Function", &[inv(t), inv(r)]);

    let p_s = java_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, s), (fn_tr, Type::new_error(db))],
        None,
    );
    let sol_ok = solve_joint(&ctx, &p_s, &[j_mref_sig(1, &[s], i)], Retry::WithoutTarget);
    assert!(!sol_ok.inconsistent);
    assert_eq!(sol_ok.types, vec![Some(s), Some(i)]);
    assert_eq!(sol_ok.mismatched_argument, None);

    let p_i = java_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, i), (fn_tr, Type::new_error(db))],
        None,
    );
    let sol_bad = solve_joint(&ctx, &p_i, &[j_mref_sig(1, &[s], i)], Retry::Never);
    assert!(sol_bad.inconsistent);
    assert_eq!(sol_bad.mismatched_argument, Some(1));

    let sol_widen = solve_joint(
        &ctx,
        &p_i,
        &[j_mref_sig(1, &[p_long], s)],
        Retry::WithoutTarget,
    );
    assert!(!sol_widen.inconsistent);
    assert_eq!(sol_widen.types, vec![Some(i), Some(s)]);
}

#[test]
fn java_joined_method_ref_signature_void_sam_wildcard_return_and_non_sam() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let r = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let obj = jcls(db, "java.lang", "Object");

    let consumer_t = japp(db, "java.util.function", "Consumer", &[inv(t)]);
    let p_void = java_problem(
        owner,
        vec![vec![]],
        vec![(t, s), (consumer_t, Type::new_error(db))],
        None,
    );
    let sol_void = solve_joint(
        &ctx,
        &p_void,
        &[j_mref_sig(1, &[s], i)],
        Retry::WithoutTarget,
    );
    assert!(!sol_void.inconsistent);
    assert_eq!(sol_void.types, vec![Some(s)]);

    let box_star = japp(db, "test", "Box", &[TypeArg::Star]);
    let box_r = japp(db, "test", "Box", &[inv(r)]);
    let fn_box = japp(db, "java.util.function", "Function", &[inv(t), inv(box_r)]);
    let p_wc = java_problem(
        owner,
        vec![vec![], vec![]],
        vec![(t, s), (fn_box, Type::new_error(db))],
        None,
    );
    let sol_wc = solve_joint(
        &ctx,
        &p_wc,
        &[j_mref_sig(1, &[s], box_star)],
        Retry::WithoutTarget,
    );
    assert!(!sol_wc.inconsistent);
    assert_eq!(sol_wc.types, vec![Some(s), Some(obj)]);
    assert_eq!(sol_wc.denotable, vec![true, false]);

    let non_sam_p = java_problem(
        owner,
        vec![vec![]],
        vec![(s, Type::new_error(db)), (t, s)],
        None,
    );
    let sol_non_sam = solve_joint(
        &ctx,
        &non_sam_p,
        &[j_mref_sig(0, &[s], i)],
        Retry::WithoutTarget,
    );
    assert!(!sol_non_sam.inconsistent);
    assert_eq!(sol_non_sam.types, vec![Some(s)]);
}

#[test]
fn java_joined_method_ref_generic_bound_and_unbound_instance() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let outer_owner = resolve_class(db, "test", "Helper");
    let ref_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let u = tparam(db, outer_owner, 1, Nullability::Unknown);
    let r = tparam(db, outer_owner, 2, Nullability::Unknown);
    let x = tparam(db, ref_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let box_x = japp(db, "test", "Box", &[inv(x)]);
    let box_s = japp(db, "test", "Box", &[inv(s)]);

    let fn_tr = japp(db, "java.util.function", "Function", &[inv(t), inv(r)]);
    let p_bound = java_problem(
        outer_owner,
        vec![vec![], vec![], vec![]],
        vec![(t, s), (u, i), (fn_tr, Type::new_error(db))],
        None,
    );
    let j_bound = Joined {
        pair: 2,
        kind: JoinedKind::MethodRef(JoinedReference::Generic(ReferencedMethod {
            owner: ref_owner,
            declared_bounds: vec![vec![]],
            params: vec![x],
            ret: box_x,
            receiver: None,
        })),
    };
    let sol_bound = solve_joint(&ctx, &p_bound, &[j_bound], Retry::WithoutTarget);
    assert!(!sol_bound.inconsistent);
    assert_eq!(sol_bound.types, vec![Some(s), Some(i), Some(box_s)]);

    let bifn = japp(
        db,
        "java.util.function",
        "BiFunction",
        &[inv(t), inv(u), inv(r)],
    );
    let p_unbound = java_problem(
        outer_owner,
        vec![vec![], vec![], vec![]],
        vec![(t, i), (u, s), (bifn, Type::new_error(db))],
        None,
    );
    let j_unbound = Joined {
        pair: 2,
        kind: JoinedKind::MethodRef(JoinedReference::Generic(ReferencedMethod {
            owner: ref_owner,
            declared_bounds: vec![vec![]],
            params: vec![x],
            ret: box_x,
            receiver: Some(i),
        })),
    };
    let sol_unbound = solve_joint(&ctx, &p_unbound, &[j_unbound], Retry::WithoutTarget);
    assert!(!sol_unbound.inconsistent);
    assert_eq!(sol_unbound.types, vec![Some(i), Some(s), Some(box_s)]);
}

#[test]
fn java_influence_graph_tracks_declared_bound_and_nested_call_reachability() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let a = tparam(db, outer_owner, 0, Nullability::Unknown);
    let c = tparam(db, outer_owner, 2, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let list_a = japp(db, "java.util", "List", &[inv(a)]);
    let box_a = japp(db, "test", "Box", &[inv(a)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);

    let inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![(u, s)], box_u);
    let p = java_problem(
        outer_owner,
        vec![vec![], vec![list_a], vec![]],
        vec![(box_a, Type::new_error(db)), (c, s)],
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
    assert!(sol.influence.reaches((None, 0), (Some(exprs[0]), 0)));
    assert!(sol.influence.reaches((Some(exprs[0]), 0), (None, 0)));
    assert!(sol.influence.reaches((None, 1), (None, 0)));
    assert!(sol.influence.reaches((None, 1), (Some(exprs[0]), 0)));
    assert!(!sol.influence.reaches((None, 2), (None, 0)));
    assert!(!sol.influence.reaches((None, 0), (None, 2)));

    let (_kdb_owner, ksf) = kotlin_db();
    let kdb = _kdb_owner.db();
    let kctx = kotlin_ctx(kdb, ksf);
    let kowner = resolve_class(kdb, "test", "Box");
    let kt = tparam(kdb, kowner, 0, Nullability::NotNull);
    let ks = kcls(kdb, "kotlin", "String");
    let ksol = solve_joint(
        &kctx,
        &kotlin_problem(kowner, vec![vec![]], vec![(kt, ks)], None),
        &[],
        Retry::WithoutTarget,
    );
    assert!(ksol.influence.keys.is_empty());
    assert!(ksol.influence.reach.is_empty());
}

#[test]
fn java_joined_lambda_non_functional_eager_call_and_nested_branch_call() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Helper");
    let inner_owner = resolve_class(db, "test", "Box");
    let t = tparam(db, outer_owner, 0, Nullability::Unknown);
    let r = tparam(db, outer_owner, 1, Nullability::Unknown);
    let u = tparam(db, inner_owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let box_star = japp(db, "test", "Box", &[TypeArg::Star]);
    let box_s = japp(db, "test", "Box", &[inv(s)]);
    let box_u = japp(db, "test", "Box", &[inv(u)]);

    let non_fn_p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(s, Type::new_error(db)), (t, s)],
        None,
    );
    let non_fn_sol = solve_joint(
        &ctx,
        &non_fn_p,
        &[j_lambda(0, Some(vec![s]), vec![LambdaResult::Type(s)])],
        Retry::WithoutTarget,
    );
    assert!(!non_fn_sol.inconsistent);
    assert_eq!(non_fn_sol.types, vec![Some(s)]);

    let fn_t_boxs = japp(db, "java.util.function", "Function", &[inv(t), inv(box_s)]);
    let eager_inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![(u, box_star)], u);
    let eager_p = java_problem(
        outer_owner,
        vec![vec![]],
        vec![(t, s), (fn_t_boxs, Type::new_error(db))],
        None,
    );
    let eager_sol = solve_joint(
        &ctx,
        &eager_p,
        &[j_lambda(
            1,
            Some(vec![s]),
            vec![LambdaResult::Call(Box::new(eager_inner))],
        )],
        Retry::Never,
    );
    assert!(eager_sol.inconsistent);

    let fn_tr = japp(db, "java.util.function", "Function", &[inv(t), inv(r)]);
    let branch_inner = nested_call(exprs[1], inner_owner, vec![vec![]], vec![(u, s)], box_u);
    let branch_p = java_problem(
        outer_owner,
        vec![vec![], vec![]],
        vec![(t, i), (fn_tr, Type::new_error(db))],
        None,
    );
    let branch_sol = solve_joint(
        &ctx,
        &branch_p,
        &[j_lambda(
            1,
            None,
            vec![LambdaResult::Branches(Box::new([
                BranchResult {
                    value: LambdaResult::Call(Box::new(branch_inner)),
                    nullable_target: false,
                },
                BranchResult {
                    value: LambdaResult::Branches(Box::new([])),
                    nullable_target: false,
                },
            ]))],
        )],
        Retry::WithoutTarget,
    );
    assert!(!branch_sol.inconsistent);
    assert_eq!(branch_sol.types, vec![Some(i), Some(box_s)]);
    assert_eq!(branch_sol.nested, vec![(exprs[1], vec![Some(s)])]);
}
