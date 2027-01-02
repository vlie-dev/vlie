// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Kotlin `solve_kotlin_call` (`Full`, `Partial`, `AutoPartial`,
//! `PclaPostponedCall`), `solve_until_first_lambda`,
//! `solve_for_kotlin_applicability`, Kotlin target contradiction retry,
//! `reified` / `@OnlyInputTypes`, nullable occurrences, and
//! `kotlin_joint_evidence` / `extend_kotlin_joint_evidence`.

use vlie_inference_constraints::{Bound, BoundSource, CompletionMode, KotlinCompletionMode};
use vlie_inference_overload_applicability::call_constraints::{
    Joined, JoinedKind, KotlinCallMode, Retry, solve, solve_for_kotlin_applicability, solve_joint,
    solve_kotlin_call, solve_until_first_lambda,
};
use vlie_type_model::{InferVarFlavour, IntegerConstant, Nullability, Type, TypeKind};

use super::{
    body_exprs, inv, kapp, kcls, kotlin_ctx, kotlin_db, kotlin_problem, nested_call, tparam,
};
use crate::common::{member_index_named, resolve_class};

#[test]
fn kotlin_call_mode_full_completes_lower_and_upper_bounded_variables() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let animal = kcls(db, "test", "Animal");

    let from_arg = solve_kotlin_call(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t, s)], None),
        &[],
        t,
        KotlinCallMode::Full,
    );
    assert!(!from_arg.inconsistent);
    assert!(!from_arg.completed_partially);
    assert_eq!(from_arg.types, vec![Some(s)]);
    assert_eq!(from_arg.informed, vec![true]);

    let from_declared = solve_kotlin_call(
        &ctx,
        &kotlin_problem(owner, vec![vec![animal]], vec![], None),
        &[],
        t,
        KotlinCallMode::Full,
    );
    assert!(!from_declared.inconsistent);
    assert!(!from_declared.completed_partially);
    assert_eq!(from_declared.types, vec![Some(animal)]);
    assert_eq!(from_declared.informed, vec![false]);
}

#[test]
fn kotlin_call_mode_partial_keeps_return_var_open_and_fixes_unrelated_var() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let a = tparam(db, owner, 0, Nullability::NotNull);
    let b = tparam(db, owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");

    let p = kotlin_problem(owner, vec![vec![], vec![]], vec![(a, s), (b, i)], None);
    let sol = solve_kotlin_call(&ctx, &p, &[], b, KotlinCallMode::Partial);

    assert!(!sol.inconsistent);
    assert!(sol.completed_partially);
    assert_eq!(sol.types, vec![Some(s), None]);
}

#[test]
fn kotlin_call_mode_auto_partial_picks_full_for_ground_or_covariant_lower_bound() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let prod_t = kapp(db, "test", "Producer", &[inv(t)]);

    let ground_ret = solve_kotlin_call(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t, s)], None),
        &[],
        i,
        KotlinCallMode::AutoPartial,
    );
    assert!(!ground_ret.inconsistent);
    assert!(!ground_ret.completed_partially);
    assert_eq!(ground_ret.types, vec![Some(s)]);

    let cov_ret = solve_kotlin_call(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t, s)], None),
        &[],
        prod_t,
        KotlinCallMode::AutoPartial,
    );
    assert!(!cov_ret.inconsistent);
    assert!(!cov_ret.completed_partially);
    assert_eq!(cov_ret.types, vec![Some(s)]);
}

