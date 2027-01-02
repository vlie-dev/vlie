// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Persistent control-flow facts, narrowing, aliases, graph edges, and
//! joins.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Whichever way a generated program of branches, loops, jumps, copies and `try`s runs, every published fact, implication and copy is true afterwards. | property over generated input | REQ-2251 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/soundness.rs::no_run_of_a_program_contradicts_the_facts_after_it` |
//! | A write ends the facts about the place and about what is read through it, and no others. | pure data structure or algorithm | REQ-2252 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/place_facts.rs::a_write_ends_the_facts_about_what_is_read_through_the_place` |
//! | A test of a supertype keeps the more specific declared type. | pure data structure or algorithm | REQ-2251 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/narrowed_types.rs::a_tested_supertype_keeps_the_declared_type` |
//! | A null-only type fact retains the declared member scope, including after a join. | pure data structure or algorithm | REQ-2251 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/narrowed_types.rs::a_null_type_test_preserves_the_declared_members` |
//! | An intersection of Kotlin types excludes null in every part if one part does, and is a platform type if nullness is unknown. | pure data structure or algorithm | REQ-2251 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/narrowed_types.rs::unrelated_kotlin_types_intersect_and_exclude_null_if_either_does` |
//! | A test of a type with an unresolved or unsolved argument is not dropped as redundant. | error path no source file can reach | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/narrowed_types.rs::a_test_of_a_partly_known_supertype_is_kept` |
//! | A join keeps what both branches prove, as the common supertype in Kotlin and word for word in Java. | pure data structure or algorithm | REQ-2254 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/joins.rs::kotlin_joins_what_different_facts_of_two_paths_prove` |
//! | A branch that ends the flow leaves the facts of the other branch. | pure data structure or algorithm | REQ-9302 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/joins.rs::a_branch_that_ends_the_flow_leaves_the_facts_of_the_other` |
//! | The value of a written variable keeps its facts and implications in its oldest copy. | pure data structure or algorithm | REQ-2252 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/copies.rs::a_written_source_leaves_its_facts_with_the_oldest_copy` |
//! | A join after a nested branch compares the copies with those before the outer branch. | pure data structure or algorithm | REQ-8383 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/copies.rs::nested_branches_keep_the_copies_made_before_the_outer_one` |
//! | The result of a safe call proves what held where its selector ran, and nothing known without it. | pure data structure or algorithm | REQ-2251 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/safe_calls.rs::a_chain_proves_every_receiver_of_its_links` |
//! | A `finally` knows only what holds after every normal and exceptional way into it. | pure data structure or algorithm | REQ-2256 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/try_regions.rs::a_finally_knows_what_holds_on_every_way_into_it` |
//! | A return goes through a `finally` only if both are reached, without the facts the `finally` overwrote. | pure data structure or algorithm | REQ-2256 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/try_regions.rs::a_return_passes_through_the_finally` |
//! | Restoring a checkpoint undoes every change of a rejected trial. | pure data structure or algorithm | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/checkpoints.rs::restoring_undoes_every_change_of_the_trial` |
//! | Restoring a checkpoint leaves the branches, loops and `try`s the trial entered. | pure data structure or algorithm | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/checkpoints.rs::restoring_leaves_the_regions_the_trial_entered` |
//! | A trial that published an expression exit cannot be restored. | error path no source file can reach | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/checkpoints.rs::no_exit_is_recorded_in_a_trial` |
//! | A loop is left with the facts common to its reachable breaks. | pure data structure or algorithm | REQ-2253 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/local_jumps.rs::a_loop_is_left_with_what_every_break_knows` |
//! | The condition of a `do`-`while` knows what the body and every `continue` prove. | pure data structure or algorithm | REQ-2253 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/local_jumps.rs::a_do_while_condition_knows_what_the_body_and_every_continue_do` |
//! | A jump out of lambdas takes place only if every one of them runs in place. | pure data structure or algorithm | REQ-2253 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/nonlocal_jumps.rs::a_break_out_of_lambdas_leaves_the_loop_only_if_all_run_in_place` |
//! | A jump runs every `finally` between it and its target, from the inside out. | pure data structure or algorithm | REQ-2256 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/jumps_through_try.rs::a_jump_runs_every_finally_from_the_inside_out` |
//! | A Java labeled block or `switch` is left at its end and by every `break`. | pure data structure or algorithm | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/blocks.rs::a_block_is_left_at_its_end_and_by_every_break` |
//! | An exhaustive Java switch has no dispatch bypass. | pure data structure or algorithm | REQ-9730 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/blocks.rs::an_exhaustive_switch_whose_arm_returns_has_no_bypass` |
//! | A switch that only yields joins the actual yield exits. | pure data structure or algorithm | REQ-9730 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/blocks.rs::an_exhaustive_switch_that_only_yields_joins_its_actual_exits` |
//! | A colon-form fallthrough reaches the next arm but cannot bypass its abrupt end. | pure data structure or algorithm | REQ-9730 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/blocks.rs::fallthrough_enters_the_next_group_without_bypassing_its_return` |
//! | The facts at the exit of an expression do not change with what is attributed later. | pure data structure or algorithm | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/graph.rs::an_exit_keeps_the_facts_it_had_whatever_follows` |
//! | A lambda run in place keeps the exit where it was created. | pure data structure or algorithm | REQ-7900 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/graph.rs::an_invoked_lambda_keeps_the_exit_it_was_created_at` |
//! | A lambda in dead code is analyzed as live, and the code after its call stays dead. | pure data structure or algorithm | REQ-2256 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/graph.rs::an_invocation_in_dead_code_is_still_dead` |
//! | In straight-line code two places are known as equal exactly if they hold the same value. | property over generated input | REQ-2252 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/histories.rs::straight_line_code_knows_exactly_the_places_with_equal_values` |
//! | After any history of writes, copies, closure writes and joins, two places share a representative only if they are equal on every path. | property over generated input | REQ-2252 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/histories.rs::a_place_shares_its_representative_only_with_equal_values_on_every_path` |
//! | A representative is never read through a copy. | property over generated input | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/histories.rs::no_representative_is_read_through_a_copy` |
//! | Facts and implications of a replaced value go to its oldest surviving copy. | pure data structure or algorithm | REQ-2252 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/writes.rs::facts_and_implications_follow_the_oldest_surviving_copy` |
//! | A property value survives a write of each receiver it was read through. | pure data structure or algorithm | REQ-2252 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/writes.rs::a_property_outlives_each_receiver_it_was_read_through` |
//! | A copy that a closure can write stays known as a detached one until its next write. | pure data structure or algorithm | REQ-2257 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/writes.rs::a_closure_write_detaches_a_copy_that_stays_known_as_one` |
//! | Copies of different values on two paths give no equality at the join. | pure data structure or algorithm | REQ-2252 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/joins.rs::a_fact_about_a_copy_says_nothing_of_another_copy_after_a_join_of_different_values` |
//! | A write on an inner path counts at each outer join. | pure data structure or algorithm | REQ-2252 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/joins.rs::a_write_on_an_inner_path_counts_at_the_outer_join` |
//! | A value has one name for each of its copies, however many there are. | pure data structure or algorithm | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/names.rs::a_value_has_as_many_names_as_it_has_copies` |
//! | A type variable excludes null exactly if one of its declared bounds does. | pure data structure or algorithm | REQ-2251 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/facts/nullability.rs::a_type_variable_excludes_null_when_one_of_its_bounds_does` |
//! | A proof over unknown or cyclic bounds ends and claims nothing. | error path no source file can reach | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/facts/nullability.rs::a_type_variable_proves_nothing_by_unknown_or_cyclic_bounds` |
//! | A proof of non-nullness stops after 256 types and claims nothing. | pure data structure or algorithm | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/facts/nullability.rs::a_proof_that_needs_too_many_types_claims_nothing` |
//! | An unresolved or unsolved type proves nothing about null. | error path no source file can reach | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/facts/nullability.rs::an_unresolved_or_unsolved_type_proves_nothing` |
//! | `Nothing?` and each nullable intersection with it have null as their only value. | pure data structure or algorithm | REQ-2251 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/facts/null_types.rs::nullable_nothing_and_what_meets_it_have_only_null` |
//! | A joined type is a supertype of what each path proves, and excludes null exactly if both paths do. | property over generated input | REQ-2255 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/join.rs::a_joined_type_is_a_supertype_of_what_each_path_proves` |
//! | A path on which the value is null makes the type of the other path nullable. | pure data structure or algorithm | REQ-2255 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/join.rs::a_null_path_makes_the_type_of_the_other_path_nullable` |
//! | An intersection of tests is platform-typed unless a test excludes null or all accept it. | pure data structure or algorithm | REQ-2255 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/join.rs::an_intersection_keeps_the_nullability_that_all_its_tests_allow` |
//! | Java keeps only the facts that both paths have. | pure data structure or algorithm | REQ-2251 | `tests/crates/vlie-inference-flow-facts-tests/tests/it/join.rs::java_keeps_only_the_facts_of_both_paths` |
//! | An unresolved or unsolved type gives no common supertype. | error path no source file can reach | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/join.rs::an_unresolved_or_unsolved_type_proves_no_common_supertype` |
//! | Places of every kind are in a total order, with a place equal to itself alone. | pure data structure or algorithm | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/ordering.rs::places_compare_by_path_or_none_then_kind_then_root_then_names` |
//! | Declaration origins compare by kind and then field by field. | pure data structure or algorithm | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/ordering.rs::origins_compare_by_kind_then_field_by_field` |
//! | The order of places doesn't depend on what was interned first. | pure data structure or algorithm | — | `tests/crates/vlie-inference-flow-facts-tests/tests/it/ordering.rs::sorting_gives_one_order_whatever_was_interned_first` |

/// Pure fact predicates.
pub mod facts;
/// Join helpers.
pub mod join;

mod aliases;
mod flow_state;
mod graph;
mod inference_flow;
mod loop_refinement_edges;
mod narrowed_types;
mod ordering;
mod try_edges;
mod value_implications;

pub use vlie_hir_queries::{LoopJump, NarrowTarget, Narrowing};

pub use facts::{
    NarrowingVec, bool_literal, excludes_null, is_null_only_type, place_read, resolve_local,
};
pub use graph::FlowNodeId;
pub use inference_flow::{InferenceFlow, RefinementCheckpoint};
pub use join::checker_for;
pub use ordering::cmp_narrow_target;
pub use value_implications::VariableImplications;
