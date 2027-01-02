// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Control-flow graph representation, builder, and dataflow unit tests.

use vlie_test_support as _;

mod bitset;
mod builder_branch;
mod builder_control;
mod builder_exception;
mod builder_expr;
mod builder_flows;
mod builder_tasks;
mod callback_assignment;
mod cfg;
mod dataflow_solver;
mod definite_assignment;
mod definite_assignment_flows;
mod dominance_algorithms;
mod dot;
mod liveness;
mod pattern_bindings;
mod persistent_bitset;
mod reachability;
mod ssa;
mod support;