#[test]
fn kotlin_call_mode_auto_partial_picks_partial_for_unbounded_covariant_and_invariant_lower_only() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let animal = kcls(db, "test", "Animal");
    let box_t = kapp(db, "test", "Box", &[inv(t)]);
    let box_s = kapp(db, "test", "Box", &[inv(s)]);

    let no_lower = solve_kotlin_call(
        &ctx,
        &kotlin_problem(owner, vec![vec![animal]], vec![], None),
        &[],
        t,
        KotlinCallMode::AutoPartial,
    );
    assert!(!no_lower.inconsistent);
    assert!(no_lower.completed_partially);
    assert_eq!(no_lower.types, vec![None]);

    let inv_lower_only = solve_kotlin_call(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t, s)], None),
        &[],
        box_t,
        KotlinCallMode::AutoPartial,
    );
    assert!(!inv_lower_only.inconsistent);
    assert!(inv_lower_only.completed_partially);
    assert_eq!(inv_lower_only.types, vec![None]);

    let inv_equality = solve_kotlin_call(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(box_t, box_s)], None),
        &[],
        box_t,
        KotlinCallMode::AutoPartial,
    );
    assert!(!inv_equality.inconsistent);
    assert!(!inv_equality.completed_partially);
    assert_eq!(inv_equality.types, vec![Some(s)]);
}

#[test]
fn kotlin_call_mode_auto_partial_holds_integer_literal_only_bound_open() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let ilt = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(42),
            unsigned: false,
        }),
        Nullability::NotNull,
    );

    let p = kotlin_problem(owner, vec![vec![]], vec![(t, ilt)], None);
    let sol = solve_kotlin_call(&ctx, &p, &[], t, KotlinCallMode::AutoPartial);

    assert!(!sol.inconsistent);
    assert!(sol.completed_partially);
    assert_eq!(sol.types, vec![None]);
}

#[test]
fn kotlin_call_mode_pcla_postponed_exports_bounds_and_keeps_uninferred_open() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let owner = resolve_class(db, "test", "Pair");
    let a = tparam(db, owner, 0, Nullability::NotNull);
    let b = tparam(db, owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let pair_ab = kapp(db, "test", "Pair", &[inv(a), inv(b)]);

    let mut p = kotlin_problem(owner, vec![vec![], vec![]], vec![(a, s)], None);
    p.call = Some(exprs[0]);
    let sol = solve_kotlin_call(&ctx, &p, &[], pair_ab, KotlinCallMode::PclaPostponedCall);

    assert!(!sol.inconsistent);
    assert!(!sol.completed_partially);
    assert_eq!(sol.types, vec![Some(s), None]);
    assert!(!sol.pcla_bounds.is_empty());
    let var0 = ctx.pcla.variable(exprs[0], 0);
    assert!(sol.pcla_substitutions.contains(&(var0, s)));
}

#[test]
fn kotlin_recorded_builder_body_bound_lifts_blindness_and_solves_variable() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");

    let var0 = ctx.pcla.variable(exprs[0], 0);
    let mut p = kotlin_problem(owner, vec![vec![]], vec![(t, Type::new_error(db))], None);
    p.call = Some(exprs[0]);
    p.recorded = vec![(var0, Bound::lower(s, BoundSource::Receiver))];

    let sol = solve_kotlin_call(&ctx, &p, &[], t, KotlinCallMode::Full);
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s)]);
}

#[test]
fn kotlin_pcla_postponed_call_relates_outer_builder_variable_argument() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let mut ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");

    let outer_var = ctx.pcla.variable(exprs[0], 0);
    ctx.pcla.record(
        db,
        outer_var,
        Bound::lower(s, BoundSource::Receiver),
        exprs[0],
    );
    let outer_var_ty = Type::new(
        db,
        TypeKind::InferVar {
            id: outer_var,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );

    let mut p = kotlin_problem(owner, vec![vec![]], vec![(t, outer_var_ty)], None);
    p.call = Some(exprs[1]);
    let sol = solve_kotlin_call(&ctx, &p, &[], t, KotlinCallMode::PclaPostponedCall);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s)]);
}

