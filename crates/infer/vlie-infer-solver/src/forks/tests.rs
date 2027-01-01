// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_def::ClassViewKey;
use vlie_salsa::TestDb;
use vlie_types::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use super::super::bounds::{Bound, BoundSource};
use super::super::kotlin::KotlinPolicy;
use super::super::{CompletionMode, Constraint, InferenceSession, KotlinCompletionMode, Rel};
use super::{ForkOutcome, MAX_FORK_ATTEMPTS, partition_independent_forks, try_resolve_forks};

fn applied<'db>(
    db: &'db dyn vlie_salsa::Db,
    base: vlie_salsa::TypeId<'db>,
    args: Vec<TypeArg<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into_boxed_slice(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// K2 fork-point resolution on intersection types (`A<T> & B <: A<F>`):
/// picks the first consistent branch, backtracks when an earlier branch
/// contradicts another constraint (including a rigid enclosing type
/// parameter), and reports a contradiction only when every branch fails.
#[test]
fn fork_point_picks_first_consistent_branch_and_backtracks_on_contradiction() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Alpha
         class Beta
         class Other
         interface A<E>
         interface B : A<Alpha>
         fun <T> host() {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let class_id = |name: &str| {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let alpha = applied(db, class_id("Alpha"), vec![]);
    let beta = applied(db, class_id("Beta"), vec![]);
    let other = applied(db, class_id("Other"), vec![]);
    let a_id = class_id("A");
    let b_ty = applied(db, class_id("B"), vec![]);
    let host_owner = vlie_def::source_method_type_param_owner(
        db,
        file_id,
        &vlie_def::ItemLoc::top_level(5),
        0,
        "host",
    );
    let rigid_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: host_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let intersect = |left, right| {
        Type::new(
            db,
            TypeKind::Intersection(Box::new([left, right])),
            Nullability::NotNull,
        )
    };

    // 1. `A<T> & B <: A<F>` with `Alpha <: F`: smart-cast branch `B` (`F = Alpha`)
    //    succeeds directly.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let f = sess.new_var(InferVarFlavour::Invocation);
    let tf = sess.var_type(db, f);
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect(a_of(rigid_t), b_ty),
            rhs: a_of(tf),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    assert!(sess.has_pending_forks());
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: alpha,
            rhs: tf,
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(f).and_then(|v| v.instantiation), Some(alpha));

    // 2. `B & A<T> <: A<F>` with `T <: F`: backtracks when the first branch
    //    fails against the rigid enclosing type parameter `T`.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let f = sess.new_var(InferVarFlavour::Invocation);
    let tf = sess.var_type(db, f);
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect(b_ty, a_of(rigid_t)),
            rhs: a_of(tf),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: rigid_t,
            rhs: tf,
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(f).and_then(|v| v.instantiation), Some(rigid_t));

    // 3. `A<T> & B <: A<F>` with `Other <: F`: both branches contradict ->
    //    inconsistent with call-site attribution (K10004, not declared bound).
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let f = sess.new_var(InferVarFlavour::Invocation);
    let tf = sess.var_type(db, f);
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect(a_of(rigid_t), b_ty),
            rhs: a_of(tf),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: other,
            rhs: tf,
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);
    assert!(
        !sess
            .failure
            .is_some_and(|c| c.source.is_from_declared_bound()),
        "call-site fork failure must not be attributed to declared bounds"
    );

    // 4. When multiple branches of an intersection `[declared, narrowed]`
    //    are consistent, K2 tries the smart-cast (rightmost) component
    //    before the declared type.
    for (declared, narrowed) in [(alpha, beta), (beta, alpha)] {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let f = sess.new_var(InferVarFlavour::Invocation);
        let tf = sess.var_type(db, f);
        assert!(sess.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs: intersect(a_of(declared), a_of(narrowed)),
                rhs: a_of(tf),
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
        ));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent);
        assert_eq!(sess.var(f).and_then(|v| v.instantiation), Some(narrowed));
    }
}

