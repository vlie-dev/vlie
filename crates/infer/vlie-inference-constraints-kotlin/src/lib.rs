// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin constraint solving policy, readiness, completion modes,
//! capture approximation, and bounds checks.
//!
//! The engine, the bound representation, and the neutral structural reduction
//! and resolution helpers are shared with Java and live in
//! `vlie-inference-constraints`; Kotlin's own rules live here:
//!
//! - **Nullability is significant.** K2's `ConstraintInjector` keeps `String`
//!   and `String?` apart, so ground checks compare types as-is, nullable
//!   inference variables (`α?`) reduce directly, and a `Nothing?` lower bound
//!   makes the resolved type nullable.
//! - **No boxing.** Kotlin has no primitive/boxed split at the type level, so
//!   compatibility (`S → T`) is plain subtyping.
//! - **Declaration-site variance.** Bare arguments at `out`/`in` parameters
//!   relax under subtyping via `ReductionOptions::declaration_site_variance`.
//! - **Default upper bound.** `kotlin.Any?` (and unannotated Java `Object` /
//!   platform `kotlin.Any!`) is filtered from declared upper bounds in
//!   `initial_bounds`, while explicit non-null `kotlin.Any` is kept.
//! - **Fork-point resolution.** When a Kotlin constraint can hold in more than
//!   one way (such as an intersection type `A<T> & B <: A<F>` or a
//!   multi-bounded declared type parameter), reduction records a
//!   `vlie_inference_constraints::ForkPoint` and the solver commits the first
//!   consistent branch by bounded backtracking after incorporating non-fork
//!   constraints.
//! - **K2 completion modes.** `completion::compute_completion_mode` decides
//!   `Full` vs `Partial` for nested argument calls.
//!
//! Scheduling follows K2's `VariableReadinessCalculator` lexicographic
//! readiness qualities, breaking ties by declaration order. Resolution
//! follows K2's `ResultTypeResolver`: equality first, then the `lub` of the
//! lower bounds, and the intersection of the upper bounds where no lower
//! bound says more than `Nothing`. Integer literal types and captured types
//! are approximated inside the solver through `KotlinPolicy::approximate`,
//! and solved instantiations are verified against their concrete resolved
//! declared bounds (`REQ-6055`).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A lower bound decides a Kotlin type argument wherever the result names its parameter; the upper bounds decide when there is none. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/resolution.rs::a_lower_bound_decides_in_every_position_of_the_result` |
//! | A lone `null` argument takes the type of an upper bound that the call gives, and not of one that is only declared. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/resolution.rs::a_lone_null_yields_to_an_upper_bound_of_the_call` |
//! | A reified type argument is `Nothing` or `Nothing?` only without an upper bound. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/resolution.rs::a_reified_variable_is_nothing_only_without_an_upper_bound` |
//! | A recursive invariant class parameter that its own class bounds gets a captured argument when nothing else says one. | pure data structure or algorithm | REQ-6053 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/resolution.rs::a_self_typed_bound_alone_gives_a_capture_of_itself` |
//! | A declared bound says enough to infer a type parameter by when its class bounds its own parameter by itself, in the same bound. | pure data structure or algorithm | REQ-6053 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/self_type.rs::a_class_promises_a_type_when_it_bounds_its_own_parameter_by_itself` |
//! | The upper bounds of a variable meet in one intersection, whatever their order. | pure data structure or algorithm | REQ-2403 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/upper_bounds.rs::unrelated_upper_bounds_meet_in_one_intersection_in_every_order` |
//! | A bound of unknown type contradicts nothing and leaves the known ones to decide. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/upper_bounds.rs::an_unknown_upper_bound_leaves_the_known_ones_to_decide` |
//! | The bounds of a call close to the same set in every order of its constraints. | pure data structure or algorithm | REQ-2403 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/incorporation.rs::the_closure_of_the_bounds_is_the_same_in_every_order` |
//! | A contradiction through two variables is found in both orders of their bounds. | pure data structure or algorithm | REQ-6054 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/incorporation.rs::a_contradiction_through_two_variables_is_found_in_both_orders` |
//! | An instantiation of the enclosing call solves the variables inside the bounds of a nested one. | pure data structure or algorithm | REQ-2409 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/fixation.rs::an_instantiation_solves_the_variable_inside_another_bound` |
//! | A type below a nullable occurrence of a variable bounds the variable by its non-null part. | pure data structure or algorithm | REQ-2412 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/nullable_variable.rs::a_type_below_a_nullable_variable_bounds_it_by_its_non_null_part` |
//! | A nullable occurrence of a variable is only below a type that takes `null`. | pure data structure or algorithm | REQ-2412 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/nullable_variable.rs::a_nullable_variable_is_only_below_a_type_that_takes_null` |
//! | A nullable type is never below or equal to a non-null class. | pure data structure or algorithm | REQ-2412 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/reduction.rs::a_nullable_type_is_never_below_or_equal_to_a_non_null_class` |
//! | A definitely non-null variable reduces to bounds of its variable and never equals a nullable type. | pure data structure or algorithm | REQ-2412 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/reduction.rs::a_definitely_non_null_variable_reduces_to_bounds_of_its_variable` |
//! | A bare argument bounds a variable by the declared variance of its parameter. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/variance.rs::a_bare_argument_bounds_the_variable_by_the_declared_variance` |
//! | A mapped Java class reduces by the variance of its Kotlin class. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/variance.rs::a_mapped_class_reduces_by_the_variance_of_its_kotlin_class` |
//! | A fork takes the branch that the other arguments allow, and contradicts when none holds. | pure data structure or algorithm | REQ-6054 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/forks.rs::a_fork_point_takes_the_branch_that_another_argument_allows` |
//! | Type variables that bound each other in a circle end the search for a bound. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/forks.rs::type_variables_that_bound_each_other_in_a_circle_are_below_no_class` |
//! | A common supertype is accepted for an `@OnlyInputTypes` parameter only when an argument has it. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/only_input.rs::a_common_supertype_is_accepted_only_when_an_argument_has_it` |
//! | Each fixation quality of K2 goes before the ones below it. | pure data structure or algorithm | REQ-2403 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/readiness.rs::each_quality_goes_before_the_ones_below_it` |
//! | Of two equally ready variables the one declared first goes first. | pure data structure or algorithm | REQ-2403 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/readiness.rs::the_variable_declared_first_goes_first_between_equals` |
//! | A nested call completes alone when each position of its result has the bound it needs. | pure data structure or algorithm | REQ-2409 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/completion/calculation.rs::a_position_says_which_bound_is_enough` |
//! | A fork is decided in every completion mode but the partial one. | pure data structure or algorithm | REQ-6054 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/completion/modes.rs::a_fork_is_decided_in_every_mode_but_the_partial_one` |
//! | A type parameter that violates two of its bounds is one violation. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/bounds_check.rs::a_parameter_that_violates_two_bounds_is_one_violation` |
//! | A bound or a type with an unknown part is no violation. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/bounds_check.rs::a_bound_or_a_type_with_an_unknown_part_is_no_violation` |
//! | No Java-only rule is reachable from the Kotlin policy. | port contract or isolated crate boundary | REQ-9766 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/boundary.rs::no_java_only_rule_is_reachable_from_the_kotlin_policy` |
//! | A captured type goes up to its upper bound and down to its lower bound or `Nothing`, with the null its own occurrence has. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/step.rs::a_captured_type_goes_down_to_its_lower_bound_or_to_nothing` |
//! | A captured argument of an invariant parameter becomes the narrowest `in`, `out` or star projection above it. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/step.rs::a_bare_invariant_argument_becomes_the_narrowest_projection_above` |
//! | No type but `Nothing` is below a class type whose invariant argument changes. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/step.rs::no_subtype_but_nothing_has_another_bare_invariant_argument` |
//! | A member class is approximated together with its enclosing type. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/step.rs::an_enclosing_type_is_approximated_with_its_member_class` |
//! | A capture inside its own bound is a star argument above and the widest or narrowest type below. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/recursion.rs::a_capture_inside_its_own_bound_is_a_star_argument` |
//! | Captures that bound each other leave no placeholder in the approximated type. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/recursion.rs::captures_of_one_type_that_bound_each_other_leave_no_placeholder` |
//! | Captures nested deeper than four are not unfolded. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/recursion.rs::captures_nested_deeper_than_four_are_not_unfolded` |
//! | A type deeper than the native stack is approximated. | property over generated input | REQ-9889 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/recursion.rs::structure_deeper_than_the_native_stack_is_approximated` |
//! | A part shared by many paths is approximated once, outside and inside a capture. | property over generated input | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/recursion.rs::a_shared_part_is_approximated_once_outside_and_inside_a_capture` |
//! | A captured solution from lower bounds goes to its supertype by position. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/solving.rs::a_lower_bound_solves_to_its_supertype_by_position` |
//! | A captured solution from upper bounds goes to its subtype. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/solving.rs::an_upper_bound_solves_a_contravariant_result_to_its_subtype` |
//! | An equality solves a variable to the captured type itself. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/solving.rs::an_equality_solves_to_the_captured_type_itself` |
//! | A captured type stays where its supertype breaks a bound the captured type satisfies. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/contradiction.rs::a_captured_type_stays_where_its_supertype_breaks_an_upper_bound` |
//! | A captured type stays where its approximation breaks a bound of a variable fixed earlier. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/contradiction.rs::a_bound_of_a_fixed_variable_is_checked_against_what_it_was_fixed_to` |
//! | A captured type stays where its supertype fits no branch of a pending fork. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/contradiction.rs::a_captured_type_stays_where_its_supertype_fits_no_branch_of_a_fork` |
//! | An anonymous object is exposed as its only supertype, following the variance of its position. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/declaration.rs::an_anonymous_argument_follows_the_variance_of_its_parameter` |
//! | An integer constant compares with each type that holds it, through the Kotlin and the Java `Comparable`. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/literal/reduction.rs::a_constant_compares_with_each_type_that_holds_it` |
//! | An integer constant bounds the open variable it is compared with and is no other open class, array or function type. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/literal/reduction.rs::a_constant_bounds_the_variable_it_is_compared_with` |
//! | An integer constant takes the type of the first upper bound that holds it, or its default. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/literal/approximation.rs::a_constant_takes_the_type_of_the_first_upper_bound_that_holds_it` |
//! | A null among the lower bounds makes the settled type of a constant nullable. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/literal/approximation.rs::a_null_among_the_lower_bounds_makes_the_settled_type_nullable` |
//! | A literal inside a type settles to its default in every place a type can have. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/literal/approximation.rs::a_literal_inside_a_type_settles_to_its_default_in_every_place` |
//! | A literal deeper than the native stack settles. | property over generated input | REQ-9889 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/literal/approximation.rs::a_literal_deeper_than_the_native_stack_settles` |
//! | A call with more fork points than the search can try is not rejected, by overload selection or by its full solve. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/solver_forks.rs::a_call_with_too_many_forks_to_try_is_not_rejected` |
//! | An intersection argument takes the smart-cast part before the declared one, and another part when the other arguments rule it out. | pure data structure or algorithm | REQ-6054 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/solver_forks.rs::an_intersection_takes_the_part_the_other_argument_goes_with` |
//! | A call fails for a declared bound when that is what rules every part of an intersection out. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/solver_forks.rs::a_declared_bound_that_rules_every_part_out_is_what_the_call_fails_for` |
//! | Deep and shared wrappers are visited without recursive self-type classification. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/self_type.rs::self_type_classification_walks_deep_and_shared_supertypes` |
//! | Deep and shared upper or lower wrappers preserve null acceptance. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/nullable_variable.rs::null_acceptance_walks_deep_and_shared_bounds` |

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::Db;
use vlie_type_model::Type;

mod bounds_check;
mod capture;
/// Whether a nested call completes on its own or with the enclosing call.
pub mod completion;
mod forks;
mod ground;
mod literal;
mod nullable;
mod only_input;
mod policy;
mod readiness;
mod reduction;
mod resolution;
mod self_type;

pub use policy::KotlinPolicy;
pub use self_type::is_self_typed_bound;

/// Approximate any captured types before a completed Kotlin
/// call's return type escapes into outer expressions.
pub fn approximate_exit_captures<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    capture::approximate_captures(db, view, ty, true)
}

/// Approximate anonymous object types in an externally visible inferred
/// declaration type.
pub fn approximate_declaration_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    capture::approximate_declaration(db, view, ty)
}
