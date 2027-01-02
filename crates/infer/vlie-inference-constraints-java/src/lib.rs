// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java constraint solving policy and JLS applicability reductions.
//!
//! Reduction follows §18.2, incorporation all of §18.3, resolution §18.4's
//! `InferenceStep`s, and scheduling javac's `GraphSolver`: variables are
//! grouped into strongly connected components over their dependency edges, and
//! a component with no unsolved dependencies is solved first. javac
//! distinguishes two edge kinds, both modeled — `BOUND` (a variable mentions
//! another in one of its bounds, or in its capture bound) and `STUCK` (a
//! variable held up by a lambda or method reference waiting for its inputs).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A declared bound other than `Object` is an initial upper bound, and a variable starts with no other. | pure data structure or algorithm | REQ-9764 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/bounds.rs::each_declared_bound_but_object_is_an_upper_bound_in_declaration_order` |
//! | A constraint on a bare variable gives the one bound its side and its relation name. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/reduction.rs::a_variable_takes_the_bound_its_side_and_the_relation_name` |
//! | An error type in a constraint bounds nothing and contradicts nothing. | error path no source file can reach | REQ-2415 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/reduction.rs::an_error_type_on_either_side_says_nothing` |
//! | A lambda against a bare variable bounds nothing. | pure data structure or algorithm | REQ-5778 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/reduction.rs::a_function_type_bounds_a_variable_only_from_above` |
//! | Each kind of type argument bounds a variable by the wildcard it is contained in. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/structure.rs::a_type_argument_bounds_the_variable_by_the_wildcard_it_meets` |
//! | A capture or an intersection reduces through a part that reaches the class, and an intersection above is met in every part. | pure data structure or algorithm | REQ-5782 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/structure.rs::a_capture_and_an_intersection_reduce_through_what_bounds_them` |
//! | Nullness at any depth separates no two Java types under any relation. | pure data structure or algorithm | REQ-5850 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/ground.rs::nullness_at_no_depth_keeps_two_java_types_apart` |
//! | A type variable whose declaration can't be read contradicts no constraint. | error path no source file can reach | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/ground.rs::a_type_variable_whose_bounds_cannot_be_read_contradicts_nothing` |
//! | A raw type converts to a parameterization under compatibility alone, and the conversion is flagged. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/unchecked.rs::a_raw_type_converts_to_a_parameterization_unchecked_and_bounds_nothing` |
//! | A variable is scheduled after every variable its bounds name. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/scheduling.rs::a_variable_waits_for_those_its_bounds_name` |
//! | Within a cycle the variable with the strongest proper bound goes first, and the first declared of equals. | pure data structure or algorithm | REQ-2403 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/scheduling.rs::the_best_informed_variable_of_a_cycle_goes_first` |
//! | Each step set of resolution admits one more kind of bound. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/resolution.rs::each_step_set_admits_one_more_kind_of_bound` |
//! | A variable without bounds is `Object`, and stays unresolved when `Object` can't be read. | error path no source file can reach | REQ-9764 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/resolution.rs::a_variable_no_bound_informs_is_object_when_object_can_be_read` |
//! | A thrown variable is `RuntimeException` exactly when its proper bounds allow it. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/resolution.rs::a_thrown_variable_is_a_runtime_exception_where_its_bounds_allow` |
//! | A capture variable resolves to its own capture, in the last step alone. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/resolution.rs::a_capture_variable_resolves_to_its_own_capture_in_the_last_step` |
//! | The greatest lower bound is one type whatever the order of the bounds. | pure data structure or algorithm | REQ-2403 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/glb.rs::unrelated_bounds_give_one_intersection_in_every_order` |
//! | A greatest lower bound of types that share their parts takes linear time. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/glb.rs::a_type_that_shares_its_parts_is_read_in_linear_time` |
//! | Two classes bound one variable only when one extends the other. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/upper_bounds.rs::two_classes_bound_a_variable_only_when_one_extends_the_other` |
//! | Two upper bounds equate their arguments through the least classes they share, once each. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/upper_bounds.rs::only_the_least_common_classes_are_compared` |
//! | A variable that its own bound names is read as a wildcard bounded by that bound, in every position. | pure data structure or algorithm | REQ-5828 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/fresh.rs::a_recursive_bound_is_read_as_a_wildcard_bounded_by_itself` |
//! | The variables of a cycle are instantiated together and name none of each other. | pure data structure or algorithm | REQ-5828 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/fresh.rs::a_cycle_is_instantiated_together_starting_from_the_variable_asked_for` |
//! | A proper bound that a recursive bound contradicts gives a fresh type variable of both. | pure data structure or algorithm | REQ-5848 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/fresh.rs::a_proper_bound_that_contradicts_the_recursive_one_is_retried_as_fresh` |
//! | Two lower bounds that parameterize one class differently make a call's result resolve before its target. | pure data structure or algorithm | REQ-5845 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/eager.rs::two_parameterizations_of_one_class_are_joined_before_the_target` |
//! | Incorporation leaves one bound set whatever order the bounds arrive in. | pure data structure or algorithm | REQ-2403 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/incorporation.rs::incorporation_gives_one_bound_set_whatever_order_the_bounds_arrive_in` |
//! | A late raw result of a nested call makes the enclosing call unchecked, not the nested one. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/incorporation.rs::the_late_result_of_a_nested_call_charges_the_bound_of_the_enclosing_one` |
//! | Return capture variables substitute all owner parameters before their bounds are incorporated. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/capture_bound.rs::a_dependent_return_capture_constrains_its_sibling_parameter` |
//! | Return capture target failure is independent of wildcard fixation order. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/capture_bound.rs::return_capture_rechecks_its_target_after_wildcard_fixation` |
//! | Return capture target failure is independent of declared-bound fixation order. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/capture_bound.rs::return_capture_rechecks_its_target_after_declared_bound_fixation` |
//! | Capture dependencies through already fixed aliases still constrain scheduling. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/scheduling.rs::a_capture_variable_waits_for_dependencies_through_a_fixed_alias` |

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::{
    Bound, BoundSource, Constraint, InferVar, InferencePolicy, InferenceSession, Reduced,
    Resolution, StepSet,
};
use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{InferVarId, Type};