/// When every branch of a fork point fails exclusively due to a declared
/// upper bound, the resulting contradiction preserves declared-bound
/// attribution (`K10005`).
#[test]
fn fork_point_all_declared_bound_failures_attribute_to_declared_bound() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
         class Rock
         class Plant
         interface Box<E>
         interface RockBox : Box<Rock>
         interface PlantBox : Box<Plant>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let class_id = |name: &str| {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let animal = applied(db, class_id("Animal"), vec![]);
    let box_id = class_id("Box");
    let rock_box = applied(db, class_id("RockBox"), vec![]);
    let plant_box = applied(db, class_id("PlantBox"), vec![]);
    let both = Type::new(
        db,
        TypeKind::Intersection(Box::new([rock_box, plant_box])),
        Nullability::NotNull,
    );

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let f = sess.new_var(InferVarFlavour::Invocation);
    let tf = sess.var_type(db, f);
    sess.push_bound(f, Bound::upper(animal, BoundSource::DeclaredBound));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: both,
            rhs: applied(db, box_id, vec![TypeArg::Invariant(tf)]),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);
    assert!(
        sess.failure
            .is_some_and(|c| c.source.is_from_declared_bound()),
        "all-declared-bound fork failure must attribute to declared bound (K10005)"
    );
}

/// Fork-point resolution handles multi-bounded declared type parameters
/// (`where S : A<Beta>, S : B`) and joint backtracking across multiple
/// interacting fork points.
#[test]
fn fork_point_resolves_multi_bounded_type_parameter_and_interacting_forks() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Alpha
         class Beta
         class Other
         interface A<E>
         interface B : A<Alpha>
         fun <S> multi() where S : A<Beta>, S : B {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let class_id = |name: &str| {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let alpha = applied(db, class_id("Alpha"), vec![]);
    let beta = applied(db, class_id("Beta"), vec![]);
    let other = applied(db, class_id("Other"), vec![]);
    let a_id = class_id("A");
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let multi_owner = vlie_def::source_method_type_param_owner(
        db,
        file_id,
        &vlie_def::ItemLoc::top_level(5),
        0,
        "multi",
    );
    let param_s = Type::new(
        db,
        TypeKind::TypeParam {
            owner: multi_owner,
            index: 0,
        },
        Nullability::NotNull,
    );

    // Multi-bounded `S` (`S : A<Beta>, S : B`) against `A<F>` with
    // `Alpha <: F`: branch 1 (`A<Beta>`) fails `Alpha <: Beta`, branch 2
    // (`B -> A<Alpha>`) succeeds.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let f = sess.new_var(InferVarFlavour::Invocation);
    let tf = sess.var_type(db, f);
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: param_s,
            rhs: a_of(tf),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    assert!(sess.has_pending_forks());
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: alpha,
            rhs: tf,
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(f).and_then(|v| v.instantiation), Some(alpha));

    // Two interacting fork points: `F` from `A<Alpha> & A<Beta>`, `G` from
    // `A<Beta> & A<Other>`, and `F = G`. Backtracking across both forks
    // finds the unique consistent pair `F = G = Beta`.
    let intersect = |left, right| {
        Type::new(
            db,
            TypeKind::Intersection(Box::new([left, right])),
            Nullability::NotNull,
        )
    };
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [f, g] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let [tf, tg] = [sess.var_type(db, f), sess.var_type(db, g)];
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect(a_of(alpha), a_of(beta)),
            rhs: a_of(tf),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect(a_of(beta), a_of(other)),
            rhs: a_of(tg),
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: tf,
            rhs: tg,
            rel: Rel::Equal,
            source: BoundSource::Argument(2),
        },
    ));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(f).and_then(|v| v.instantiation), Some(beta));
    assert_eq!(sess.var(g).and_then(|v| v.instantiation), Some(beta));
}

