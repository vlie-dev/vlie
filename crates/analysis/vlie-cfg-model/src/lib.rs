// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Control-flow graph representation, builder, and dataflow algorithms.
//!
//! This crate owns the basic-block [`Cfg`] representation, Java and Kotlin CFG
//! materialization ([`cfg()`], [`builder::cfg_with_flow`],
//! [`builder::kotlin_cfg`]), the generic forward/backward worklist solver
//! ([`solve`] / [`Analysis`]), dominator trees and SSA construction
//! ([`Dominators`], [`SsaForm`]), definite assignment
//! ([`definite_assignment()`]), liveness ([`liveness()`]), reachability
//! ([`unreachable_code`]), and DOT graph formatting.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Persistent bit-set operations preserve canonical equality, structural sharing, and logarithmic work across differing subtrees. | a pure data structure or algorithm | REQ-8530 | `tests/it/bitset.rs::multi_level_combine_tracks_left_right_and_fresh_subtree_sharing` |
//! | Combining cloned bit sets visits only the paths where they differ and stays logarithmic as width grows. | a pure data structure or algorithm | REQ-8530 | `tests/it/persistent_bitset.rs::combining_sets_cloned_from_one_another_visits_only_where_they_differ` |
//! | Out-of-range bit-set queries and mutations are total no-ops that keep existing sharing intact. | an error path that no source file can reach | REQ-2726 | `tests/it/bitset.rs::out_of_range_queries_and_mutations_are_total_noops_preserving_sharing` |
//! | CFG traversals, normal exits, and dead-edge exclusion preserve reachability and stack safety on deep chains. | a pure data structure or algorithm | REQ-8580 | `tests/it/cfg.rs::deep_linear_chain_traversals_are_stack_safe` |
//! | Plain-text and Graphviz DOT rendering deterministically format every operation, terminator, exception, and dead edge. | a pure data structure or algorithm | — | `tests/it/dot.rs::display_and_to_dot_render_dead_successor_as_text_line_and_dashed_dot_edge` |
//! | Work counters track built graphs, basic blocks, solver visits, and flushed bit-set work. | a pure data structure or algorithm | — | `tests/counters.rs::counters_record_cfg_builds_dataflow_visits_and_flushed_bitset_work` |
//! | Forward and backward worklist solves converge on loops and dead edges and stop at the 10,000-round cap for non-monotone lattices. | a pure data structure or algorithm | REQ-2724 | `tests/it/dataflow_solver.rs::non_monotone_analysis_stops_at_the_round_cap` |
//! | Dominator and dominance-frontier computation handles diamonds, irreducible loops, and corrupted predecessor tables without panicking. | a pure data structure or algorithm | REQ-2724, REQ-2726 | `tests/it/dominance_algorithms.rs::malformed_synthetic_cfg_does_not_panic_or_hang` |
//! | SSA construction places iterated dominance-frontier phis and renames deep dominator trees iteratively without call recursion. | a pure data structure or algorithm | REQ-2725 | `tests/it/ssa.rs::deep_dominator_chain_renames_on_default_thread_stack_without_overflow` |
//! | Reachability and never-run analysis merge duplicated finally copies and exclude vacuous branches and unreachable lambdas. | a pure data structure or algorithm | REQ-7551 | `tests/it/reachability.rs::never_run_exprs_excludes_blocks_behind_vacuous_edges` |
//! | Precomputed callback definite-assignment summaries match direct seeded solves across all incoming seeds and non-local exits. | a pure data structure or algorithm | REQ-2726 | `tests/it/callback_assignment.rs::callback_summary_matches_direct_seeded_solve_for_all_seeds` |
//! | Definite assignment, finality, effective finality, and normal-completion queries enforce JLS 16 and Kotlin callback rules. | a pure data structure or algorithm | REQ-2735 | `tests/it/definite_assignment.rs::final_write_violations_classifies_all_four_variants_and_clean_blank_final` |
//! | Backward liveness preserves handler-observed writes, merges duplicated finally copies, and accounts for lambda captures. | a pure data structure or algorithm | REQ-8583 | `tests/it/liveness.rs::duplicated_finally_copies_report_dead_store_only_when_every_reachable_copy_is_unread` |
//! | Pattern binding collection walks deeply nested destructuring patterns iteratively in source order through the public builder API. | property over generated input | REQ-9889 | `tests/it/pattern_bindings.rs::deeply_nested_destructure_pattern_collects_bindings_in_source_order_without_stack_overflow` |
//! | Builder materializes bodyless methods, parameters, switch coverage, and Kotlin uncompleted finally cuts accurately. | a pure data structure or algorithm | REQ-8580 | `tests/it/builder_control.rs::kotlin_cut_uncompleted_finally_disconnects_normal_finally_from_continuation` |
//! | Constant Java loops fold without dead successors. | a pure data structure or algorithm | REQ-2701 | `tests/it/builder_branch.rs::java_constant_loops_fold_without_dead_successors` |
//! | Constant `if (true)` and `if (false)` keep both branches reachable via vacuous edges. | a pure data structure or algorithm | REQ-2702 | `tests/it/builder_branch.rs::constant_if_true_and_if_false_keep_both_branches_reachable_via_vacuous_edge` |
//! | Labeled `break` and `continue` target enclosing loops and labeled blocks. | a pure data structure or algorithm | REQ-2703, REQ-2704 | `tests/it/builder_branch.rs::labeled_break_and_continue_target_outer_loop_and_labeled_blocks` |
//! | Abrupt exits route through crossed `finally` clauses innermost-first. | a pure data structure or algorithm | REQ-8581, REQ-9306 | `tests/it/builder_exception.rs::nested_try_finally_runs_finally_clauses_innermost_first_on_abrupt_exit` |
//! | Malformed catch clauses without a declared type wire into the exception handler uniformly. | a pure data structure or algorithm | REQ-8589 | `tests/it/builder_exception.rs::malformed_catch_clause_without_type_wires_identically` |
//! | Call lowering evaluates outer receiver, value callee, arguments, and call in source order. | a pure data structure or algorithm | REQ-8581 | `tests/it/builder_expr.rs::call_evaluates_outer_receiver_value_callee_read_args_then_call` |
//! | Typed non-returning expressions emit throw edges and Kotlin dead successors. | a pure data structure or algorithm | REQ-8581 | `tests/it/builder_expr.rs::typed_value_exception_emits_throw_and_kotlin_dead_successor` |
//! | Parameter defaults branch to omitted-argument evaluation and join the supplied path. | a pure data structure or algorithm | — | `tests/it/builder_tasks.rs::param_default_branches_to_omitted_evaluation_and_joins_supplied_path` |
//! | Optional in-place callbacks add bypass edges and complete even when their body diverges. | a pure data structure or algorithm | — | `tests/it/builder_tasks.rs::in_place_optional_lambda_adds_bypass_edge_and_completes_even_when_diverging` |
//! | Non-local returns from inline lambdas run crossed caller `finally` clauses before exiting. | a pure data structure or algorithm | REQ-9306 | `tests/it/builder_tasks.rs::nonlocal_return_crossing_caller_try_finally_runs_finally_before_returning` |
//! | Deep HIR nesting above `MAX_DEPTH` lowers iteratively on the default thread stack. | property over generated input | REQ-9889 | `tests/it/builder_tasks.rs::deeply_nested_hir_above_max_depth_lowers_on_default_thread_stack` |

