// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_overload_applicability::delegate_receiver_solving`].

use vlie_declaration_index::source_method_type_param_owner;
use vlie_declaration_types::ItemLoc;
use vlie_inference_overload_applicability::delegate_receiver_solving::{
    receiver_constraint, receiver_solution, solve_receiver,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, make_candidate, make_own_type_params,
    resolve_class,
};

fn kotlin_fixture() -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         open class Animal\n\
         class Dog : Animal()\n\
         class Cat : Animal()\n\
         open class Box<T>\n\
         class StringBox : Box<String>()\n\
         class Pair<A, B>\n\
         fun host() {}\n\
         fun <U> genericUnbounded(u: U) {}\n\
         fun <U : Any> genericNonNull(u: U) {}\n",
    );
    db.seal_workspace();
    (db, sf)
}

fn synthetic_owner<'db>(db: &'db TestDb, sf: SourceFile, name: &str) -> TypeId<'db> {
    source_method_type_param_owner(
        db.db(),
        sf.file_id(db.db()),
        &ItemLoc::top_level(6),
        0,
        name,
    )
}

fn type_param<'db>(db: &'db TestDb, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db.db(),
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

#[test]
fn non_generic_exact_and_subtype_receivers_conform() {
    let (db, sf) = kotlin_fixture();
    let ctx = context_for(db.db(), sf, 6, 0);

    let animal = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Animal"),
        &[],
        Nullability::NotNull,
    );
    let dog = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Dog"),
        &[],
        Nullability::NotNull,
    );
    let cat = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Cat"),
        &[],
        Nullability::NotNull,
    );

    assert_eq!(solve_receiver(&ctx, animal, None, animal), Some(Vec::new()));
    assert_eq!(solve_receiver(&ctx, animal, None, dog), Some(Vec::new()));
    assert_eq!(solve_receiver(&ctx, dog, None, cat), None);
    assert_eq!(solve_receiver(&ctx, dog, None, animal), None);
}

#[test]
fn nullable_receiver_rejected_for_non_null_formal_but_allowed_for_nullable_formal() {
    let (db, sf) = kotlin_fixture();
    let ctx = context_for(db.db(), sf, 6, 0);

    let animal_id = resolve_class(db.db(), "demo", "Animal");
    let dog_id = resolve_class(db.db(), "demo", "Dog");

    let animal_non_null = applied_ty(db.db(), animal_id, &[], Nullability::NotNull);
    let animal_nullable = applied_ty(db.db(), animal_id, &[], Nullability::Nullable);
    let dog_nullable = applied_ty(db.db(), dog_id, &[], Nullability::Nullable);

    assert_eq!(
        solve_receiver(&ctx, animal_non_null, None, dog_nullable),
        None
    );
    assert_eq!(
        solve_receiver(&ctx, animal_nullable, None, dog_nullable),
        Some(Vec::new())
    );
}

#[test]
fn platform_unknown_receiver_is_flexible_against_non_null_formal() {
    let (db, sf) = kotlin_fixture();
    let ctx = context_for(db.db(), sf, 6, 0);

    let animal_id = resolve_class(db.db(), "demo", "Animal");
    let dog_id = resolve_class(db.db(), "demo", "Dog");

    let animal_non_null = applied_ty(db.db(), animal_id, &[], Nullability::NotNull);
    let dog_platform = applied_ty(db.db(), dog_id, &[], Nullability::Unknown);
    let cat_platform = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Cat"),
        &[],
        Nullability::Unknown,
    );
    let dog_non_null = applied_ty(db.db(), dog_id, &[], Nullability::NotNull);

    assert_eq!(
        solve_receiver(&ctx, animal_non_null, None, dog_platform),
        Some(Vec::new())
    );
    assert_eq!(solve_receiver(&ctx, dog_non_null, None, cat_platform), None);
}

