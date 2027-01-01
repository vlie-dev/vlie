// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2 completion-mode calculation (`CompletionModeCalculator`).
//!
//! Decides whether a nested Kotlin call in argument position without a
//! proper expected type can run
//! [`vlie_inference_constraints::KotlinCompletionMode::Full`] immediately or must
//! stay in [`vlie_inference_constraints::KotlinCompletionMode::Partial`] so the
//! enclosing call can still constrain its return-type variables.

use std::collections::VecDeque;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_item_tree::Variance;
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type};

use crate::direction::walk_type_variances;
use crate::readiness::{contains_integer_literal, is_nothing_type};
use vlie_inference_constraints::bounds::{BoundKind, BoundSource};
use vlie_inference_constraints::{InferenceSession, KotlinCompletionMode};

/// Required constraint direction for a return-type-reachable variable before
/// full completion is safe without seeing the enclosing call's expected type.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum FixationDirection {
    /// Covariant (`out`) position: the enclosing call can only add upper
    /// bounds `α <: Expected`, so a proper lower or equality bound is enough.
    ToSubtype,
    /// Invariant or contravariant (`in`) position: the enclosing call may
    /// constrain `α` by equality or from below, so only a proper equality
    /// bound is enough.
    Equality,
}

/// Computes K2's `FULL` vs `PARTIAL` mode for a nested Kotlin call whose
/// substituted return type is `return_type`, assuming `sess` has already
/// incorporated its argument constraints.
pub fn compute_completion_mode<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    return_type: Type<'db>,
) -> KotlinCompletionMode {
    let return_type = sess.substitute(db, return_type);
    if sess.is_ground(db, return_type) {
        return KotlinCompletionMode::Full;
    }

    let mut directions: FxHashMap<InferVarId, FixationDirection> = FxHashMap::default();
    let mut queued: FxHashSet<(InferVarId, FixationDirection)> = FxHashSet::default();
    let mut types_to_process: VecDeque<(Type<'db>, Variance)> = VecDeque::new();
    types_to_process.push_back((return_type, Variance::Covariant));

    while let Some((ty, variance)) = types_to_process.pop_front() {
        salsa::Database::unwind_if_revision_cancelled(db);
        if sess.is_ground(db, ty) {
            continue;
        }
        let mut collected: Vec<(InferVarId, FixationDirection)> = Vec::new();
        collect_directions(db, sess, ty, variance, &mut collected);
        for (var_id, new_dir) in collected {
            let effective = *directions
                .entry(var_id)
                .and_modify(|old| {
                    if *old != FixationDirection::Equality && *old != new_dir {
                        *old = FixationDirection::Equality;
                    }
                })
                .or_insert(new_dir);
            if queued.insert((var_id, effective))
                && let Some(var) = sess.var(var_id)
            {
                let bound_variance = match effective {
                    FixationDirection::ToSubtype => Variance::Covariant,
                    FixationDirection::Equality => Variance::Invariant,
                };
                for bound in var.bounds.all() {
                    types_to_process.push_back((bound.ty, bound_variance));
                }
            }
        }
    }

    if directions
        .iter()
        .all(|(&var_id, &dir)| has_required_proper_constraint(db, sess, var_id, dir))
    {
        KotlinCompletionMode::Full
    } else {
        KotlinCompletionMode::Partial
    }
}

/// Walk `root` iteratively with effective variance, recording the required
/// [`FixationDirection`] for every open inference variable encountered.
fn collect_directions<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    root: Type<'db>,
    root_variance: Variance,
    out: &mut Vec<(InferVarId, FixationDirection)>,
) {
    let mut variances = Vec::new();
    walk_type_variances(db, sess, root, root_variance, &mut variances);
    out.extend(variances.into_iter().map(|(id, variance)| {
        let dir = match variance {
            Variance::Covariant => FixationDirection::ToSubtype,
            Variance::Contravariant | Variance::Invariant => FixationDirection::Equality,
        };
        (id, dir)
    }));
}

/// Mirrors K2's `CalculatorForNestedCall.hasProperConstraint`:
/// - `ToSubtype` accepts a proper non-declared lower or equality bound;
/// - `Equality` requires a proper non-declared equality bound;
/// - If any qualifying bound contains an integer literal type, a non-`Nothing`
///   non-ILT proper bound is also required so integer literals are not pinned
///   to `Int` before an outer target (such as `Long`) constrains them.
fn has_required_proper_constraint<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var_id: InferVarId,
    dir: FixationDirection,
) -> bool {
    let Some(var) = sess.var(var_id) else {
        return false;
    };
    let mut ilt_present = false;
    let mut proper_present = false;
    let mut non_nothing_proper_present = false;

    for bound in var.bounds.all() {
        if bound.source == BoundSource::DeclaredBound || !sess.is_ground(db, bound.ty) {
            continue;
        }
        let kind_ok = match dir {
            FixationDirection::ToSubtype => {
                matches!(bound.kind, BoundKind::Lower | BoundKind::Equal)
            }
            FixationDirection::Equality => bound.kind == BoundKind::Equal,
        };
        if !kind_ok {
            continue;
        }
        if contains_integer_literal(db, bound.ty) {
            ilt_present = true;
        } else if !is_nothing_type(db, bound.ty) {
            proper_present = true;
            non_nothing_proper_present = true;
        } else {
            proper_present = true;
        }
    }

    proper_present && (!ilt_present || non_nothing_proper_present)
}

#[cfg(test)]
mod tests {
    use vlie_declaration_index::ClassViewKey;
    use vlie_salsa::TestDb;
    use vlie_type_model::{InferVarFlavour, IntegerConstant, Nullability, Type, TypeArg, TypeKind};

    use super::compute_completion_mode;
    use crate::KotlinPolicy;
    use vlie_inference_constraints::bounds::{Bound, BoundSource};
    use vlie_inference_constraints::{
        CompletionMode, Constraint, InferenceSession, KotlinCompletionMode, Rel,
    };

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
}
