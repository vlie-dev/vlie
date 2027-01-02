// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Java `solve`, `solve_joint`, `solve_as_subtyping`, retry
//! modes, declared bounds, F-bounded polymorphism, exact type arguments,
//! blind/erroneous variables, dependent `informed` propagation, denotability,
//! and unchecked conversion handling.

use vlie_inference_constraints::CompletionMode;
use vlie_inference_overload_applicability::call_constraints::{
    Retry, solve, solve_as_subtyping, solve_joint,
};
use vlie_type_model::{CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::{cap_ty, cov, fn_ty, inv, japp, java_ctx, java_db, java_problem, jcls, tparam};
use crate::common::{prim_ty, resolve_class, unit_ty};

#[test]
fn java_single_variable_infers_from_argument_type() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");

    let sol = solve(&ctx, &java_problem(owner, vec![vec![]], vec![(t, s)], None));
    assert!(!sol.inconsistent);
    assert!(!sol.unsettled);
    assert_eq!(sol.types, vec![Some(s)]);
    assert_eq!(sol.informed, vec![true]);
    assert_eq!(sol.denotable, vec![true]);
    assert!(!sol.violates_declared_bound);
    assert!(sol.declared_bound_violations.is_empty());
    assert!(!sol.target_contradicted);
    assert!(!sol.target_irreducible);
    assert!(!sol.completed_partially);
    assert!(!sol.unchecked_conversion);
}

#[test]
fn java_primitive_argument_boxes_to_wrapper_type() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let p_int = prim_ty(db, PrimitiveType::Int);
    let boxed_int = jcls(db, "java.lang", "Integer");

    let sol = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, p_int)], None),
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(boxed_int)]);
    assert_eq!(sol.informed, vec![true]);
}

#[test]
fn java_null_argument_leaves_variable_uninformed_and_defaults_to_object() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let obj = jcls(db, "java.lang", "Object");
    let null = Type::java_null_type(db);

    let full = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, null)], None),
    );
    assert!(!full.inconsistent);
    assert_eq!(full.types, vec![Some(obj)]);
    assert_eq!(full.informed, vec![false]);

    let mut app_p = java_problem(owner, vec![vec![]], vec![(t, null)], None);
    app_p.mode = CompletionMode::Applicability;
    let partial = solve(&ctx, &app_p);
    assert!(!partial.inconsistent);
    assert_eq!(partial.types, vec![None]);
    assert!(partial.completed_partially);
}

#[test]
fn java_multi_variable_inference_resolves_all_parameters_independently() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let a = tparam(db, owner, 0, Nullability::Unknown);
    let b = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let pair_ab = japp(db, "test", "Pair", &[inv(a), inv(b)]);
    let pair_si = japp(db, "test", "Pair", &[inv(s), inv(i)]);

    let sol = solve(
        &ctx,
        &java_problem(owner, vec![vec![], vec![]], vec![(pair_ab, pair_si)], None),
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s), Some(i)]);
    assert_eq!(sol.informed, vec![true, true]);
    assert_eq!(sol.denotable, vec![true, true]);
}

#[test]
fn java_lub_across_multiple_arguments_for_single_variable() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let i = jcls(db, "java.lang", "Integer");
    let l = jcls(db, "java.lang", "Long");
    let num = jcls(db, "java.lang", "Number");

    let sol = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, i), (t, l)], None),
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(num)]);
    assert_eq!(sol.informed, vec![true]);
}

#[test]
fn java_declared_bound_satisfied_and_violated_records_violation_indices() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let a = tparam(db, owner, 0, Nullability::Unknown);
    let b = tparam(db, owner, 1, Nullability::Unknown);
    let num = jcls(db, "java.lang", "Number");
    let i = jcls(db, "java.lang", "Integer");
    let s = jcls(db, "java.lang", "String");

    let ok = solve(
        &ctx,
        &java_problem(owner, vec![vec![num]], vec![(a, i)], None),
    );
    assert!(!ok.inconsistent);
    assert!(!ok.violates_declared_bound);
    assert!(ok.declared_bound_violations.is_empty());
    assert_eq!(ok.types, vec![Some(i)]);

    let bad0 = solve(
        &ctx,
        &java_problem(owner, vec![vec![num]], vec![(a, s)], None),
    );
    assert!(bad0.inconsistent);
    assert!(bad0.violates_declared_bound);
    assert_eq!(bad0.declared_bound_violations, vec![0]);

    let bad1 = solve(
        &ctx,
        &java_problem(owner, vec![vec![], vec![num]], vec![(a, s), (b, s)], None),
    );
    assert!(bad1.inconsistent);
    assert!(bad1.violates_declared_bound);
    assert_eq!(bad1.declared_bound_violations, vec![1]);
}

