// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for control flow and the flow passes (ADR-0406).

vlie_common::work_counters! {
    FLOW_BODIES (Flow) => "flow_bodies", "Executions of the per-body flow-diagnostics query.";
    CFGS_BUILT (Flow) => "cfgs_built", "Control-flow graphs built.";
    BASIC_BLOCKS (Flow) => "basic_blocks", "Basic blocks in those graphs.";
    FLOW_BLOCK_VISITS (Flow) => "flow_block_visits", "Blocks the dataflow solver transferred a state through, repeated visits counted.";
    FLOW_STATE_WORDS (Flow) => "flow_state_words", "Words and nodes of dataflow state that set operations built, combined or compared.";
}

/// Add the dataflow-state work this thread did since the last call to
/// [`FLOW_STATE_WORDS`], once per solve or flow body rather than once per set
/// operation.
pub(crate) fn flush_state_work() {
    FLOW_STATE_WORDS.add(crate::bitset::take_work());
}
