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

#[cfg(test)]
use vlie_test_support as _;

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
    declared_in, definite_assignment, definite_assignment_with_lambdas, definitely_assigned_before,
    final_write_violations, graphs_with_lambdas, not_effectively_final, unassigned_at_exit,
};
pub use dominators::{DominanceFrontiers, Dominators};
pub use liveness::{DeadStore, Liveness, LivenessResult, UnreadLocal, liveness};
pub use reachability::{
    UnreachableResult, never_run_exprs, reachable_blocks, unreachable_blocks, unreachable_code,
};
pub use ssa::{Phi, SsaBlock, SsaForm, SsaOp, SsaVar, reaching_definition};