#[test]
fn kotlin_solve_until_first_lambda_holds_postponed_output_open_and_fixes_input() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let animal = kcls(db, "test", "Animal");

    let mut p = kotlin_problem(owner, vec![vec![], vec![animal]], vec![(t, s)], None);
    p.mode = CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda);
    let sol = solve_until_first_lambda(&ctx, &p, &[], r, &[1]);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s), None]);
    assert_eq!(sol.informed, vec![true, false]);
}

#[test]
fn kotlin_solve_until_first_lambda_resolves_postponed_output_when_lower_bounded() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let r = tparam(db, owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let dog = kcls(db, "test", "Dog");
    let animal = kcls(db, "test", "Animal");

    let mut p = kotlin_problem(
        owner,
        vec![vec![], vec![animal]],
        vec![(t, s), (r, dog)],
        None,
    );
    p.mode = CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda);
    let sol = solve_until_first_lambda(&ctx, &p, &[], r, &[1]);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s), Some(dog)]);
}

#[test]
fn kotlin_solve_until_first_lambda_retries_without_target_on_contradiction() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");

    let mut p = kotlin_problem(owner, vec![vec![]], vec![(t, s)], Some((t, i)));
    p.mode = CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda);
    let sol = solve_until_first_lambda(&ctx, &p, &[], t, &[]);

    assert!(!sol.inconsistent);
    assert!(!sol.target_contradicted);
    assert_eq!(sol.types, vec![Some(s)]);
}

#[test]
fn kotlin_solve_for_applicability_keeps_return_var_open_and_detects_bound_violations() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Pair");
    let a = tparam(db, owner, 0, Nullability::NotNull);
    let b = tparam(db, owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let dog = kcls(db, "test", "Dog");
    let animal = kcls(db, "test", "Animal");

    let mut ok_p = kotlin_problem(
        owner,
        vec![vec![animal], vec![]],
        vec![(a, dog), (b, s)],
        None,
    );
    ok_p.mode = CompletionMode::Kotlin(KotlinCompletionMode::Partial);
    let ok = solve_for_kotlin_applicability(&ctx, &ok_p, &[], b);
    assert!(!ok.inconsistent);
    assert!(ok.completed_partially);
    assert_eq!(ok.types, vec![Some(dog), None]);

    let mut bad_p = kotlin_problem(owner, vec![vec![animal], vec![]], vec![(a, s)], None);
    bad_p.mode = CompletionMode::Kotlin(KotlinCompletionMode::Partial);
    let bad = solve_for_kotlin_applicability(&ctx, &bad_p, &[], b);
    assert!(bad.inconsistent);
    assert!(bad.violates_declared_bound);
    assert_eq!(bad.declared_bound_violations, vec![0]);
}

#[test]
fn kotlin_target_contradiction_retry_distinguishes_reducible_irreducible_and_arg_failure() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let box_t = kapp(db, "test", "Box", &[inv(t)]);
    let box_s = kapp(db, "test", "Box", &[inv(s)]);
    let box_i = kapp(db, "test", "Box", &[inv(i)]);

    let reducible = solve_kotlin_call(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t, s)], Some((t, i))),
        &[],
        t,
        KotlinCallMode::Full,
    );
    assert!(!reducible.inconsistent);
    assert!(reducible.target_contradicted);
    assert_eq!(reducible.types, vec![Some(s)]);

    let irreducible = solve_kotlin_call(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t, s)], Some((box_t, i))),
        &[],
        box_t,
        KotlinCallMode::Full,
    );
    assert!(!irreducible.inconsistent);
    assert!(!irreducible.target_contradicted);
    assert_eq!(irreducible.types, vec![Some(s)]);

    let arg_conflict = solve_kotlin_call(
        &ctx,
        &kotlin_problem(
            owner,
            vec![vec![]],
            vec![(box_t, box_s), (box_t, box_i)],
            Some((t, i)),
        ),
        &[],
        t,
        KotlinCallMode::Full,
    );
    assert!(arg_conflict.inconsistent);
    assert!(!arg_conflict.target_contradicted);
}