/// Cyclic sibling type-parameter bounds (`where S : T, S : U, U : S`)
/// terminate without overflowing the stack (`REQ-9889`), and transitive
/// non-cyclic sibling bounds (including a single sibling bound `S : T`)
/// collect their class bounds for fork resolution.
#[test]
fn fork_point_handles_cyclic_and_transitive_sibling_type_param_bounds() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Alpha
         class Beta
         interface A<E>
         interface B : A<Alpha>
         fun <S, T, U> cyc() where S : T, S : U, U : S {}
         fun <S, T> chain() where S : T, T : A<Beta>, T : B {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let class_id = |name: &str| {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let alpha = applied(db, class_id("Alpha"), vec![]);
    let a_id = class_id("A");
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);

    // 1. Cyclic sibling bounds must not overflow the stack and report inconsistency.
    let cyc_owner = vlie_def::source_method_type_param_owner(
        db,
        file_id,
        &vlie_def::ItemLoc::top_level(4),
        0,
        "cyc",
    );
    let cyc_s = Type::new(
        db,
        TypeKind::TypeParam {
            owner: cyc_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let f = sess.new_var(InferVarFlavour::Invocation);
    let tf = sess.var_type(db, f);
    let added = sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: cyc_s,
            rhs: a_of(tf),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    );
    assert!(!added || sess.inconsistent);
    assert!(!sess.unsettled);

    // 2. Transitive single sibling bound (`S : T`, `T : A<Beta>, T : B`) forks cleanly.
    let chain_owner = vlie_def::source_method_type_param_owner(
        db,
        file_id,
        &vlie_def::ItemLoc::top_level(5),
        0,
        "chain",
    );
    let chain_s = Type::new(
        db,
        TypeKind::TypeParam {
            owner: chain_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let f = sess.new_var(InferVarFlavour::Invocation);
    let tf = sess.var_type(db, f);
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: chain_s,
            rhs: a_of(tf),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    assert!(sess.has_pending_forks());
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: alpha,
            rhs: tf,
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(f).and_then(|v| v.instantiation), Some(alpha));
}

/// Independent fork points solve in separate connected components so ten
/// independent forks with one failing constraint solve linearly and prove the
/// contradiction (`K10004`, not `unsettled`).
#[test]
fn fork_point_partitions_independent_forks_into_disjoint_components() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Alpha
         class Beta
         class Other
         interface A<E>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let class_id = |name: &str| {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let alpha = applied(db, class_id("Alpha"), vec![]);
    let beta = applied(db, class_id("Beta"), vec![]);
    let other = applied(db, class_id("Other"), vec![]);
    let a_id = class_id("A");
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let both = Type::new(
        db,
        TypeKind::Intersection(Box::new([a_of(alpha), a_of(beta)])),
        Nullability::NotNull,
    );

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let vars: Vec<_> = (0..10)
        .map(|_| sess.new_var(InferVarFlavour::Invocation))
        .collect();
    for (i, &v) in vars.iter().enumerate() {
        let tv = sess.var_type(db, v);
        assert!(sess.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs: both,
                rhs: a_of(tv),
                rel: Rel::Subtype,
                source: BoundSource::Argument(i as u16),
            },
        ));
    }
    let last_ty = sess.var_type(db, vars[9]);
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: other,
            rhs: last_ty,
            rel: Rel::Subtype,
            source: BoundSource::Argument(10),
        },
    ));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);
    assert!(!sess.unsettled);
    assert!(
        !sess
            .failure
            .is_some_and(|c| c.source.is_from_declared_bound()),
        "proved contradiction should remain a call-site failure (K10004)"
    );
}

/// Satisfiable-over-budget fork components (257 identical forks on one
/// variable `F`, exceeding `MAX_FORK_ATTEMPTS = 256`) must return
/// `ForkOutcome::BudgetExhausted` and must not mark `inconsistent` or
/// `unsettled` in either `Full` or `Partial` mode (`REQ-8499`).
#[test]
fn fork_point_satisfiable_over_budget_does_not_falsely_contradict_in_full_or_partial() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Alpha
         class Beta
         interface A<E>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let class_id = |name: &str| {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let alpha = applied(db, class_id("Alpha"), vec![]);
    let beta = applied(db, class_id("Beta"), vec![]);
    let a_id = class_id("A");
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let both = Type::new(
        db,
        TypeKind::Intersection(Box::new([a_of(alpha), a_of(beta)])),
        Nullability::NotNull,
    );

    let build = || {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let f = sess.new_var(InferVarFlavour::Invocation);
        let tf = sess.var_type(db, f);
        sess.set_return_type(a_of(tf));
        for i in 0..=MAX_FORK_ATTEMPTS {
            assert!(sess.add_constraint(
                db,
                &KotlinPolicy,
                Constraint {
                    lhs: both,
                    rhs: a_of(tf),
                    rel: Rel::Subtype,
                    source: BoundSource::Argument(i as u16),
                },
            ));
        }
        assert!(sess.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs: beta,
                rhs: tf,
                rel: Rel::Subtype,
                source: BoundSource::Argument((MAX_FORK_ATTEMPTS + 1) as u16),
            },
        ));
        (sess, f)
    };

    // Direct outcome check proves the search genuinely exhausted the budget.
    let (mut direct, _) = build();
    direct.incorporate(db, &KotlinPolicy);
    let pending = std::mem::take(&mut direct.fork_points);
    let components = partition_independent_forks(&direct, db, pending);
    assert_eq!(components.len(), 1);
    let mut budget = MAX_FORK_ATTEMPTS;
    let outcome = try_resolve_forks(&mut direct, db, &KotlinPolicy, &components[0], &mut budget);
    assert!(
        matches!(outcome, ForkOutcome::BudgetExhausted),
        "257 shared forks must exhaust MAX_FORK_ATTEMPTS, got {outcome:?}"
    );
    assert_eq!(budget, 0);

    // Full mode: must not falsely report inconsistent/unsettled and still
    // resolves `F = Beta` from its non-fork constraint.
    let (mut full, f) = build();
    full.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!full.inconsistent);
    assert!(!full.unsettled);
    assert!(full.failure.is_none());
    assert_eq!(full.var(f).and_then(|v| v.instantiation), Some(beta));

    // Partial mode: must not falsely reject an applicable overload and must
    // leave the pending forks uncommitted.
    let (mut partial, f) = build();
    partial.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Partial),
    );
    assert!(!partial.inconsistent);
    assert!(!partial.unsettled);
    assert!(partial.failure.is_none());
    assert!(partial.has_pending_forks());
    assert_eq!(partial.var(f).and_then(|v| v.instantiation), None);
}