#[test]
fn java_f_bounded_polymorphism_satisfied_violated_and_upper_only() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let comp_t = japp(db, "java.lang", "Comparable", &[inv(t)]);
    let s = jcls(db, "java.lang", "String");
    let obj = jcls(db, "java.lang", "Object");

    let ok = solve(
        &ctx,
        &java_problem(owner, vec![vec![comp_t]], vec![(t, s)], None),
    );
    assert!(!ok.inconsistent);
    assert_eq!(ok.types, vec![Some(s)]);
    assert!(!ok.violates_declared_bound);

    let bad = solve(
        &ctx,
        &java_problem(owner, vec![vec![comp_t]], vec![(t, obj)], None),
    );
    assert!(bad.inconsistent);
    assert!(bad.violates_declared_bound);
    assert_eq!(bad.declared_bound_violations, vec![0]);

    let upper_only = solve(&ctx, &java_problem(owner, vec![vec![comp_t]], vec![], None));
    assert!(!upper_only.inconsistent);
    assert_eq!(upper_only.informed, vec![false]);
    let comp_cls = resolve_class(db, "java.lang", "Comparable");
    assert!(matches!(
        upper_only.types[0].map(|ty| ty.kind(db)),
        Some(TypeKind::Applied { base, args, .. }) if *base == comp_cls && args.len() == 1
    ));
}

#[test]
fn java_erroneous_declared_bound_is_ignored_instead_of_failing() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let err_bound = japp(db, "test", "Box", &[inv(Type::new_error(db))]);

    let sol = solve(
        &ctx,
        &java_problem(owner, vec![vec![err_bound]], vec![(t, s)], None),
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s)]);
    assert!(!sol.violates_declared_bound);
}

#[test]
fn java_exact_explicit_type_argument_pins_variable_checks_bound_and_handles_recursive() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let obj = jcls(db, "java.lang", "Object");
    let num = jcls(db, "java.lang", "Number");
    let comp_t = japp(db, "java.lang", "Comparable", &[inv(t)]);
    let comp_star = japp(db, "java.lang", "Comparable", &[TypeArg::Star]);

    let mut pinned = java_problem(owner, vec![vec![]], vec![(t, s)], None);
    pinned.exact = vec![(0, obj)];
    let sol = solve(&ctx, &pinned);
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(obj)]);

    let mut bad_bound = java_problem(owner, vec![vec![num]], vec![], None);
    bad_bound.exact = vec![(0, s)];
    let bad = solve(&ctx, &bad_bound);
    assert!(bad.inconsistent);
    assert!(bad.violates_declared_bound);
    assert_eq!(bad.declared_bound_violations, vec![0]);

    let mut err_exact = java_problem(owner, vec![vec![]], vec![(t, s)], None);
    err_exact.exact = vec![(0, Type::new_error(db))];
    let ignored = solve(&ctx, &err_exact);
    assert!(!ignored.inconsistent);
    assert_eq!(ignored.types, vec![Some(s)]);

    // `Comparable<?>` does not satisfy `T <: Comparable<T>`, whereas `String` does (`String <: Comparable<String>`).
    let mut bad_rec = java_problem(owner, vec![vec![comp_t]], vec![], None);
    bad_rec.exact = vec![(0, comp_star)];
    let sol_bad_rec = solve(&ctx, &bad_rec);
    assert!(sol_bad_rec.inconsistent);

    let mut good_rec = java_problem(owner, vec![vec![comp_t]], vec![], None);
    good_rec.exact = vec![(0, s)];
    let sol_good_rec = solve(&ctx, &good_rec);
    assert!(!sol_good_rec.inconsistent);
    assert_eq!(sol_good_rec.types, vec![Some(s)]);
}

