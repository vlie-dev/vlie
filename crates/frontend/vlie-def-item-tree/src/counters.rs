// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for the item tree (SPC-0120).

vlie_runtime::work_counters! {
    ITEM_TREES (ItemTree) => "item_trees", "Item trees extracted from a parse.";
    TOP_LEVEL_ITEMS (ItemTree) => "top_level_items", "Top-level declarations those item trees collected.";
    IMPORTS (ItemTree) => "imports", "Imports those item trees collected.";
}
