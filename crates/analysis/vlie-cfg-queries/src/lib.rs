// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked flow queries and flow diagnostic checks.
//!
//! This crate materializes the structural and attributed flow stages of a HIR
//! [`Body`](vlie_hir_queries::Body) as a basic-block [`Cfg`] with read/write operations,
//! then runs definite assignment, possible assignment, liveness and reachability.
//! It also hosts the diagnostics query ([`flow_diagnostics`]). Smart casts are
//! computed in `vlie-inference-bodies` during attribution; this crate consumes those flow
//! decisions and adds the operations and exceptional paths for diagnostic
//! dataflow. See `project/specs/SPC-0620-control-flow-and-dataflow.md`.
//!
//! ## Layout
//!
//! - [`cfg()`](vlie_cfg_model::builder::cfg) — synthetic Java body graph materialization.
//! - [`solve`] / [`Analysis`] — the one forward/backward worklist solver
//!   every dataflow analysis runs on, over every block, dead code included.
//! - [`definite_assignment`], [`final_write_violations`], [`liveness`] —
//!   analyses over [`solve`]; [`unreachable_code`], [`never_run_exprs`] —
//!   graph walks.
//! - [`Dominators`] / [`SsaForm`] — dominator tree, dominance frontiers, and
//!   SSA construction (φ placement + renaming) for sparse def-use analyses.
//! - [`flow_diagnostics`] / [`file_flow_diagnostics`] — the Salsa queries
//!   that report every flow diagnostic of a body and of a file.
//! - [`not_effectively_final_locals`] — the Salsa query for the locals of a
//!   Java body that something reassigns.
//! - [`single_write_analysis`], [`collection_mutation_analysis`],
//!   [`nullability_flow`] — shared Java and Kotlin Salsa queries for
//!   single-write locals and fields, collection mutations, and per-use
//!   nullability flow.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | `file_flow_diagnostics` reuses memoized `flow_diagnostics` for unchanged functions after sibling edits. | incremental recomputation | REQ-8538 | `tests/crates/vlie-cfg-tests/tests/it/flow_queries_and_memo.rs::file_flow_diagnostics_reuses_memoized_flow_diagnostics_for_unchanged_functions` |
//! | Materialized `body_flow_graph` matches a fresh database after type-changing edits. | incremental recomputation | REQ-2700, REQ-8538 | `tests/crates/vlie-cfg-tests/tests/it/flow_body_queries.rs::materialized_flow_matches_fresh_database_after_type_edit` |
//! | `set_memo_capacity` preserves flow query results across LRU budgets and flushes. | incremental recomputation | — | `tests/crates/vlie-cfg-tests/tests/it/flow_queries_and_memo.rs::set_memo_capacity_preserves_query_results_across_all_budget_variants` |
//! | `not_effectively_final_locals` tracks direct reassignments across branches and single initializations. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/effective_finality.rs::java_finals_single_init_branches_and_direct_reassignment` |
//! | `not_effectively_final_locals` tracks parameter writes and assignments from lambdas and inner classes. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/effective_finality.rs::java_parameters_lambdas_and_inner_classes` |
//! | Java pattern switch coverage stops at the default work budget and stays exhausted on reuse. | property over generated input | — | `tests/crates/vlie-cfg-tests/tests/it/exhaustiveness_java.rs::coverage_budget_default_direct_exhaustion_and_reuse` |
//! | Java pattern switch coverage rejects empty, zero-column, error, and malformed matrix shapes. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/exhaustiveness_java.rs::covers_matrix_empty_zero_column_error_and_malformed_shapes` |
//! | Kotlin `when` exhaustiveness tracks sealed classes, interfaces, objects, and negated type tests. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/exhaustiveness_kotlin.rs::sealed_class_and_interface_direct_objects_nested_and_negated_type_tests` |
//! | Java blank `final` field analysis enforces definite assignment across constructor delegations and cycles. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/field_init_and_initializers.rs::constructor_delegation_valid_duplicate_unassigned_and_cyclic` |
//! | Java initializer analysis reports non-completing static initializers and unreachable following members. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/field_init_and_initializers.rs::non_completing_static_initializer_and_following_members` |
//! | Non-effectively-final Java try-with-resources variables report `J21010`. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/try_resources_and_unused_locals.rs::non_effectively_final_local_and_param_try_resources_report_j21010` |
//! | Explicit `close()` on a Java try-with-resources variable is gated by configuration and reports `J32003` when enabled. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-cfg-tests/tests/it/try_resources_and_unused_locals.rs::explicit_close_of_try_resource_is_off_by_default_and_checks_rules_when_on` |
//! | Java dead-store liveness detects overwritten locals across branches, compound assignments, and increments. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/try_resources_and_unused_locals.rs::java_dead_store_overwrites_branches_compound_and_increments` |
//! | Kotlin uninitialized `val` and `var` reads report binding names and spans. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/kotlin_flow_diagnostics.rs::uninitialized_val_and_var_reads_report_binding_names_and_spans` |
//! | Kotlin jump validation enforces non-local `break` and `continue` across inline, `noinline`, and `crossinline` lambdas. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/kotlin_jumps_diagnostics.rs::break_and_continue_across_non_inline_noinline_crossinline_and_standalone_lambdas` |
//! | Collection mutation analysis detects Kotlin factory, operator, scope-function, and inner-object mutations. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/collection_mutation_edge_cases.rs::kotlin_factories_operators_scope_functions_and_inner_objects` |
//! | Nullability flow keeps Elvis fallbacks and nullable type-check targets sound. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/nullability_flow_edge_cases.rs::kotlin_elvis_with_null_fallback_and_nullable_typealias_type_check_stay_sound` |
//! | Single-write analysis disqualifies Kotlin locals reassigned inside anonymous objects or local classes. | pure data structure or algorithm | — | `tests/crates/vlie-cfg-tests/tests/it/single_write_edge_cases.rs::kotlin_local_written_inside_anonymous_object_or_local_class_is_disqualified` |