#[test]
fn java_return_target_constrains_unsolved_variable() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let list_t = japp(db, "java.util", "List", &[inv(t)]);
    let list_s = japp(db, "java.util", "List", &[inv(s)]);

    let via_list = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![], Some((list_t, list_s))),
    );
    assert!(!via_list.inconsistent);
    assert_eq!(via_list.types, vec![Some(s)]);
    assert_eq!(via_list.informed, vec![true]);

    let direct = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![], Some((t, s))),
    );
    assert!(!direct.inconsistent);
    assert_eq!(direct.types, vec![Some(s)]);
    assert_eq!(direct.informed, vec![true]);
}

#[test]
fn java_retry_without_target_vs_never_on_reducible_target_contradiction() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");

    let p = java_problem(owner, vec![vec![]], vec![(t, s)], Some((t, i)));

    let retried = solve(&ctx, &p);
    assert!(!retried.inconsistent);
    assert!(retried.target_contradicted);
    assert!(!retried.target_irreducible);
    assert_eq!(retried.types, vec![Some(s)]);

    let strict = solve_joint(&ctx, &p, &[], Retry::Never);
    assert!(strict.inconsistent);
    assert!(!strict.target_contradicted);
    assert!(!strict.target_irreducible);
}

#[test]
fn java_retry_without_target_vs_never_on_irreducible_target() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let list_t = japp(db, "java.util", "List", &[inv(t)]);

    let p = java_problem(owner, vec![vec![]], vec![(t, s)], Some((list_t, i)));

    let retried = solve(&ctx, &p);
    assert!(!retried.inconsistent);
    assert!(!retried.target_contradicted);
    assert!(!retried.target_irreducible);
    assert_eq!(retried.types, vec![Some(s)]);

    let strict = solve_joint(&ctx, &p, &[], Retry::Never);
    assert!(strict.inconsistent);
    assert!(strict.target_irreducible);
    assert!(!strict.target_contradicted);
}

#[test]
fn java_retry_without_target_reports_inconsistent_when_arguments_contradict_themselves() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_s = japp(db, "test", "Box", &[inv(s)]);
    let box_i = japp(db, "test", "Box", &[inv(i)]);

    let p = java_problem(
        owner,
        vec![vec![]],
        vec![(box_t, box_s), (box_t, box_i)],
        Some((t, i)),
    );
    let sol = solve(&ctx, &p);
    assert!(sol.inconsistent);
    assert!(!sol.target_contradicted);
}

#[test]
fn java_void_return_target_is_ignored_and_never_contradicts() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let obj = jcls(db, "java.lang", "Object");
    let void_ty = unit_ty(db);

    let with_arg = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, s)], Some((t, void_ty))),
    );
    assert!(!with_arg.inconsistent);
    assert!(!with_arg.target_contradicted);
    assert!(!with_arg.target_irreducible);
    assert_eq!(with_arg.types, vec![Some(s)]);
    assert_eq!(with_arg.informed, vec![true]);

    let no_arg = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![], Some((t, void_ty))),
    );
    assert!(!no_arg.inconsistent);
    assert_eq!(no_arg.types, vec![Some(obj)]);
    assert_eq!(no_arg.informed, vec![false]);
}

#[test]
fn java_erroneous_argument_or_target_marks_variable_blind_and_unresolved() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let a = tparam(db, owner, 0, Nullability::Unknown);
    let b = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let err = Type::new_error(db);

    let blind_arg = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(a, err)], None),
    );
    assert!(!blind_arg.inconsistent);
    assert_eq!(blind_arg.types, vec![None]);
    assert_eq!(blind_arg.informed, vec![false]);
    assert_eq!(blind_arg.inputs, vec![None]);
    assert!(blind_arg.resolutions[0].is_some());

    let informed_by_target = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(a, err)], Some((a, s))),
    );
    assert!(!informed_by_target.inconsistent);
    assert_eq!(informed_by_target.types, vec![Some(s)]);
    assert_eq!(informed_by_target.informed, vec![true]);

    let blind_target = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![], Some((a, err))),
    );
    assert!(!blind_target.inconsistent);
    assert_eq!(blind_target.types, vec![None]);
    assert_eq!(blind_target.informed, vec![false]);

    let partial_blind = solve(
        &ctx,
        &java_problem(owner, vec![vec![], vec![]], vec![(a, s), (b, err)], None),
    );
    assert!(!partial_blind.inconsistent);
    assert_eq!(partial_blind.types, vec![Some(s), None]);
    assert_eq!(partial_blind.informed, vec![true, false]);
}

