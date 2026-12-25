// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The memo capacities of a server's database, and the flush that drops what
//! it can compute again (`SPC-0260`).

use vlie_common::MemoBudget;
use vlie_salsa::VlieDatabase;

use crate::server::ServerState;

/// Size every LRU-bounded query the server runs for `budget`, with the
/// user's diet-tree cap `diet_trees` over the budget's, because it is the
/// user's memory bound for closed files (REQ-9897). A flush lowers the diet
/// trees with everything else, so it passes no cap.
pub(super) fn set_capacities(db: &mut VlieDatabase, budget: MemoBudget, diet_trees: Option<usize>) {
    vlie_analysis::set_memo_capacity(db, budget);
    vlie_service::set_memo_capacity(db, budget);
    if let Some(trees) = diet_trees.filter(|_| budget != MemoBudget::Flush) {
        vlie_parser::queries::set_diet_capacity(db, trees);
    }
}

/// The soft flush: every LRU-bounded query keeps one memo, then gets its
/// capacity back, and the allocator returns the freed pages (REQ-4016).
/// Capacity 1 is the floor, because Salsa reads 0 as unbounded.
///
/// The stub cache isn't flushed here: its writer thread commits each stub
/// as it is queued, and flushing would only wait, up to two seconds, for
/// another process's write lock, while a request waits on the main loop.
/// The server flushes it once, at exit.
pub(crate) fn flush(state: &mut ServerState) {
    flush_memos(
        &mut state.workspace.db,
        state.workspace.idle.budget,
        state.workspace.idle.diet_trees,
    );
}

/// Flush `db`'s memos and then give it back the capacities of `restore` and
/// `diet_trees`. `restore` must set every capacity, because the flush lowered
/// every one.
pub fn flush_memos(db: &mut VlieDatabase, restore: MemoBudget, diet_trees: Option<usize>) {
    set_capacities(db, MemoBudget::Flush, None);
    db.gc_sweep();
    set_capacities(db, restore, diet_trees);
    vlie_common::memory::purge();
}