#[test]
fn kotlin_reified_type_parameter_solves_directly_and_in_nested_call() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let holder = resolve_class(db, "test", "KtGenericMethods");
    let reified_idx = member_index_named(db, holder, "reifiedId");
    let reified_owner =
        vlie_hir_queries::method_type_param_owner_in_view(db, ctx.view, holder, reified_idx)
            .expect("reified method owner");
    let t = tparam(db, reified_owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");

    let direct = solve(
        &ctx,
        &kotlin_problem(reified_owner, vec![vec![]], vec![(t, s)], None),
    );
    assert!(!direct.inconsistent);
    assert_eq!(direct.types, vec![Some(s)]);

    let outer_owner = resolve_class(db, "test", "Box");
    let u = tparam(db, outer_owner, 0, Nullability::NotNull);
    let inner = nested_call(exprs[0], reified_owner, vec![vec![]], vec![(t, s)], t);
    let outer = kotlin_problem(
        outer_owner,
        vec![vec![]],
        vec![(u, Type::new_error(db))],
        None,
    );
    let joint = solve_kotlin_call(
        &ctx,
        &outer,
        &[Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(inner)),
        }],
        u,
        KotlinCallMode::Full,
    );
    assert!(!joint.inconsistent);
    assert_eq!(joint.types, vec![Some(s)]);
    assert_eq!(joint.nested, vec![(exprs[0], vec![Some(s)])]);
}

#[test]
fn kotlin_only_input_types_rejects_unrelated_lub_and_accepts_input_match() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let holder = resolve_class(db, "test", "KtGenericMethods");
    let idx = member_index_named(db, holder, "onlyInput");
    let owner = vlie_hir_queries::method_type_param_owner_in_view(db, ctx.view, holder, idx)
        .expect("onlyInput method owner");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let dog = kcls(db, "test", "Dog");
    let cat = kcls(db, "test", "Cat");
    let animal = kcls(db, "test", "Animal");

    let same = solve(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t, dog), (t, dog)], None),
    );
    assert!(!same.inconsistent);
    assert_eq!(same.types, vec![Some(dog)]);

    let supertype_in_inputs = solve(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t, dog), (t, animal)], None),
    );
    assert!(!supertype_in_inputs.inconsistent);
    assert_eq!(supertype_in_inputs.types, vec![Some(animal)]);

    let widened_lub = solve(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t, dog), (t, cat)], None),
    );
    assert!(widened_lub.inconsistent);
}

#[test]
fn kotlin_nullable_occurrences_strip_nullability_and_enforce_non_null_bounds() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t_nn = tparam(db, owner, 0, Nullability::NotNull);
    let t_null = tparam(db, owner, 0, Nullability::Nullable);
    let s = kcls(db, "kotlin", "String");
    let s_null = s.or_null(db);
    let any_nn = kcls(db, "kotlin", "Any");

    let stripped = solve(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t_null, s_null)], None),
    );
    assert!(!stripped.inconsistent);
    assert_eq!(stripped.types, vec![Some(s)]);

    let kept_nullable = solve(
        &ctx,
        &kotlin_problem(owner, vec![vec![]], vec![(t_nn, s_null)], None),
    );
    assert!(!kept_nullable.inconsistent);
    assert_eq!(kept_nullable.types, vec![Some(s_null)]);

    let bound_violated = solve(
        &ctx,
        &kotlin_problem(owner, vec![vec![any_nn]], vec![(t_nn, s_null)], None),
    );
    assert!(bound_violated.inconsistent);
    assert!(bound_violated.violates_declared_bound);
    assert_eq!(bound_violated.declared_bound_violations, vec![0]);
}

#[test]
fn kotlin_unit_return_target_constrains_return_variable_unlike_java_void() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let unit = kcls(db, "kotlin", "Unit");

    let p = kotlin_problem(owner, vec![vec![]], vec![], Some((t, unit)));
    let sol = solve(&ctx, &p);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(unit)]);
    assert_eq!(sol.informed, vec![true]);
}

