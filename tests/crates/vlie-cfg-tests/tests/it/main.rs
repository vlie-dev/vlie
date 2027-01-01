// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The control-flow and dataflow integration tests, built as one test binary so
//! a change relinks one executable instead of one per file.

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
