// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared constraint solving sessions, bounds, forks, substitution, and
//! constraint reduction.
//!
//! Specified by
//! `project/specs/SPC-0570-constraint-inference-engine.md`. The
//! structure follows the two reference implementations rather than the prose of
//! either language spec, because both compilers encode scheduling decisions
//! that the prose does not:
//!
//! - **javac** (`com/sun/tools/javac/comp/Infer.java`) drains a queue of typed
//!   `IncorporationAction`s driven by an `UndetVarListener`, memoizing repeated
//!   cross-checks, and chooses the next variable to solve with a Tarjan-SCC
//!   graph over `BOUND`/`STUCK` dependency edges under escalating step sets.
//! - **Kotlin K2** (`resolve/calls/inference/`) splits incorporation into a
//!   direct and a nested case, tracks `derivedFrom` provenance per constraint,
//!   and chooses the next variable by maximum `TypeVariableFixationReadiness`.
//!
//! This module owns what is genuinely common — variables, bounds with
//! provenance, the incorporation queue, and the solve loop — and delegates
//! reduction, scheduling, resolution and approximation to an
//! [`InferencePolicy`].
//!
//! Generic calls enter the shared solver through [`InferenceSession::solve`].
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every function of the session reads `α`, `α?` and another session's variable apart where the language says so. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/variables.rs::a_nullable_occurrence_is_its_variable_only_where_the_language_says_so` |
//! | A body session restored to a checkpoint forgets the variables and bounds appended after it, and takes the same ones again. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/pending.rs::a_restored_session_forgets_what_was_appended_and_takes_it_again` |
//! | The first constraint that reduces to false is the one the session fails for. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/constraints.rs::the_first_constraint_that_fails_is_what_the_session_fails_for` |
//! | Two bounds of a variable imply the constraint JLS 18.3.1 gives for their kinds, and two on one side imply none. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/incorporation.rs::two_bounds_of_a_variable_relate_their_types` |
//! | The closure of a bound set is the same in whatever order the bounds arrive. | property over generated input | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/incorporation.rs::bounds_imply_the_same_closure_in_any_order` |
//! | A constraint derived from a declared bound keeps that attribution, and one between two variables is the call's. | pure data structure or algorithm | REQ-5849 | `tests/crates/vlie-inference-constraints-tests/tests/it/session/incorporation.rs::an_implied_constraint_carries_what_its_bounds_come_from` |
//! | Every variable a compound bound names is substituted at once, in one constraint. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/equalities.rs::every_known_variable_of_a_bound_is_substituted_at_once` |
//! | A proper bound of a capture variable implies what JLS 18.3.2 says for its wildcard, or fails the capture. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/captures.rs::a_bound_a_wildcard_allows_constrains_what_it_captures` |
//! | A queue that does not settle within its step limit leaves the session unsettled, without a contradiction or a solution. | error path no source file can reach | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/limits.rs::a_queue_that_does_not_settle_within_the_limit_leaves_the_session_unsettled` |
//! | The reductions of a chain of nested generic calls grow polynomially with its depth. | property over generated input | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/limits.rs::nested_calls_take_polynomially_many_reductions` |
//! | A cancelled revision unwinds incorporation and the solve loop. | concurrency or cancellation | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/cancellation.rs::a_cancelled_revision_unwinds_incorporation` |
//! | A policy that answers only the required questions retries nothing, checks nothing and needs no unchecked conversion. | port contract or isolated crate boundary | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/policy_defaults.rs::a_solve_retries_checks_and_incorporates_nothing_of_its_own` |
//! | Each completion mode fixes, leaves open or pins to the error type what the source of a variable's bounds allows. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/modes.rs::a_mode_decides_a_variable_by_what_its_bounds_come_from` |
//! | A partial solve leaves every variable the call's return type reaches to the enclosing call. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/modes.rs::a_partial_solve_leaves_what_the_return_type_reaches` |
//! | A partial solve does not fix a variable a pending fork point constrains. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/modes.rs::a_partial_solve_leaves_what_a_fork_point_constrains` |
//! | A variable is tried with equalities, then lower bounds, then all bounds, and no wider set than the first that applies. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/solving.rs::a_variable_is_tried_with_wider_step_sets_until_one_applies` |
//! | The constraints of a lambda wait until its inputs are fixed and read what they are fixed to. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/stuck.rs::constraints_wait_until_every_open_input_is_fixed_and_read_what_it_is` |
//! | A fork point a released lambda constraint adds is resolved before the next variable is fixed. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/stuck.rs::a_fork_point_a_released_constraint_adds_comes_before_the_next_variable` |
//! | A fixed variable is replaced in every bound that names it, and the bound says whether the call informed it. | pure data structure or algorithm | REQ-5849 | `tests/crates/vlie-inference-constraints-tests/tests/it/session/fixation.rs::a_rewritten_declared_bound_says_whether_the_call_informed_it` |
//! | An instantiation the bound set contradicts is retried as a fresh type variable, and the first failure is reported when the retry fails too. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/cycles.rs::a_contradicted_instantiation_is_retried_as_the_fresh_type_variable` |
//! | A cycle of variables is fixed at once or not at all. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/cycles.rs::a_member_of_a_cycle_keeps_to_its_bounds_outside_it` |
//! | Minimizing a nested call drops each variable no root reaches, with every bound, lambda and fork point that names it. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/session/minimize.rs::a_variable_no_root_reaches_is_dropped_from_the_nested_ones` |
//! | A fork point takes its first branch that holds with the rest of the system, and keeps no bound of the others. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/forks/resolution.rs::a_fork_takes_its_first_branch_that_holds_with_everything_else` |
//! | A system without a branch that holds fails for a declared bound only when every branch does. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/forks/attribution.rs::the_calls_own_failure_is_reported_before_a_declared_bounds` |
//! | A fork search that stops at its budget contradicts nothing and decides nothing. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-tests/tests/it/forks/budget.rs::a_fork_is_contradicted_only_when_every_branch_was_tried` |
//! | Fork points that no chain of bounds connects are searched apart, each group with its own budget. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-constraints-tests/tests/it/forks/budget.rs::independent_forks_have_a_budget_each` |
//! | A probe of fork points commits no branch. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/forks/probing.rs::a_probe_decides_nothing` |
//! | A type names something unresolved wherever it stands in the type, and a Kotlin built-in without a class file is none. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/unresolved.rs::a_class_without_a_declaration_is_found_wherever_a_type_holds_it` |
//! | Bounds on two sides of a variable imply the relation of their types, whichever came first (JLS 18.3.1). | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/bounds.rs::bounds_on_two_sides_imply_the_relation_of_their_types` |
//! | Two bounds on one side of a variable imply no constraint. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/bounds.rs::bounds_on_one_side_imply_nothing` |
//! | An equality, and a lower bound where the wildcard has none, contradict a capture variable (JLS 18.3.2). | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-tests/tests/it/bounds.rs::no_type_equals_a_capture` |
//! | The null type is below every capture variable. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-tests/tests/it/bounds.rs::the_null_type_is_below_every_capture` |
//! | An upper bound of a capture variable is compared with the declared bound or the wildcard's, and contradicts nothing where neither alone decides or the declared bound is unknown. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-tests/tests/it/bounds.rs::an_upper_bound_of_a_capture_is_above_the_bound_that_decides_it` |
//! | The nullability of an occurrence and of what replaces it decide the nullability of the result. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/substitution.rs::an_occurrence_decides_the_nullability_of_what_replaces_it` |
//! | A platform occurrence keeps the warning enhancement of what replaces it. | pure data structure or algorithm | REQ-7460 | `tests/crates/vlie-inference-constraints-tests/tests/it/substitution.rs::a_platform_occurrence_keeps_the_warning_enhancement_of_what_replaces_it` |
//! | A variable is found and replaced at every position of a compound type. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/substitution.rs::a_variable_is_found_and_replaced_at_every_position` |
//! | Solutions that lead back into each other end the substitution. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/substitution.rs::solutions_that_lead_back_into_each_other_end` |
//! | A type nested deeper than a thread's stack is rewritten without recursion. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/substitution.rs::a_type_nested_deeper_than_a_stack_is_rewritten` |
//! | A class reduces against another through its supertype of that class. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/class_types.rs::a_subclass_reduces_by_its_supertype_of_the_other_class` |
//! | A class whose supertypes name a mapped class reaches it under its Java and its Kotlin name. | pure data structure or algorithm | REQ-2157 | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/class_types.rs::a_subclass_reaches_a_mapped_class_under_either_name` |
//! | The two names of a mapped class relate their type arguments position by position. | pure data structure or algorithm | REQ-2153 | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/class_types.rs::the_two_names_of_a_mapped_class_relate_their_arguments` |
//! | A bare argument takes the declared variance of its parameter under subtyping alone. | pure data structure or algorithm | REQ-9309 | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/containment.rs::a_bare_argument_takes_its_declared_variance_under_subtyping_in_kotlin` |
//! | A type variable reduces by its declared bound that reaches the other class. | pure data structure or algorithm | REQ-2439 | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/type_variables.rs::a_type_variable_reduces_by_the_bound_that_reaches_the_class` |
//! | An unbounded type variable has only the top class above it. | pure data structure or algorithm | REQ-2439 | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/type_variables.rs::an_unbounded_type_variable_has_only_the_top_class_above_it` |
//! | A type variable none of whose bounds is a parameterization of the other class is decided by the classes alone. | pure data structure or algorithm | REQ-2440 | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/type_variables.rs::a_bound_of_another_class_decides_by_its_name_alone` |
//! | A type variable whose bounds aren't known contradicts nothing. | error path no source file can reach | REQ-2440 | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/type_variables.rs::a_type_variable_whose_bounds_are_not_known_contradicts_nothing` |
//! | Type variables that bound each other end the walk over their bounds. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/type_variables.rs::type_variables_that_bound_each_other_reach_the_top_class_alone` |
//! | A star bound is read to a fixed depth, beyond which it says nothing. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/star_bound_arguments.rs::a_bound_is_read_thirty_two_levels_deep` |
//! | Stars that bound each other stand for any type. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/star_bounds.rs::stars_that_bound_each_other_stand_for_any_type` |
//! | A capture is a subtype of itself and of each capture its upper bound reaches. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/captures.rs::a_capture_is_below_itself_and_each_capture_above_it` |
//! | A wildcard's capture is bounded by the declared bound and the wildcard's own together. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/resolution.rs::a_wildcard_captures_below_the_declared_bound_and_its_own` |
//! | An invariant argument of a star bound that names a projected parameter can only be read. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/star_bound_arguments.rs::an_invariant_argument_that_names_a_projected_parameter_is_read_only` |
//! | An input of a star bound that names a projected parameter takes only what every argument allows. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/constraints/star_bound_arguments.rs::an_input_that_names_a_projected_parameter_takes_what_every_argument_allows` |
//! | `Nothing` at a platform occurrence is the null type, a subtype of every type. | pure data structure or algorithm | — | `tests/crates/vlie-inference-constraints-tests/tests/it/substitution.rs::nothing_at_a_platform_occurrence_is_a_subtype_of_every_type` |
//! | A contradicted constraint of a capture variable's own bounds fails the capture. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-tests/tests/it/bounds.rs::an_upper_bound_of_a_capture_is_above_the_bound_that_decides_it` |
//! | Incompatible upper bounds of a capture report capture failure in either order. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-tests/tests/it/session/captures.rs::a_capture_owned_glb_rejection_is_a_capture_failure_in_either_order` |
//! | Capture implications run again when a wildcard bound is fixed, regardless of arrival order. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-tests/tests/it/session/captures.rs::a_wildcard_fixed_to_object_uses_its_declared_capture_bound` |
//! | A declared capture bound remains dependent on variables reached through an earlier fixation. | pure data structure or algorithm | REQ-9765 | `tests/crates/vlie-inference-constraints-tests/tests/it/session/captures.rs::a_declared_capture_bound_follows_chained_fixations` |