pub mod bitset;
pub mod builder;
pub mod cfg;
pub mod counters;
pub mod dataflow;
pub mod definite_assignment;
pub mod dominators;
pub mod dot;
pub mod liveness;
pub mod reachability;
pub mod ssa;

pub use bitset::BitSet;
pub use builder::cfg;
pub use cfg::{
    BasicBlock, BasicBlockId, Cfg, CfgOp, NestedGraph, SwitchCoverage, Terminator, Traversal,
};
pub use dataflow::{Analysis, AnalysisResults, Direction, solve};
pub use definite_assignment::{
    DefiniteAssignment, DefiniteAssignmentResult, FinalViolation, FinalWrite, UseBeforeAssignment,
    declared_in_all, definite_assignment, definite_assignment_with_lambdas, final_write_violations,
    graphs_with_lambdas, not_effectively_final, unassigned_at_normal_completion,
};
pub use dominators::{DominanceFrontiers, Dominators};
pub use liveness::{DeadStore, Liveness, LivenessResult, UnreadLocal, liveness};
pub use reachability::{
    UnreachableResult, never_run_exprs, reachable_blocks, unreachable_blocks, unreachable_code,
};
pub use ssa::{Phi, SsaBlock, SsaForm, SsaOp, SsaVar, reaching_definition};
