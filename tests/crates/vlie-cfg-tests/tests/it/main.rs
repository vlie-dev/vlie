// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Control-flow graph model, query, and flow diagnostic contract tests.

use vlie_test_support as _;

mod cfg;
mod collection_mutation;
mod collection_mutation_edge_cases;
mod effective_finality;
mod exhaustiveness_java;
mod exhaustiveness_kotlin;
mod field_init_and_initializers;
mod flow_body;
mod flow_body_queries;
mod flow_cross_arena_and_cancel;
mod flow_depth;
mod flow_diagnostics_java_edge_cases;
mod flow_jumps;
mod flow_queries_and_memo;
mod java_switch_coverage_bounds;
mod kotlin_flow_diagnostics;
mod kotlin_jumps_diagnostics;
mod liveness;
mod nullability_flow;
mod nullability_flow_edge_cases;
mod single_write;
mod single_write_edge_cases;
mod try_resources_and_unused_locals;
mod typed_callback_paths;
