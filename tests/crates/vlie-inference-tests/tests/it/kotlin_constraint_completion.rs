// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferVarFlavour, IntegerConstant, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{
    CompletionMode, Constraint, InferenceSession, KotlinCompletionMode, Rel,
};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_inference_constraints_kotlin::completion::compute_completion_mode;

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

/// `KotlinCompletionMode::Full` commits fork points, fixes return-type
/// variables (including declared upper bounds), and pins wholly
/// unconstrained variables to `Error`.
#[test]
fn kotlin_full_mode_resolves_forks_fixes_return_vars_and_pins_uninferred_to_error() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
             class Box<T>
             interface A<E>
             interface B : A<Int>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let animal = applied(db, lookup("Animal"), vec![]);
    let box_id = lookup("Box");
    let a_id = lookup("A");
    let b_ty = applied(db, lookup("B"), vec![]);
    let int_ty = vlie_type_views::kotlin_view::builtin(db, view, "Int");
    let string_ty = vlie_type_views::kotlin_view::builtin(db, view, "String");
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let intersect = Type::new(
        db,
        TypeKind::Intersection(Box::new([a_of(string_ty), b_ty])),
        Nullability::NotNull,
    );

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [ret_var, fork_var, decl_var, open_var] =
        [(); 4].map(|()| sess.new_var(InferVarFlavour::Invocation));
    sess.set_return_type(applied(
        db,
        box_id,
        vec![TypeArg::Invariant(sess.var_type(db, ret_var))],
    ));
    sess.push_bound(ret_var, Bound::lower(string_ty, BoundSource::Argument(0)));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect,
            rhs: a_of(sess.var_type(db, fork_var)),
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: int_ty,
            rhs: sess.var_type(db, fork_var),
            rel: Rel::Subtype,
            source: BoundSource::Argument(2),
        },
    ));
    sess.push_bound(decl_var, Bound::upper(animal, BoundSource::DeclaredBound));

    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert!(!sess.has_pending_forks());
    assert_eq!(
        sess.var(ret_var).and_then(|v| v.instantiation),
        Some(string_ty)
    );
    assert_eq!(
        sess.var(fork_var).and_then(|v| v.instantiation),
        Some(int_ty)
    );
    assert_eq!(
        sess.var(decl_var).and_then(|v| v.instantiation),
        Some(animal)
    );
    assert!(
        sess.var(open_var)
            .and_then(|v| v.instantiation)
            .is_some_and(|t| matches!(t.kind(db), TypeKind::Error))
    );
}

