// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked flow queries and flow diagnostic checks.
//!
//! This crate materializes the structural and attributed flow stages of a HIR
//! [`Body`](vlie_hir_queries::Body) as a basic-block [`Cfg`](vlie_cfg_model::cfg::Cfg) with read/write operations,
//! then runs definite assignment, possible assignment, liveness and reachability.
//! It also hosts the diagnostics query ([`flow_diagnostics`]). Smart casts are
//! computed in `vlie-inference-bodies` during attribution; this crate consumes those flow
//! decisions and adds the operations and exceptional paths for diagnostic
//! dataflow. See `project/specs/SPC-0620-control-flow-and-dataflow.md`.
//!
//! ## Layout
//!
//! - [`cfg()`](vlie_cfg_model::builder::cfg) — synthetic Java body graph materialization.
//! - [`solve`](vlie_cfg_model::dataflow::solve) / [`Analysis`](vlie_cfg_model::dataflow::Analysis) — the one forward/backward worklist solver
//!   every dataflow analysis runs on, over every block, dead code included.
//! - [`definite_assignment`](vlie_cfg_model::definite_assignment::definite_assignment), [`final_write_violations`](vlie_cfg_model::definite_assignment::final_write_violations), [`liveness`](vlie_cfg_model::liveness::liveness) —
//!   analyses over [`solve`](vlie_cfg_model::dataflow::solve); [`unreachable_code`](vlie_cfg_model::reachability::unreachable_code), [`never_run_exprs`](vlie_cfg_model::reachability::never_run_exprs) —
//!   graph walks.
//! - [`Dominators`](vlie_cfg_model::dominators::Dominators) / [`SsaForm`](vlie_cfg_model::ssa::SsaForm) — dominator tree, dominance frontiers, and
//!   SSA construction (φ placement + renaming) for sparse def-use analyses.
//! - [`flow_diagnostics`] / [`file_flow_diagnostics`] — the Salsa queries
//!   that report every flow diagnostic of a body and of a file.
//! - [`not_effectively_final_locals`] — the Salsa query for the locals of a
//!   Java body that something reassigns.
//! - [`single_write_analysis`], [`collection_mutation_analysis`],
//!   [`nullability_flow`] — shared Java and Kotlin Salsa queries for
//!   single-write locals and fields, collection mutations, and per-use
//!   nullability flow.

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
    declared_in, definite_assignment, definite_assignment_with_lambdas, definitely_assigned_before,
    final_write_violations, graphs_with_lambdas, not_effectively_final, unassigned_at_exit,
};
pub use vlie_cfg_model::dominators::{DominanceFrontiers, Dominators};
pub use vlie_cfg_model::liveness::{DeadStore, Liveness, LivenessResult, UnreadLocal, liveness};
pub use vlie_cfg_model::reachability::{
    UnreachableResult, never_run_exprs, reachable_blocks, unreachable_blocks, unreachable_code,
};
pub use vlie_cfg_model::ssa::{Phi, SsaBlock, SsaForm, SsaOp, SsaVar, reaching_definition};