#[test]
fn java_error_at_functional_interface_marks_only_result_blind_not_input() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let r = tparam(db, owner, 1, Nullability::Unknown);
    let num = jcls(db, "java.lang", "Number");
    let fn_tr = japp(db, "java.util.function", "Function", &[inv(t), inv(r)]);

    let sol = solve(
        &ctx,
        &java_problem(
            owner,
            vec![vec![num], vec![]],
            vec![(fn_tr, Type::new_error(db))],
            None,
        ),
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(num), None]);
    assert_eq!(sol.informed, vec![false, false]);
}

#[test]
fn java_already_typed_lambda_with_error_input_bounds_non_void_result_only() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let r = tparam(db, owner, 1, Nullability::Unknown);
    let num = jcls(db, "java.lang", "Number");
    let s = jcls(db, "java.lang", "String");
    let fn_tr = japp(db, "java.util.function", "Function", &[inv(t), inv(r)]);
    let err_input_fn = fn_ty(db, &[Type::new_error(db)], s);

    let sol = solve(
        &ctx,
        &java_problem(
            owner,
            vec![vec![num], vec![]],
            vec![(fn_tr, err_input_fn)],
            None,
        ),
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(num), Some(s)]);
    assert_eq!(sol.informed, vec![false, true]);

    let consumer_t = japp(db, "java.util.function", "Consumer", &[inv(t)]);
    let err_input_void = fn_ty(db, &[Type::new_error(db)], unit_ty(db));
    let void_sol = solve(
        &ctx,
        &java_problem(
            owner,
            vec![vec![num]],
            vec![(consumer_t, err_input_void)],
            None,
        ),
    );
    assert!(!void_sol.inconsistent);
    assert_eq!(void_sol.types, vec![Some(num)]);
}

#[test]
fn java_dependent_variable_informed_clears_when_dependency_is_uninformed() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let r = tparam(db, owner, 0, Nullability::Unknown);
    let v = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let coll_v = japp(db, "java.util", "Collection", &[inv(v)]);
    let set_star = japp(db, "java.util", "Set", &[TypeArg::Star]);
    let set_s = japp(db, "java.util", "Set", &[inv(s)]);

    let uninformed = solve(
        &ctx,
        &java_problem(
            owner,
            vec![vec![coll_v], vec![]],
            vec![],
            Some((r, set_star)),
        ),
    );
    assert!(!uninformed.inconsistent);
    assert_eq!(uninformed.informed, vec![false, false]);

    let informed = solve(
        &ctx,
        &java_problem(owner, vec![vec![coll_v], vec![]], vec![], Some((r, set_s))),
    );
    assert!(!informed.inconsistent);
    assert_eq!(informed.informed, vec![true, true]);
    assert_eq!(informed.types[1], Some(s));
}

#[test]
fn java_denotable_is_false_for_captured_argument_and_intersection_instantiation() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let num = jcls(db, "java.lang", "Number");
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_ext_num = japp(db, "test", "Box", &[cov(num)]);

    let cap_sol = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(box_t, box_ext_num)], None),
    );
    assert!(!cap_sol.inconsistent);
    assert_eq!(cap_sol.denotable, vec![false]);
    assert_eq!(cap_sol.types, vec![Some(num)]);
    assert!(matches!(
        cap_sol.inputs[0].map(|ty| ty.kind(db)),
        Some(TypeKind::Captured { .. })
    ));

    let a = jcls(db, "test", "BothTags");
    let b = jcls(db, "test", "OtherBothTags");
    let inter_sol = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, a), (t, b)], None),
    );
    assert!(!inter_sol.inconsistent);
    assert_eq!(inter_sol.denotable, vec![false]);
    assert!(matches!(
        inter_sol.types[0].map(|ty| ty.kind(db)),
        Some(TypeKind::Intersection(_))
    ));
}