/// `KotlinCompletionMode::Partial` fixes variables unrelated to the return
/// type, leaves return-type variables (and variables connected to them
/// through bounds) open, keeps unconstrained variables open rather than
/// pinning them to `Error`, leaves satisfiable forks uncommitted, and
/// flags a contradiction when all fork branches fail.
#[test]
fn kotlin_partial_mode_skips_return_vars_preserves_forks_and_detects_fork_contradiction() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Alpha
             class Beta
             class Box<T>
             class Other
             interface A<E>
             interface B : A<Alpha>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let alpha = applied(db, lookup("Alpha"), vec![]);
    let beta = applied(db, lookup("Beta"), vec![]);
    let box_id = lookup("Box");
    let other = applied(db, lookup("Other"), vec![]);
    let a_id = lookup("A");
    let b_ty = applied(db, lookup("B"), vec![]);
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let intersect = Type::new(
        db,
        TypeKind::Intersection(Box::new([a_of(beta), b_ty])),
        Nullability::NotNull,
    );

    // Satisfiable fork + return-type var + linked var + unrelated var + unconstrained var.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [unrelated, ret_var, linked, fork_var, unconstrained] =
        [(); 5].map(|()| sess.new_var(InferVarFlavour::Invocation));
    sess.set_return_type(applied(
        db,
        box_id,
        vec![TypeArg::Invariant(sess.var_type(db, ret_var))],
    ));
    sess.push_bound(unrelated, Bound::lower(beta, BoundSource::Argument(0)));
    sess.push_bound(ret_var, Bound::lower(alpha, BoundSource::Argument(1)));
    sess.push_bound(
        linked,
        Bound::upper(sess.var_type(db, ret_var), BoundSource::Argument(2)),
    );
    sess.push_bound(linked, Bound::lower(alpha, BoundSource::Argument(3)));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect,
            rhs: a_of(sess.var_type(db, fork_var)),
            rel: Rel::Subtype,
            source: BoundSource::Argument(4),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: alpha,
            rhs: sess.var_type(db, fork_var),
            rel: Rel::Subtype,
            source: BoundSource::Argument(5),
        },
    ));

    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Partial),
    );
    assert!(!sess.inconsistent);
    assert!(
        sess.has_pending_forks(),
        "Partial mode must not commit satisfiable fork points"
    );
    assert_eq!(
        sess.var(unrelated).and_then(|v| v.instantiation),
        Some(beta)
    );
    assert_eq!(sess.var(ret_var).and_then(|v| v.instantiation), None);
    assert_eq!(sess.var(linked).and_then(|v| v.instantiation), None);
    assert_eq!(sess.var(unconstrained).and_then(|v| v.instantiation), None);

    // Unsatisfiable fork: Partial mode still detects the contradiction.
    let mut bad = InferenceSession::new(view);
    bad.nullable_occurrences = true;
    let f = bad.new_var(InferVarFlavour::Invocation);
    assert!(bad.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect,
            rhs: a_of(bad.var_type(db, f)),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    assert!(bad.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: other,
            rhs: bad.var_type(db, f),
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    bad.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Partial),
    );
    assert!(
        bad.inconsistent,
        "Partial mode must detect contradictions across all fork branches"
    );
}

/// `KotlinCompletionMode::UntilFirstLambda` commits fork points, fixes
/// input/non-output variables and function-typed upper-bounded outputs,
/// holds non-function upper-bounded postponed outputs open, and leaves
/// unconstrained variables open.
#[test]
fn kotlin_until_first_lambda_mode_resolves_forks_fixes_inputs_and_holds_non_function_outputs() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
             class Cat : Animal()
             class Consumer<in T>
             class Pair<out A, out B>
             interface A<E>
             interface B : A<Int>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let animal = applied(db, lookup("Animal"), vec![]);
    let cat = applied(db, lookup("Cat"), vec![]);
    let consumer = lookup("Consumer");
    let pair = lookup("Pair");
    let a_id = lookup("A");
    let b_ty = applied(db, lookup("B"), vec![]);
    let int_ty = vlie_type_views::kotlin_view::builtin(db, view, "Int");
    let string_ty = vlie_type_views::kotlin_view::builtin(db, view, "String");
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty]),
            ret: string_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let intersect = Type::new(
        db,
        TypeKind::Intersection(Box::new([a_of(string_ty), b_ty])),
        Nullability::NotNull,
    );

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [input_var, output_plain, output_fn, open_var] =
        [(); 4].map(|()| sess.new_var(InferVarFlavour::Invocation));
    sess.mark_postponed_output(output_plain);
    sess.mark_postponed_output(output_fn);

    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect,
            rhs: a_of(sess.var_type(db, input_var)),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: int_ty,
            rhs: sess.var_type(db, input_var),
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    sess.push_bound(
        output_plain,
        Bound::upper(animal, BoundSource::ExpectedType),
    );
    sess.push_bound(output_fn, Bound::upper(fn_ty, BoundSource::ExpectedType));

    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda),
    );
    assert!(!sess.inconsistent);
    assert!(!sess.has_pending_forks());
    assert_eq!(
        sess.var(input_var).and_then(|v| v.instantiation),
        Some(int_ty)
    );
    assert_eq!(sess.var(output_plain).and_then(|v| v.instantiation), None);
    assert_eq!(
        sess.var(output_fn).and_then(|v| v.instantiation),
        Some(fn_ty)
    );
    assert_eq!(sess.var(open_var).and_then(|v| v.instantiation), None);

    // Contravariant-only return type (`Pair<Consumer<input>, Pair<Consumer<out_plain>, Consumer<out_fn>>>`):
    // in `UntilFirstLambda`, a contravariant input variable resolves from
    // its call-site upper bound (`Animal`) ahead of its lower bound (`Cat`),
    // while a contravariant postponed output with only a non-function upper
    // bound stays open and a function-bounded postponed output still fixes.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [contra_input, contra_out_plain, contra_out_fn] =
        [(); 3].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let cons = |id| {
        applied(
            db,
            consumer,
            vec![TypeArg::Invariant(sess.var_type(db, id))],
        )
    };
    let ret = applied(
        db,
        pair,
        vec![
            TypeArg::Invariant(cons(contra_input)),
            TypeArg::Invariant(applied(
                db,
                pair,
                vec![
                    TypeArg::Invariant(cons(contra_out_plain)),
                    TypeArg::Invariant(cons(contra_out_fn)),
                ],
            )),
        ],
    );
    sess.set_return_type(ret);
    sess.mark_postponed_output(contra_out_plain);
    sess.mark_postponed_output(contra_out_fn);
    sess.push_bound(contra_input, Bound::lower(cat, BoundSource::Argument(0)));
    sess.push_bound(contra_input, Bound::upper(animal, BoundSource::Argument(1)));
    sess.push_bound(
        contra_out_plain,
        Bound::upper(animal, BoundSource::Argument(2)),
    );
    sess.push_bound(contra_out_fn, Bound::upper(fn_ty, BoundSource::Argument(3)));

    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda),
    );
    assert!(!sess.inconsistent);
    assert_eq!(
        sess.var(contra_input).and_then(|v| v.instantiation),
        Some(animal),
        "contravariant input resolves from upper bound in UntilFirstLambda"
    );
    assert_eq!(
        sess.var(contra_out_plain).and_then(|v| v.instantiation),
        None,
        "contravariant postponed output with non-function upper bound stays open"
    );
    assert_eq!(
        sess.var(contra_out_fn).and_then(|v| v.instantiation),
        Some(fn_ty),
        "contravariant postponed output with function upper bound fixes"
    );
}