#[test]
fn kotlin_joint_evidence_keeps_mutually_uninformed_nested_calls_uninformed() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Box");
    let inner_owner = resolve_class(db, "test", "Producer");
    let t = tparam(db, outer_owner, 0, Nullability::NotNull);
    let u = tparam(db, inner_owner, 0, Nullability::NotNull);
    let any_null = kcls(db, "kotlin", "Any").or_null(db);

    let inner = nested_call(exprs[0], inner_owner, vec![vec![any_null]], vec![], u);
    let p = kotlin_problem(
        outer_owner,
        vec![vec![any_null]],
        vec![(t, Type::new_error(db))],
        None,
    );
    let sol = solve_kotlin_call(
        &ctx,
        &p,
        &[Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(inner)),
        }],
        t,
        KotlinCallMode::Full,
    );

    assert!(!sol.inconsistent);
    assert_eq!(sol.informed, vec![false]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![None])]);
}

#[test]
fn kotlin_joint_evidence_transfers_nontrivial_enclosing_declared_bound_to_nested() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Box");
    let inner_owner = resolve_class(db, "test", "Producer");
    let t = tparam(db, outer_owner, 0, Nullability::NotNull);
    let u = tparam(db, inner_owner, 0, Nullability::NotNull);
    let animal = kcls(db, "test", "Animal");

    let inner = nested_call(exprs[0], inner_owner, vec![vec![]], vec![], u);
    let p = kotlin_problem(
        outer_owner,
        vec![vec![animal]],
        vec![(t, Type::new_error(db))],
        None,
    );
    let sol = solve_kotlin_call(
        &ctx,
        &p,
        &[Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(inner)),
        }],
        t,
        KotlinCallMode::Full,
    );

    assert!(!sol.inconsistent);
    assert_eq!(sol.informed, vec![true]);
    assert_eq!(sol.types, vec![Some(animal)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(animal)])]);
}

#[test]
fn kotlin_joint_evidence_propagates_across_chained_nested_calls_from_concrete_leaf() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Box");
    let mid_owner = resolve_class(db, "test", "Producer");
    let leaf_owner = resolve_class(db, "test", "Consumer");
    let t = tparam(db, outer_owner, 0, Nullability::NotNull);
    let m = tparam(db, mid_owner, 0, Nullability::NotNull);
    let l = tparam(db, leaf_owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");

    let leaf = nested_call(exprs[0], leaf_owner, vec![vec![]], vec![(l, s)], l);
    let mut mid = nested_call(
        exprs[1],
        mid_owner,
        vec![vec![]],
        vec![(m, Type::new_error(db))],
        m,
    );
    mid.joined.push(Joined {
        pair: 0,
        kind: JoinedKind::Call(Box::new(leaf)),
    });
    let p = kotlin_problem(
        outer_owner,
        vec![vec![]],
        vec![(t, Type::new_error(db))],
        None,
    );
    let sol = solve_kotlin_call(
        &ctx,
        &p,
        &[Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(mid)),
        }],
        t,
        KotlinCallMode::Full,
    );

    assert!(!sol.inconsistent);
    assert_eq!(sol.informed, vec![true]);
    assert_eq!(sol.types, vec![Some(s)]);
    assert_eq!(
        sol.nested,
        vec![(exprs[1], vec![Some(s)]), (exprs[0], vec![Some(s)])]
    );
}