#[test]
fn java_keep_target_captures_retains_enclosing_capture_in_solution_types() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let mut ctx = java_ctx(db, sf);
    ctx.keep_target_captures = true;

    let owner = resolve_class(db, "test", "Helper");
    let box_cls = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let num = jcls(db, "java.lang", "Number");
    let target_cap = cap_ty(
        db,
        box_cls,
        0,
        num,
        None,
        CaptureSite::Receiver,
        Nullability::Unknown,
    );

    let sol = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![], Some((t, target_cap))),
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(target_cap)]);
    assert_eq!(sol.denotable, vec![false]);
}

#[test]
fn java_unchecked_conversion_flags_argument_unchecked_and_ignores_target_only_unchecked() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let obj = jcls(db, "java.lang", "Object");
    let list_t = japp(db, "java.util", "List", &[inv(t)]);
    let raw_list = jcls(db, "java.util", "List");
    let list_s = japp(db, "java.util", "List", &[inv(s)]);

    let arg_unchecked = solve(
        &ctx,
        &java_problem(
            owner,
            vec![vec![]],
            vec![(list_t, raw_list)],
            Some((list_t, list_s)),
        ),
    );
    assert!(!arg_unchecked.inconsistent);
    assert!(arg_unchecked.unchecked_conversion);
    assert_eq!(arg_unchecked.types, vec![Some(obj)]);
    assert_eq!(arg_unchecked.informed, vec![false]);

    let target_unchecked = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, raw_list)], Some((t, list_s))),
    );
    assert!(!target_unchecked.inconsistent);
    assert!(!target_unchecked.unchecked_conversion);
    assert_eq!(target_unchecked.types, vec![Some(raw_list)]);
}

#[test]
fn java_same_argument_passed_twice_to_invariant_var_mints_distinct_captures() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_star = japp(db, "test", "Box", &[TypeArg::Star]);

    let sol = solve(
        &ctx,
        &java_problem(
            owner,
            vec![vec![]],
            vec![(box_t, box_star), (box_t, box_star)],
            None,
        ),
    );
    assert!(sol.inconsistent);
}

#[test]
fn java_solve_as_subtyping_accepts_subtypes_ignores_target_and_rejects_boxing_raw_wildcards() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let p_int = prim_ty(db, PrimitiveType::Int);
    let list_t = japp(db, "java.util", "List", &[inv(t)]);
    let raw_list = jcls(db, "java.util", "List");
    let list_star = japp(db, "java.util", "List", &[TypeArg::Star]);

    let ok = solve_as_subtyping(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t, s)], Some((t, i))),
    );
    assert!(!ok.inconsistent);
    assert_eq!(ok.types, vec![Some(s)]);
    assert!(!ok.target_contradicted);
    assert!(!ok.target_irreducible);

    let t_arr = crate::common::array_ty(db, t);
    let int_arr = crate::common::array_ty(db, p_int);
    let no_boxing = solve_as_subtyping(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(t_arr, int_arr)], None),
    );
    assert!(no_boxing.inconsistent);

    let no_unchecked = solve_as_subtyping(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(list_t, raw_list)], None),
    );
    assert!(no_unchecked.inconsistent);

    let uncaptured = solve_as_subtyping(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(list_t, list_star)], None),
    );
    assert!(uncaptured.inconsistent);
}

#[test]
fn java_incompatible_class_upper_bounds_fails_with_expected_type_attribution() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let num = jcls(db, "java.lang", "Number");

    let target_conflict = solve_joint(
        &ctx,
        &java_problem(owner, vec![vec![num]], vec![], Some((t, s))),
        &[],
        Retry::Never,
    );
    assert!(target_conflict.inconsistent);
    assert!(!target_conflict.violates_declared_bound);

    let declared_conflict = solve(
        &ctx,
        &java_problem(owner, vec![vec![num]], vec![(t, s)], None),
    );
    assert!(declared_conflict.inconsistent);
    assert!(declared_conflict.violates_declared_bound);
    assert_eq!(declared_conflict.declared_bound_violations, vec![0]);
}