/// `KotlinCompletionMode::PclaPostponedCall` commits fork points, fixes
/// constrained variables even when they appear in the return type, and
/// leaves unconstrained or declared-bound-only variables open instead of
/// pinning them to `Error`.
#[test]
fn kotlin_pcla_postponed_call_mode_resolves_forks_fixes_constrained_and_leaves_unconstrained_open()
{
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
             class Box<T>
             interface A<E>
             interface B : A<Int>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let animal = applied(db, lookup("Animal"), vec![]);
    let box_id = lookup("Box");
    let a_id = lookup("A");
    let b_ty = applied(db, lookup("B"), vec![]);
    let int_ty = vlie_type_views::kotlin_view::builtin(db, view, "Int");
    let string_ty = vlie_type_views::kotlin_view::builtin(db, view, "String");
    let a_of = |arg| applied(db, a_id, vec![TypeArg::Invariant(arg)]);
    let intersect = Type::new(
        db,
        TypeKind::Intersection(Box::new([a_of(string_ty), b_ty])),
        Nullability::NotNull,
    );

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [ret_var, fork_var, decl_only, open_var] =
        [(); 4].map(|()| sess.new_var(InferVarFlavour::Invocation));
    sess.set_return_type(applied(
        db,
        box_id,
        vec![TypeArg::Invariant(sess.var_type(db, ret_var))],
    ));
    sess.push_bound(ret_var, Bound::lower(string_ty, BoundSource::Argument(0)));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: intersect,
            rhs: a_of(sess.var_type(db, fork_var)),
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
    ));
    assert!(sess.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs: int_ty,
            rhs: sess.var_type(db, fork_var),
            rel: Rel::Subtype,
            source: BoundSource::Argument(2),
        },
    ));
    sess.push_bound(decl_only, Bound::upper(animal, BoundSource::DeclaredBound));

    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::PclaPostponedCall),
    );
    assert!(!sess.inconsistent);
    assert!(!sess.has_pending_forks());
    assert_eq!(
        sess.var(ret_var).and_then(|v| v.instantiation),
        Some(string_ty)
    );
    assert_eq!(
        sess.var(fork_var).and_then(|v| v.instantiation),
        Some(int_ty)
    );
    assert_eq!(sess.var(decl_only).and_then(|v| v.instantiation), None);
    assert_eq!(sess.var(open_var).and_then(|v| v.instantiation), None);
}

