// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for control flow and the flow passes (ADR-0406).

vlie_common::work_counters! {
    FLOW_BODIES (Flow) => "flow_bodies", "Executions of the per-body flow-diagnostics query.";
    CFGS_BUILT (Flow) => "cfgs_built", "Control-flow graphs built.";
    BASIC_BLOCKS (Flow) => "basic_blocks", "Basic blocks in those graphs.";
}