#[test]
fn java_upper_bounds_imply_equality_on_common_generic_supertype() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let r = tparam(db, owner, 0, Nullability::Unknown);
    let v = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let coll_v = japp(db, "java.util", "Collection", &[inv(v)]);
    let list_s = japp(db, "java.util", "List", &[inv(s)]);

    let sol = solve(
        &ctx,
        &java_problem(owner, vec![vec![coll_v], vec![]], vec![], Some((r, list_s))),
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(list_s), Some(s)]);
    assert_eq!(sol.informed, vec![true, true]);
}

#[test]
fn java_applicability_mode_and_expression_capture_behavior() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let box_cls = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::Unknown);
    let i = jcls(db, "java.lang", "Integer");
    let num = jcls(db, "java.lang", "Number");

    let mut upper_app = java_problem(owner, vec![vec![num]], vec![], None);
    upper_app.mode = CompletionMode::Applicability;
    let sol_upper = solve(&ctx, &upper_app);
    assert!(!sol_upper.inconsistent);
    assert!(sol_upper.completed_partially);
    assert_eq!(sol_upper.types, vec![None]);
    assert_eq!(sol_upper.informed, vec![false]);

    let mut lower_app = java_problem(owner, vec![vec![num]], vec![(t, i)], None);
    lower_app.mode = CompletionMode::Applicability;
    let sol_lower = solve(&ctx, &lower_app);
    assert!(!sol_lower.inconsistent);
    assert!(sol_lower.completed_partially);
    assert_eq!(sol_lower.types, vec![Some(i)]);
    assert_eq!(sol_lower.informed, vec![true]);

    let expr_cap = cap_ty(
        db,
        box_cls,
        0,
        num,
        None,
        CaptureSite::Expression(3),
        Nullability::Unknown,
    );
    let box_t = japp(db, "test", "Box", &[inv(t)]);
    let box_expr_cap = japp(db, "test", "Box", &[inv(expr_cap)]);
    let full = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(box_t, box_expr_cap)], None),
    );
    assert!(!full.inconsistent);
    assert_eq!(full.types, vec![Some(expr_cap)]);
    assert_eq!(full.denotable, vec![false]);

    let mut cap_app = java_problem(owner, vec![vec![]], vec![(box_t, box_expr_cap)], None);
    cap_app.mode = CompletionMode::Applicability;
    let app = solve(&ctx, &cap_app);
    assert!(!app.inconsistent);
    assert_eq!(
        app.types[0].map(|ty| ty.with_nullability_stripped(db)),
        Some(num.with_nullability_stripped(db))
    );
    assert_eq!(app.inputs, vec![Some(expr_cap)]);
    assert_eq!(app.denotable, vec![false]);
}

#[test]
fn java_inter_variable_declared_bound_conflict_and_zero_type_params_and_unrelated_param() {
    let (_db_owner, sf) = java_db();
    let db = _db_owner.db();
    let ctx = java_ctx(db, sf);
    let owner = resolve_class(db, "test", "Helper");
    let a = tparam(db, owner, 0, Nullability::Unknown);
    let b = tparam(db, owner, 1, Nullability::Unknown);
    let s = jcls(db, "java.lang", "String");
    let i = jcls(db, "java.lang", "Integer");
    let box_a = japp(db, "test", "Box", &[inv(a)]);
    let box_b = japp(db, "test", "Box", &[inv(b)]);
    let box_s = japp(db, "test", "Box", &[inv(s)]);
    let box_i = japp(db, "test", "Box", &[inv(i)]);

    let conflict = solve(
        &ctx,
        &java_problem(
            owner,
            vec![vec![], vec![a]],
            vec![(box_a, box_i), (box_b, box_s)],
            None,
        ),
    );
    assert!(conflict.inconsistent);
    assert!(!conflict.violates_declared_bound);
    assert!(conflict.declared_bound_violations.is_empty());

    let unrelated = solve(
        &ctx,
        &java_problem(owner, vec![vec![]], vec![(i, s), (a, s)], None),
    );
    assert!(!unrelated.inconsistent);
    assert_eq!(unrelated.types, vec![Some(s)]);

    let zero = solve(
        &ctx,
        &java_problem(owner, vec![], vec![(s, s)], Some((s, s))),
    );
    assert!(!zero.inconsistent);
    assert!(zero.types.is_empty());
    assert!(zero.informed.is_empty());
    assert!(zero.denotable.is_empty());
}