/// A genuinely exhausted search over an entangled component (even where every
/// explored leaf violates a declared upper bound) must return
/// `ForkOutcome::BudgetExhausted` and must not fabricate `inconsistent` or
/// `K10005` attribution in `Full` or `Partial` mode.
#[test]
fn fork_point_genuinely_exhausted_search_does_not_fabricate_attribution() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
         class Alpha
         class Beta
         class Rock
         class Plant
         interface A<E>
         interface Box<E>
         interface RockBox : Box<Rock>
         interface PlantBox : Box<Plant>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let class_id = |name: &str| {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let animal = applied(db, class_id("Animal"), vec![]);
    let alpha = applied(db, class_id("Alpha"), vec![]);
    let beta = applied(db, class_id("Beta"), vec![]);
    let a_id = class_id("A");
    let box_id = class_id("Box");
    let rock_box = applied(db, class_id("RockBox"), vec![]);
    let plant_box = applied(db, class_id("PlantBox"), vec![]);
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let box_of = |arg| applied(db, box_id, vec![TypeArg::Invariant(arg)]);
    let ab_fork = Type::new(
        db,
        TypeKind::Intersection(Box::new([a_of(alpha), a_of(beta)])),
        Nullability::NotNull,
    );
    let bad_box_fork = Type::new(
        db,
        TypeKind::Intersection(Box::new([rock_box, plant_box])),
        Nullability::NotNull,
    );

    // 8 locally consistent 2-branch forks (`2^8 = 256` combinations) linked
    // through a shared variable `g`, followed by a declared-bound-failing fork
    // on `b` (also linked to `g`): exploring all leaves exceeds 256 trials.
    let build = || {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let g = sess.new_var(InferVarFlavour::Invocation);
        let tg = sess.var_type(db, g);
        let b = sess.new_var(InferVarFlavour::Invocation);
        let tb = sess.var_type(db, b);
        sess.push_bound(b, Bound::upper(animal, BoundSource::DeclaredBound));
        let vars: Vec<_> = (0..8)
            .map(|_| sess.new_var(InferVarFlavour::Invocation))
            .collect();
        for (i, &v) in vars.iter().enumerate() {
            let tv = sess.var_type(db, v);
            assert!(sess.add_constraint(
                db,
                &KotlinPolicy,
                Constraint {
                    lhs: tv,
                    rhs: tg,
                    rel: Rel::Subtype,
                    source: BoundSource::Argument(i as u16),
                },
            ));
            assert!(sess.add_constraint(
                db,
                &KotlinPolicy,
                Constraint {
                    lhs: ab_fork,
                    rhs: a_of(tv),
                    rel: Rel::Subtype,
                    source: BoundSource::Argument((10 + i) as u16),
                },
            ));
        }
        assert!(sess.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs: tb,
                rhs: tg,
                rel: Rel::Subtype,
                source: BoundSource::Argument(20),
            },
        ));
        assert!(sess.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs: bad_box_fork,
                rhs: box_of(tb),
                rel: Rel::Subtype,
                source: BoundSource::Argument(21),
            },
        ));
        sess
    };

    let mut direct = build();
    direct.incorporate(db, &KotlinPolicy);
    let pending = std::mem::take(&mut direct.fork_points);
    let components = partition_independent_forks(&direct, db, pending);
    assert_eq!(components.len(), 1);
    let mut budget = MAX_FORK_ATTEMPTS;
    let outcome = try_resolve_forks(&mut direct, db, &KotlinPolicy, &components[0], &mut budget);
    assert!(
        matches!(outcome, ForkOutcome::BudgetExhausted),
        "entangled 2^8-leaf component must genuinely exhaust budget, got {outcome:?}"
    );
    assert_eq!(budget, 0);

    for mode in [
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
        CompletionMode::Kotlin(KotlinCompletionMode::Partial),
    ] {
        let mut sess = build();
        sess.solve(db, &KotlinPolicy, mode);
        assert!(
            !sess.inconsistent,
            "exhausted search must not report unproved contradiction in {mode:?}"
        );
        assert!(!sess.unsettled);
        assert!(
            sess.failure.is_none(),
            "exhausted search must not fabricate failure attribution in {mode:?}"
        );
    }
}

