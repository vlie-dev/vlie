// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Control-flow graph model, query, and flow diagnostic contract tests.

use vlie_test_support as _;

mod bitset;
mod callback_assignment;
mod cfg;
mod collection_mutation;
mod dataflow_solver;
mod dominance_algorithms;
mod flow_body;
mod flow_body_queries;
mod flow_depth;
mod flow_jumps;
mod java_switch_coverage_bounds;
mod liveness;
mod nullability_flow;
mod pattern_bindings;
mod persistent_bitset;
mod single_write;
mod typed_callback_paths;