/// K2's `CompletionModeCalculator` chooses `Full` for ground return types,
/// covariant variables with non-ILT lower bounds, and invariant/contravariant
/// variables with proper equality bounds, while choosing `Partial` for
/// invariant/contravariant variables with only lower bounds, ILT-only lower
/// bounds, and declared-bound-only variables.
#[test]
fn completion_mode_calculator_follows_k2_variance_and_ilt_rules() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Producer<out T>
             class Consumer<in T>
             class Box<T>
             open class Animal",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let producer = lookup("Producer");
    let consumer = lookup("Consumer");
    let box_id = lookup("Box");
    let animal = applied(db, lookup("Animal"), vec![]);
    let string_ty = vlie_type_views::kotlin_view::builtin(db, view, "String");
    let long_ty = vlie_type_views::kotlin_view::builtin(db, view, "Long");
    let ilt = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let null_ty = Type::null_type(db);

    // Ground return type -> Full.
    let sess = InferenceSession::new(view);
    assert_eq!(
        compute_completion_mode(db, &sess, string_ty),
        KotlinCompletionMode::Full
    );

    // Covariant `Producer<T>` with proper lower bound -> Full.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::lower(string_ty, BoundSource::Argument(0)));
    sess.incorporate(db, &KotlinPolicy);
    let prod_t = applied(db, producer, vec![TypeArg::Invariant(sess.var_type(db, t))]);
    assert_eq!(
        compute_completion_mode(db, &sess, prod_t),
        KotlinCompletionMode::Full
    );

    // Invariant `Box<T>` and contravariant `Consumer<T>` with lower bound only -> Partial.
    let box_t = applied(db, box_id, vec![TypeArg::Invariant(sess.var_type(db, t))]);
    let cons_t = applied(db, consumer, vec![TypeArg::Invariant(sess.var_type(db, t))]);
    assert_eq!(
        compute_completion_mode(db, &sess, box_t),
        KotlinCompletionMode::Partial
    );
    assert_eq!(
        compute_completion_mode(db, &sess, cons_t),
        KotlinCompletionMode::Partial
    );

    // With proper equality bound -> Full even for invariant `Box<T>` and `Consumer<T>`.
    sess.push_bound(t, Bound::equal(string_ty, BoundSource::Argument(1)));
    sess.incorporate(db, &KotlinPolicy);
    assert_eq!(
        compute_completion_mode(db, &sess, box_t),
        KotlinCompletionMode::Full
    );
    assert_eq!(
        compute_completion_mode(db, &sess, cons_t),
        KotlinCompletionMode::Full
    );

    // ILT-only lower bound (or ILT + Nothing?) on covariant `T` -> Partial.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::lower(ilt, BoundSource::Argument(0)));
    sess.push_bound(t, Bound::lower(null_ty, BoundSource::Argument(1)));
    sess.incorporate(db, &KotlinPolicy);
    assert_eq!(
        compute_completion_mode(db, &sess, sess.var_type(db, t)),
        KotlinCompletionMode::Partial
    );
    // Adding a non-Nothing non-ILT proper lower bound (`Long`) -> Full.
    sess.push_bound(t, Bound::lower(long_ty, BoundSource::Argument(2)));
    sess.incorporate(db, &KotlinPolicy);
    assert_eq!(
        compute_completion_mode(db, &sess, sess.var_type(db, t)),
        KotlinCompletionMode::Full
    );

    // Declared upper bound only -> Partial.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::upper(animal, BoundSource::DeclaredBound));
    sess.incorporate(db, &KotlinPolicy);
    assert_eq!(
        compute_completion_mode(db, &sess, sess.var_type(db, t)),
        KotlinCompletionMode::Partial
    );
}
