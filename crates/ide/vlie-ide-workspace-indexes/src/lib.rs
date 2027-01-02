// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared persisted content and usage index roster and IDE memo
//! capacity policy.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Validating a workspace's stored usage lists builds one declaration graph and visits nodes and edges in proportion to its size. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-tests/tests/scale.rs::stored_usages_are_validated_without_a_walk_per_file` |
//! | Idle memo flushes evict per-file usages and confirmed reference queries. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-workspace-indexes-tests/src/contracts.rs::memo_flush_evicts_file_usages_and_confirmed_references` |
//! | Every content index occurs once and usages belong to the full roster. | a pure data structure or algorithm | REQ-9909 | `tests/crates/vlie-ide-workspace-indexes-tests/src/contracts.rs::roster_has_each_content_index_once_and_usage_only_in_the_workspace` |
//! | Flushing and restoring memo capacity preserves index values. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-workspace-indexes-tests/src/contracts.rs::memo_budget_can_be_flushed_and_restored_without_changing_index_values` |
//! | Workspace memo capacity reaches each delegated IDE query family. | incremental recomputation | — | `tests/crates/vlie-ide-workspace-indexes-tests/src/contracts.rs::workspace_memo_budget_dispatches_to_each_ide_owner` |
//!
//! The stored-usage scale contract lives in the shared IDE scale suite
//! because it measures composition across the dependency graph and
//! index persistence owners.

/// Every per-file index the workspace store holds (ADR-0452), which `vlie
/// check` and the language server both load on start and write back, so a
/// warm start of either reads what the other wrote.
pub fn workspace_indexes() -> [&'static dyn vlie_item_tree::persist::StoredIndex; 8] {
    let [a, b, c, d, e, f, g] = content_indexes();
    [
        a,
        b,
        c,
        d,
        e,
        f,
        g,
        vlie_item_tree::persist::erased::<vlie_ide_symbol_queries::usages::UsageIndex>(),
    ]
}

/// Size every IDE crate's memo capacities for `budget`, as
/// `vlie_analysis::set_memo_capacity` sizes the analysis crates'.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    vlie_ide_symbol_queries::set_memo_capacity(db, budget);
    vlie_ide_invalidation::set_memo_capacity(db, budget);
    vlie_ide_declaration_rendering::set_memo_capacity(db, budget);
    vlie_ide_decorations::set_memo_capacity(db, budget);
    if let Some(cap) = budget.capacity(32, 2) {
        vlie_ide_symbol_search::workspace_symbols::set_memo_capacity(db, cap);
    }
}

/// The per-file indexes that depend on no other file, which any
/// front end that has parsed the workspace writes cheaply. The language
/// server collects semantic usage lists for open files separately.
pub fn content_indexes() -> [&'static dyn vlie_item_tree::persist::StoredIndex; 7] {
    [
        vlie_item_tree::persist::erased::<vlie_item_tree::persist::ItemTreeIndex>(),
        vlie_item_tree::persist::erased::<vlie_item_tree::persist::TypeIndexPersist>(),
        vlie_item_tree::persist::erased::<vlie_source_index::word_filter::WordFilterIndex>(),
        vlie_item_tree::persist::erased::<vlie_ide_text_search::text_search::TrigramIndex>(),
        vlie_item_tree::persist::erased::<vlie_ide_symbol_search::workspace_symbols::OutlineIndex>(
        ),
        vlie_item_tree::persist::erased::<vlie_ide_invalidation::declarations::DeclarationHashIndex>(
        ),
        vlie_item_tree::persist::erased::<vlie_source_index::subtype_edges::SubtypeEdgesIndex>(),
    ]
}
