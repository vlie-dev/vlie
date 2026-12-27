// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Control-flow graph and dataflow analyses for Vlie.
//!
//! This crate lowers a typed HIR [`Body`](vlie_hir::Body) into a basic-block
//! control-flow graph ([`Cfg`]) and runs the dataflow analyses on it:
//! definite assignment, possible assignment, liveness, and reachability. It
//! also hosts the flow-analysis diagnostics query ([`flow_diagnostics`]).
//!
//! The CFG is independent of the type-inference smart-cast machinery: smart
//! casts live in `vlie-infer`'s `TypeRefinementMap`, while this crate provides
//! the diagnostic-oriented dataflow. See
//! `project/specs/SPC-0620-control-flow-and-dataflow.md`.
//!
//! ## Layout
//!
//! - [`cfg()`] — HIR → [`Cfg`] lowering.
//! - [`solve`] / [`Analysis`] — the one forward/backward worklist solver
//!   every dataflow analysis runs on, over every block, dead code included.
//! - [`definite_assignment`], [`final_write_violations`], [`liveness`] —
//!   analyses over [`solve`]; [`unreachable_code`] — a graph walk.
//! - [`Dominators`] / [`SsaForm`] — dominator tree, dominance frontiers, and
//!   SSA construction (φ placement + renaming) for sparse def-use analyses.
//! - [`flow_diagnostics`] / [`file_flow_diagnostics`] — the Salsa queries
//!   that report every flow diagnostic of a body and of a file.
//! - [`not_effectively_final_locals`] — the Salsa query for the locals of a
//!   Java body that something reassigns.

mod bitset;
mod builder;
mod cfg;
pub mod counters;
mod dataflow;
mod definite_assignment;
mod dominators;
mod dot;
mod effective_finality;
mod exhaustiveness;
mod field_init;
#[path = "flow_diagnostics.rs"]
mod flow;
pub(crate) mod flow_body;
mod liveness;
mod reachability;
mod ssa;
mod try_resources;
mod unused_locals;

pub use bitset::BitSet;
pub use builder::cfg;
pub use cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, NestedGraph, Terminator, Traversal};
pub use dataflow::{Analysis, AnalysisResults, Direction, solve};
pub use definite_assignment::{
    DefiniteAssignment, DefiniteAssignmentResult, FinalViolation, FinalWrite, UseBeforeAssignment,
    declared_in, definite_assignment, definite_assignment_with_lambdas, definitely_assigned_before,
    final_write_violations, graphs_with_lambdas, not_effectively_final, unassigned_at_exit,
};
pub use dominators::{DominanceFrontiers, Dominators};
pub use effective_finality::not_effectively_final_locals;
pub use exhaustiveness::expected_exhaustive_switches;
pub use flow::{file_flow_diagnostics, flow_diagnostics, set_memo_capacity};
pub use flow_body::FlowBody;
pub use liveness::{DeadStore, Liveness, LivenessResult, UnreadLocal, liveness};
pub use reachability::{UnreachableResult, reachable_blocks, unreachable_blocks, unreachable_code};
pub use ssa::{Phi, SsaBlock, SsaForm, SsaOp, SsaVar, reaching_definition};