mod collection_mutation;
mod effective_finality;
/// Switch coverage analysis.
pub mod exhaustiveness;
mod field_init;
#[path = "flow_diagnostics.rs"]
mod flow;
/// Materialization of typed body control flow.
pub mod flow_body;
mod initializers;
mod kotlin_flow;
mod kotlin_jumps;
#[path = "nullability_flow.rs"]
mod nullability;
mod single_write;
mod try_resources;
mod unused_locals;

pub use collection_mutation::{
    CollectionKind, CollectionMutationResult, collection_mutation_analysis,
};
pub use effective_finality::not_effectively_final_locals;
pub use flow::{file_flow_diagnostics, flow_diagnostics, set_memo_capacity};
pub use flow_body::{FlowBody, body_cfg, body_flow_graph};
pub use nullability::{FlowNullability, NullabilityFlowResult, nullability_flow};
pub use single_write::{SingleWriteResult, single_write_analysis};
pub use vlie_cfg_model::bitset::BitSet;
pub use vlie_cfg_model::builder::cfg;
pub use vlie_cfg_model::cfg::{
    BasicBlock, BasicBlockId, Cfg, CfgOp, NestedGraph, SwitchCoverage, Terminator, Traversal,
};
pub use vlie_cfg_model::counters;
pub use vlie_cfg_model::dataflow::{Analysis, AnalysisResults, Direction, solve};
pub use vlie_cfg_model::definite_assignment::{
    DefiniteAssignment, DefiniteAssignmentResult, FinalViolation, FinalWrite, UseBeforeAssignment,
    declared_in_all, definite_assignment, definite_assignment_with_lambdas, final_write_violations,
    graphs_with_lambdas, not_effectively_final, unassigned_at_normal_completion,
};
pub use vlie_cfg_model::dominators::{DominanceFrontiers, Dominators};
pub use vlie_cfg_model::liveness::{DeadStore, Liveness, LivenessResult, UnreadLocal, liveness};
pub use vlie_cfg_model::reachability::{
    UnreachableResult, never_run_exprs, reachable_blocks, unreachable_blocks, unreachable_code,
};
pub use vlie_cfg_model::ssa::{Phi, SsaBlock, SsaForm, SsaOp, SsaVar, reaching_definition};