#[test]
fn generic_formal_without_own_type_params_still_checks_receiver_subtyping() {
    let (db, sf) = kotlin_fixture();
    let ctx = context_for(db.db(), sf, 6, 0);

    let box_id = resolve_class(db.db(), "demo", "Box");
    let bool_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    let formal = applied_ty(
        db.db(),
        box_id,
        &[TypeArg::Invariant(bool_ty)],
        Nullability::NotNull,
    );
    let matching = applied_ty(
        db.db(),
        box_id,
        &[TypeArg::Invariant(bool_ty)],
        Nullability::NotNull,
    );
    let mismatched = applied_ty(
        db.db(),
        box_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    let owner = synthetic_owner(&db, sf, "map");
    let own = make_own_type_params(owner, &["R"], vec![Vec::new()]);

    assert_eq!(solve_receiver(&ctx, formal, Some(&own), mismatched), None);

    let solved = solve_receiver(&ctx, formal, Some(&own), matching)
        .expect("matching Box<Boolean> receiver should satisfy formal");
    assert_eq!(solved.len(), 1);
    assert!(
        !solved[0].1,
        "unmentioned type parameter R should be marked uninformed"
    );
}

#[test]
fn generic_formal_solves_mentioned_param_and_marks_unmentioned_uninformed() {
    let (db, sf) = kotlin_fixture();
    let ctx = context_for(db.db(), sf, 6, 0);

    let box_id = resolve_class(db.db(), "demo", "Box");
    let string_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let string_box_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "StringBox"),
        &[],
        Nullability::NotNull,
    );

    let owner = synthetic_owner(&db, sf, "transform");
    let t_param = type_param(&db, owner, 0);
    let own = make_own_type_params(owner, &["T", "R"], vec![Vec::new(), Vec::new()]);

    let formal = applied_ty(
        db.db(),
        box_id,
        &[TypeArg::Invariant(t_param)],
        Nullability::NotNull,
    );
    let direct_receiver = applied_ty(
        db.db(),
        box_id,
        &[TypeArg::Invariant(string_ty)],
        Nullability::NotNull,
    );

    let direct = solve_receiver(&ctx, formal, Some(&own), direct_receiver)
        .expect("Box<String> should solve Box<T>");
    assert_eq!(direct.len(), 2);
    assert_eq!(direct[0], (string_ty, true));
    assert!(!direct[1].1);

    let projected = solve_receiver(&ctx, formal, Some(&own), string_box_ty)
        .expect("StringBox subtype of Box<String> should solve Box<T>");
    assert_eq!(projected.len(), 2);
    assert_eq!(projected[0], (string_ty, true));
    assert!(!projected[1].1);
}

