// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for the item tree (ADR-0406).

vlie_common::work_counters! {
    ITEM_TREES (ItemTree) => "item_trees", "Executions of the item-tree query.";
    TOP_LEVEL_ITEMS (ItemTree) => "top_level_items", "Top-level declarations those item trees collected.";
    IMPORTS (ItemTree) => "imports", "Imports those item trees collected.";
}
