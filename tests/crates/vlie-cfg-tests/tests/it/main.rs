// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Control-flow graph model, query, and flow diagnostic contract tests.

use vlie_test_support as _;

mod bitset;
mod cfg;
mod collection_mutation;
mod flow_body;
mod flow_body_queries;
mod flow_depth;
mod flow_jumps;
mod liveness;
mod nullability_flow;
mod single_write;
mod dominance_algorithms;
mod dataflow_solver;
mod pattern_bindings;
mod persistent_bitset;
mod callback_assignment;
mod typed_callback_paths;
mod java_switch_coverage_bounds;