mod capture_bound;
mod eager;
mod fresh;
mod reduction;
mod resolution;
mod scheduling;
mod upper_bounds;

pub use capture_bound::capture_return_bound;
pub use eager::needs_eager_resolution;

/// JLS §18 inference policy.
pub struct JavaPolicy;

impl<'db> InferencePolicy<'db> for JavaPolicy {
    /// §18.1.3: each variable starts with its declared bound as an upper
    /// bound.
    ///
    /// The implicit `α <: Object` is left out, and a written `extends Object`
    /// (`<T extends @Nullable Object>`) with it: resolution gives a variable
    /// with no bound at all `Object` itself (REQ-9764), and a bound that every
    /// type meets would only make every variable look bounded from above.
    fn initial_bounds(
        &self,
        db: &'db dyn Db,
        _var: &InferVar<'db>,
        declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        declared
            .iter()
            .filter(|b| !b.is_bare(db, WellKnownType::JavaLangObject))
            .map(|b| Bound::upper(*b, BoundSource::DeclaredBound))
            .collect()
    }

    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool {
        reduction::reduce(self, db, sess, c, out, &mut false)
    }

    /// §18.2 reduction: Java null, boxing/unboxing compatibility, raw-type
    /// unchecked conversion, standalone functional expressions, Java ground
    /// checks, and shared structural decomposition.
    fn reduce_with(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
        unchecked: &mut bool,
    ) -> bool {
        reduction::reduce(self, db, sess, c, out, unchecked)
    }

    /// javac's `GraphSolver`: the unsolved variables grouped into strongly
    /// connected components over their dependency edges, a component that
    /// depends on no other solved first, and within it a variable that has a
    /// proper bound before one whose bounds still name the others.
    fn next_to_fix(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)> {
        scheduling::next_variable(db, sess).map(|id| (id, StepSet::Eq))
    }

    /// §18.4 `InferenceStep`.
    ///
    /// `EQ` takes an equality bound; `LOWER` the `lub` of the lower bounds;
    /// `UPPER` the `glb` of the upper bounds. javac's `BoundFilter` admits only
    /// proper bounds. The scheduler already fixes a variable's dependencies
    /// first, so a bound that still mentions an open variable is left only in a
    /// cycle or a self-reference (`B extends Builder<M, B>`): a proper bound is
    /// preferred, and an improper one is used only when nothing proper exists
    /// — javac instantiates a fresh capture there, and the caller closes the
    /// variable left over into a wildcard.
    fn resolve(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        steps: StepSet,
    ) -> Resolution<'db> {
        resolution::resolve(db, sess, var, steps)
    }

    fn upper_bounds_compatible(
        &self,
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        existing_uppers: &[Type<'db>],
        added: Type<'db>,
    ) -> bool {
        upper_bounds::compatible(db, view, existing_uppers, added)
    }

    fn upper_bounds_imply(
        &self,
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        a: Type<'db>,
        b: Type<'db>,
    ) -> Vec<(Type<'db>, Type<'db>)> {
        upper_bounds::implied_equalities(db, view, a, b)
    }

    /// Java approximation is capture conversion plus `lub`/`glb`, which
    /// resolution already applies, so a resolved type is used as-is.
    fn approximate(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        _var: &InferVar<'db>,
        t: Type<'db>,
    ) -> Type<'db> {
        t
    }

    /// JLS 18.4's second method, as javac applies it.
    fn fresh_type_variable(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
    ) -> Option<Type<'db>> {
        fresh::type_variable(db, sess, var)
    }

    fn fresh_cycle_instantiations(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
    ) -> Option<Vec<(InferVarId, Type<'db>)>> {
        fresh::cycle_instantiations(db, sess, var)
    }
}