#[test]
fn kotlin_extend_joint_evidence_informs_multiple_nested_vars_from_common_compound_type() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Box");
    let inner_owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, outer_owner, 0, Nullability::NotNull);
    let a = tparam(db, inner_owner, 0, Nullability::NotNull);
    let b = tparam(db, inner_owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let pair_si = kapp(db, "test", "Pair", &[inv(s), inv(i)]);
    let pair_ab = kapp(db, "test", "Pair", &[inv(a), inv(b)]);

    let inner = nested_call(exprs[0], inner_owner, vec![vec![], vec![]], vec![], pair_ab);
    let p = kotlin_problem(
        outer_owner,
        vec![vec![]],
        vec![(t, pair_si), (t, Type::new_error(db))],
        None,
    );
    let sol = solve_kotlin_call(
        &ctx,
        &p,
        &[Joined {
            pair: 1,
            kind: JoinedKind::Call(Box::new(inner)),
        }],
        t,
        KotlinCallMode::Full,
    );

    assert!(!sol.inconsistent);
    assert_eq!(sol.informed, vec![true]);
    assert_eq!(sol.types, vec![Some(pair_si)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(s), Some(i)])]);
}

#[test]
fn kotlin_joint_evidence_compound_relational_bound_transfers_evidence_to_last_dependency() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let outer_owner = resolve_class(db, "test", "Box");
    let inner_owner = resolve_class(db, "test", "Pair");
    let t = tparam(db, outer_owner, 0, Nullability::NotNull);
    let a = tparam(db, inner_owner, 0, Nullability::NotNull);
    let b = tparam(db, inner_owner, 1, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let pair_si = kapp(db, "test", "Pair", &[inv(s), inv(i)]);
    let pair_ab = kapp(db, "test", "Pair", &[inv(a), inv(b)]);

    let inner = nested_call(
        exprs[0],
        inner_owner,
        vec![vec![], vec![]],
        vec![(a, s)],
        pair_ab,
    );
    let p = kotlin_problem(
        outer_owner,
        vec![vec![]],
        vec![(t, Type::new_error(db))],
        Some((t, pair_si)),
    );
    let sol = solve_kotlin_call(
        &ctx,
        &p,
        &[Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(inner)),
        }],
        t,
        KotlinCallMode::Full,
    );

    assert!(!sol.inconsistent);
    assert_eq!(sol.informed, vec![true]);
    assert_eq!(sol.types, vec![Some(pair_si)]);
    assert_eq!(sol.nested, vec![(exprs[0], vec![Some(s), Some(i)])]);
}

#[test]
fn kotlin_solve_joint_with_never_retry_exposes_irreducible_target() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let ctx = kotlin_ctx(db, sf);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");
    let i = kcls(db, "kotlin", "Int");
    let box_t = kapp(db, "test", "Box", &[inv(t)]);

    let p = kotlin_problem(owner, vec![vec![]], vec![(t, s)], Some((box_t, i)));
    let strict = solve_joint(&ctx, &p, &[], Retry::Never);

    assert!(strict.inconsistent);
    assert!(strict.target_irreducible);
    assert!(!strict.target_contradicted);
}

#[test]
fn kotlin_solve_until_first_lambda_exports_pcla_bounds_with_outer_builder_var() {
    let (_db_owner, sf) = kotlin_db();
    let db = _db_owner.db();
    let mut ctx = kotlin_ctx(db, sf);
    let exprs = body_exprs(&ctx);
    let owner = resolve_class(db, "test", "Box");
    let t = tparam(db, owner, 0, Nullability::NotNull);
    let s = kcls(db, "kotlin", "String");

    let outer_var = ctx.pcla.variable(exprs[0], 0);
    ctx.pcla.record(
        db,
        outer_var,
        Bound::lower(s, BoundSource::Receiver),
        exprs[0],
    );
    let outer_ty = Type::new(
        db,
        TypeKind::InferVar {
            id: outer_var,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );

    let mut p = kotlin_problem(owner, vec![vec![]], vec![(t, outer_ty)], None);
    p.call = Some(exprs[1]);
    p.mode = CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda);
    let sol = solve_until_first_lambda(&ctx, &p, &[], t, &[]);

    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(s)]);
    assert!(!sol.pcla_bounds.is_empty());
}