/// Bounds.
pub mod bounds;
/// Constraints.
pub mod constraints;
/// Fork points.
pub mod forks;

mod completion;
mod fixation;
mod incorporation;
mod policy;
mod session;
mod solving;
mod substitution;
mod unresolved;

pub use bounds::{Bound, BoundKind, BoundSource, VarBounds};
pub use completion::{CompletionMode, KotlinCompletionMode};
pub use forks::{ForkPoint, Reduced};
pub use policy::{InferencePolicy, Resolution, StepSet};
pub use session::{CaptureOf, InferVar, InferenceSession, PendingCheckpoint};
pub use unresolved::contains_unresolved_type;

use vlie_type_model::Type;

/// How a constraint relates its two sides, before reduction.
///
/// Mirrors javac's constraint formulas (§18.2) and K2's `ConstraintKind`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Rel {
    /// `S <: T` (JLS §18.2.3 strict subtyping, no unchecked conversion).
    Subtype,
    /// `S <: T` permitting unchecked conversion (javac's `IS_SUBTYPE` /
    /// `isSubtypeUnchecked` during incorporation). Treated identically to
    /// `Subtype` by Kotlin.
    SubtypeUnchecked,
    /// `S = T` (JLS §18.2.4 type equality, no unchecked conversion).
    Equal,
    /// `S → T`: `S` is compatible with `T` in a loose invocation context
    /// (§18.2.2) — subtyping, boxing, unboxing, and raw-type unchecked
    /// conversion. The formula an argument forms with its parameter, and a
    /// return type with its target. Reduction rewrites it into `Subtype` or
    /// `Equal` before any bound is recorded, so it never appears on a bound.
    Compatible,
}

/// A not-yet-reduced constraint formula.
#[derive(Copy, Clone, Debug)]
pub struct Constraint<'db> {
    pub lhs: Type<'db>,
    pub rhs: Type<'db>,
    pub rel: Rel,
    pub source: BoundSource,
}