/// In `Partial` mode, `left_open` return-type variables must still participate
/// in fork partitioning across repeated satisfiability probes (before and
/// after fixing unrelated variables), without committing any fork bounds.
#[test]
fn fork_point_partial_mode_partitions_left_open_vars_across_repeated_probes() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Alpha
         class Beta
         class Other
         interface A<E>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let class_id = |name: &str| {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let alpha = applied(db, class_id("Alpha"), vec![]);
    let beta = applied(db, class_id("Beta"), vec![]);
    let other = applied(db, class_id("Other"), vec![]);
    let a_id = class_id("A");
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let intersect = |left, right| {
        Type::new(
            db,
            TypeKind::Intersection(Box::new([left, right])),
            Nullability::NotNull,
        )
    };

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [u, f] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let tf = sess.var_type(db, f);
    sess.set_return_type(a_of(tf));
    sess.push_bound(u, Bound::lower(alpha, BoundSource::Argument(0)));

    // Two forks sharing the return-type variable `F`:
    // Fork 1 orders `[Alpha, Beta]` (rightmost tried first -> `Alpha` first).
    // Fork 2 orders `[Other, Beta]` (rightmost tried first -> `Other` first).
    // Unique consistent solution is `F = Beta`.
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect(a_of(beta), a_of(alpha)),
            rhs: a_of(tf),
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect(a_of(beta), a_of(other)),
            rhs: a_of(tf),
            rel: Rel::Subtype,
            source: BoundSource::Argument(2),
        },
    ));

    // Partial mode runs probe #1, fixes `U = Alpha`, then runs probe #2 with
    // `F` in `left_open`: both probes must keep the two forks in one component,
    // remain satisfiable, and commit no bounds on `F`.
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Partial),
    );
    assert!(
        !sess.inconsistent,
        "repeated Partial probes over left_open variable must remain satisfiable"
    );
    assert!(!sess.unsettled);
    assert_eq!(sess.var(u).and_then(|v| v.instantiation), Some(alpha));
    assert_eq!(sess.var(f).and_then(|v| v.instantiation), None);
    assert!(sess.has_pending_forks());
    assert!(
        sess.var(f).is_some_and(|v| v.bounds.all().next().is_none()),
        "Partial probing must not commit any fork bounds onto F"
    );

    // Completing in Full mode commits the unique consistent branch `F = Beta`.
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert!(!sess.has_pending_forks());
    assert_eq!(sess.var(f).and_then(|v| v.instantiation), Some(beta));
}

#[test]
fn partition_independent_forks_links_forks_sharing_var_behind_fixed_instantiation() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Alpha
         class Beta
         interface A<E>
         class List<T>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let class_id = |name: &str| {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let alpha = applied(db, class_id("Alpha"), vec![]);
    let beta = applied(db, class_id("Beta"), vec![]);
    let a_id = class_id("A");
    let list_id = class_id("List");
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let list_of = |arg| applied(db, list_id, vec![TypeArg::Invariant(arg)]);
    let intersect = |left, right| {
        Type::new(
            db,
            TypeKind::Intersection(Box::new([left, right])),
            Nullability::NotNull,
        )
    };

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [v, w] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let tv = sess.var_type(db, v);
    let tw = sess.var_type(db, w);

    // Fork 1 mentions `v`; Fork 2 mentions `w`.
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect(a_of(list_of(alpha)), a_of(list_of(beta))),
            rhs: a_of(tv),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect(a_of(alpha), a_of(beta)),
            rhs: a_of(tw),
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));

    // Fix `v := List<w>`: Fork 1 now transitively shares open `w` with Fork 2.
    sess.fix(db, &KotlinPolicy, v, list_of(tw));
    let pending = std::mem::take(&mut sess.fork_points);
    assert_eq!(pending.len(), 2);
    let components = partition_independent_forks(&sess, db, pending);
    assert_eq!(
        components.len(),
        1,
        "forks sharing open var `w` behind fixed `v := List<w>` must be grouped together"
    );
}
