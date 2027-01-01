// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for the semantic validator and diagnostic collection, and
//! the project-wide report that gathers every layer's counters.

use vlie_runtime::counters::WorkCount;

vlie_runtime::work_counters! {
    SEMANTIC_FILES (SemanticChecks) => "semantic_files", "Files the semantic validator walked.";
    SEMANTIC_VISITS (SemanticChecks) => "semantic_visits", "Node visits made by the semantic validator's checks.";
    HIR_CHECK_BODIES (SemanticChecks) => "hir_check_bodies", "Bodies the HIR checks walked.";
    TYPE_PARAM_OWNERS (SemanticChecks) => "type_param_owners", "Declarations the semantic checks searched for the type parameters in scope at a node.";
    FILES_COLLECTED (Collection) => "files_collected", "Full-stage per-file diagnostic collections.";
    DIAGNOSTICS_COLLECTED (Collection) => "diagnostics_collected", "Diagnostics those collections returned.";
}

/// Every layer's work counters, in phase order and, within a phase, in the
/// order the pipeline runs its crates.
///
/// Totals for the whole process: a reader compares two snapshots taken around
/// a whole run, never a window around one file, because Salsa bills memoized
/// work to whichever file reaches it first.
pub fn work_counts() -> Vec<WorkCount> {
    let mut counts = Vec::new();
    counts.extend(vlie_parse_queries::counters::snapshot());
    counts.extend(vlie_item_tree::counters::snapshot());
    counts.extend(vlie_hir_queries::counters::snapshot());
    counts.extend(vlie_name_resolution::counters::snapshot());
    counts.extend(vlie_inference_bodies::counters::snapshot());
    counts.extend(vlie_cfg_model::counters::snapshot());
    counts.extend(snapshot());
    // Stable, so counters of one phase keep their crate order.
    counts.sort_by_key(|count| count.phase.index());
    counts
}