#[test]
fn inconsistent_receiver_constraint_returns_none() {
    let (db, sf) = kotlin_fixture();
    let ctx = context_for(db.db(), sf, 6, 0);

    let pair_id = resolve_class(db.db(), "demo", "Pair");
    let box_id = resolve_class(db.db(), "demo", "Box");
    let animal_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Animal"),
        &[],
        Nullability::NotNull,
    );
    let string_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    // Pair<T, T> against Pair<String, Int> has conflicting invariant equality bounds.
    let pair_owner = synthetic_owner(&db, sf, "samePair");
    let t_pair = type_param(&db, pair_owner, 0);
    let pair_own = make_own_type_params(pair_owner, &["T"], vec![Vec::new()]);
    let pair_formal = applied_ty(
        db.db(),
        pair_id,
        &[TypeArg::Invariant(t_pair), TypeArg::Invariant(t_pair)],
        Nullability::NotNull,
    );
    let pair_receiver = applied_ty(
        db.db(),
        pair_id,
        &[TypeArg::Invariant(string_ty), TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let pair_sol = receiver_constraint(&ctx, pair_formal, &pair_own, pair_receiver);
    assert!(pair_sol.inconsistent);
    assert_eq!(
        solve_receiver(&ctx, pair_formal, Some(&pair_own), pair_receiver),
        None
    );

    // <T : Animal> Box<T> against Box<String> violates declared upper bound.
    let bound_owner = synthetic_owner(&db, sf, "animalBox");
    let t_bound = type_param(&db, bound_owner, 0);
    let bound_own = make_own_type_params(bound_owner, &["T"], vec![vec![animal_ty]]);
    let box_formal = applied_ty(
        db.db(),
        box_id,
        &[TypeArg::Invariant(t_bound)],
        Nullability::NotNull,
    );
    let box_receiver = applied_ty(
        db.db(),
        box_id,
        &[TypeArg::Invariant(string_ty)],
        Nullability::NotNull,
    );
    let bound_sol = receiver_constraint(&ctx, box_formal, &bound_own, box_receiver);
    assert!(bound_sol.inconsistent);
    assert_eq!(
        solve_receiver(&ctx, box_formal, Some(&bound_own), box_receiver),
        None
    );
}

#[test]
fn declared_bound_nullability_rejects_nullable_and_unbounded_type_param_receivers() {
    let (db, sf) = kotlin_fixture();
    let any_id = resolve_class(db.db(), "kotlin", "Any");
    let string_id = resolve_class(db.db(), "kotlin", "String");

    let any_non_null = applied_ty(db.db(), any_id, &[], Nullability::NotNull);
    let any_nullable = applied_ty(db.db(), any_id, &[], Nullability::Nullable);
    let string_non_null = applied_ty(db.db(), string_id, &[], Nullability::NotNull);
    let string_nullable = applied_ty(db.db(), string_id, &[], Nullability::Nullable);

    let ctx = context_for(db.db(), sf, 6, 0);
    let owner = synthetic_owner(&db, sf, "requireNonNull");
    let t_param = type_param(&db, owner, 0);

    let non_null_own = make_own_type_params(owner, &["T"], vec![vec![any_non_null]]);
    let nullable_own = make_own_type_params(owner, &["T"], vec![vec![any_nullable]]);

    assert_eq!(
        solve_receiver(&ctx, t_param, Some(&non_null_own), string_non_null),
        Some(vec![(string_non_null, true)])
    );
    assert_eq!(
        solve_receiver(&ctx, t_param, Some(&non_null_own), string_nullable),
        None
    );
    assert_eq!(
        solve_receiver(&ctx, t_param, Some(&nullable_own), string_nullable),
        Some(vec![(string_nullable, true)])
    );

    // An unbounded rigid type parameter U holds null, so `<T : Any>` rejects it
    // while `<U : Any>` satisfies `<T : Any>`.
    let ctx_unbounded = context_for(db.db(), sf, 7, 0);
    let u_unbounded_owner = source_method_type_param_owner(
        db.db(),
        sf.file_id(db.db()),
        &ItemLoc::top_level(7),
        0,
        "genericUnbounded",
    );
    let u_unbounded = type_param(&db, u_unbounded_owner, 0);
    assert_eq!(
        solve_receiver(&ctx_unbounded, t_param, Some(&non_null_own), u_unbounded),
        None
    );

    let ctx_non_null = context_for(db.db(), sf, 8, 0);
    let u_non_null_owner = source_method_type_param_owner(
        db.db(),
        sf.file_id(db.db()),
        &ItemLoc::top_level(8),
        0,
        "genericNonNull",
    );
    let u_non_null = type_param(&db, u_non_null_owner, 0);
    assert_eq!(
        solve_receiver(&ctx_non_null, t_param, Some(&non_null_own), u_non_null),
        Some(vec![(u_non_null, true)])
    );
}

#[test]
fn sibling_type_param_bounds_evaluate_nullability_after_substitution() {
    let (db, sf) = kotlin_fixture();
    let ctx = context_for(db.db(), sf, 6, 0);

    let pair_id = resolve_class(db.db(), "demo", "Pair");
    let any_id = resolve_class(db.db(), "kotlin", "Any");
    let string_id = resolve_class(db.db(), "kotlin", "String");

    let any_non_null = applied_ty(db.db(), any_id, &[], Nullability::NotNull);
    let any_nullable = applied_ty(db.db(), any_id, &[], Nullability::Nullable);
    let string_nullable = applied_ty(db.db(), string_id, &[], Nullability::Nullable);

    // `<V, V1 : V> Pair<V, V1>`
    let owner = synthetic_owner(&db, sf, "getValue");
    let v_param = type_param(&db, owner, 0);
    let v1_param = type_param(&db, owner, 1);
    let own = make_own_type_params(owner, &["V", "V1"], vec![Vec::new(), vec![v_param]]);
    let formal = applied_ty(
        db.db(),
        pair_id,
        &[TypeArg::Invariant(v_param), TypeArg::Invariant(v1_param)],
        Nullability::NotNull,
    );

    // When V = Any?, V1 : V substitutes to Any?, which permits V1 = String?.
    let nullable_v_receiver = applied_ty(
        db.db(),
        pair_id,
        &[
            TypeArg::Invariant(any_nullable),
            TypeArg::Invariant(string_nullable),
        ],
        Nullability::NotNull,
    );
    assert_eq!(
        solve_receiver(&ctx, formal, Some(&own), nullable_v_receiver),
        Some(vec![(any_nullable, true), (string_nullable, true)])
    );

    // When V = Any (non-null), V1 : V substitutes to Any, rejecting V1 = String?.
    let non_null_v_receiver = applied_ty(
        db.db(),
        pair_id,
        &[
            TypeArg::Invariant(any_non_null),
            TypeArg::Invariant(string_nullable),
        ],
        Nullability::NotNull,
    );
    assert_eq!(
        solve_receiver(&ctx, formal, Some(&own), non_null_v_receiver),
        None
    );
}

#[test]
fn receiver_solution_uses_first_candidate_parameter_and_handles_empty_params() {
    let (db, sf) = kotlin_fixture();
    let ctx = context_for(db.db(), sf, 6, 0);

    let box_id = resolve_class(db.db(), "demo", "Box");
    let string_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let unit_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Unit"),
        &[],
        Nullability::NotNull,
    );

    let empty = make_candidate(ResolvedName::Error, "empty", Vec::new(), unit_ty);
    assert_eq!(receiver_solution(&ctx, &empty, string_ty), None);

    let owner = synthetic_owner(&db, sf, "ext");
    let t_param = type_param(&db, owner, 0);
    let formal_recv = applied_ty(
        db.db(),
        box_id,
        &[TypeArg::Invariant(t_param)],
        Nullability::NotNull,
    );
    let mut generic_cand = make_candidate(
        ResolvedName::Error,
        "ext",
        vec![formal_recv, int_ty],
        t_param,
    );
    generic_cand.type_params = Some(make_own_type_params(owner, &["T"], vec![Vec::new()]));

    let box_str = applied_ty(
        db.db(),
        box_id,
        &[TypeArg::Invariant(string_ty)],
        Nullability::NotNull,
    );
    assert_eq!(
        receiver_solution(&ctx, &generic_cand, box_str),
        Some(vec![string_ty])
    );

    let sol = receiver_constraint(
        &ctx,
        formal_recv,
        generic_cand.type_params.as_ref().expect("type params"),
        box_str,
    );
    assert!(!sol.inconsistent);
    assert_eq!(sol.types, vec![Some(string_ty)]);
    assert_eq!(sol.informed, vec![true]);
}
