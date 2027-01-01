// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Memory reclamation as edits accumulate and while the client is quiet
//! (ADR-0871, SPC-0260).
//!
//! Salsa evicts an LRU-bounded memo only inside a sweep on `&mut db`, and
//! never evicts an interned value or a fixpoint memo, so a server that
//! never sweeps keeps everything it ever computed. The main loop holds the
//! only `&mut` to the database, so every reclamation runs there: a sweep
//! every 64 edits, and on a tick each second the idle actions one quiet
//! period has come to, chosen by how long the client has been quiet and
//! whether a document is open. The loop also releases mapped workspace
//! pages under pressure between requests, without cancelling work.

#[cfg(feature = "test-utils")]
pub mod test_utils;

use std::ops::ControlFlow;
use std::time::Instant;

use vlie_core::config_defaults::MEMORY_LIMIT_MIB;
use vlie_lsp_memory::{Action, IdleTick, is_activity, purge_allocator, set_capacities};
use vlie_salsa::VlieDatabase;

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

/// The router's hook: the client sent a request or a notification.
pub fn activity(state: &mut ServerState, method: &str) {
    if is_activity(method) {
        let now = Instant::now();
        state.workspace.idle.active(now);
        release_open_store_pages(state, now);
    }
}

/// A finite workspace call uses memo capacity and restarts the quiet clock.
pub fn command_activity(state: &mut ServerState) {
    activity(state, "vlie/command");
}

/// A `didChange` landed: every 64th sweeps, on the `&mut` the edit holds,
/// whose write already cancelled every snapshot, and marks an allocator
/// purge due for the next one-second tick (REQ-4014).
pub fn edited(state: &mut ServerState) {
    if state.workspace.idle.edited() {
        state.before_db_mutation(Update::Sweep);
        state.workspace.db.gc_sweep();
    }
}

/// Whether an idle action would cancel work or be undone at once: a
/// snapshot is outstanding, or indexing, a usage collection or a build sync
/// runs, the first two of which take snapshots again and the last of which
/// indexes the workspace again when it ends.
pub fn busy(state: &ServerState) -> bool {
    state.workspace.db.outstanding_snapshots() > 0
        || state.workspace.indexing.is_some()
        || state.workspace.usages.is_running()
        || state.syncs.in_flight()
}

/// Run the idle action due at `now`, unless work would be cancelled by it,
/// and return the action it ran. Also runs any allocator purge left due by a
/// periodic edit sweep, off the edit path and without waiting for a quiet
/// period. Once the quiet period's last action ran, the ticker parks until
/// the client acts again.
pub fn tick(state: &mut ServerState, now: Instant) -> Option<Action> {
    if state.shutting_down {
        return None;
    }
    let action = state.workspace.idle.due(
        now,
        !state.workspace.overlays.is_empty() || !state.open.is_empty(),
    );
    if let Some(action) = action
        && !busy(state)
    {
        let purged = if let Some((scheduler, _)) = vlie_runtime::scheduler::Scheduler::current() {
            let (pool, _) = scheduler.background();
            let Ok(permit) = pool.try_acquire_owned() else {
                if state.workspace.idle.take_purge() {
                    purge_allocator();
                }
                return None;
            };
            scheduler.install(vlie_runtime::scheduler::Lane::Background, move || {
                let _permit = permit;
                run_action(state, action)
            })
        } else {
            run_action(state, action)
        };
        // The worker has dropped the memos; collect the main loop's heap
        // and ask the other workers to collect theirs when available.
        if purged {
            purge_allocator();
        }
        return Some(action);
    }
    if state.workspace.idle.take_purge() {
        purge_allocator();
    }
    None
}

fn run_action(state: &mut ServerState, action: Action) -> bool {
    state.workspace.idle.complete(action);
    let oversized = match action {
        Action::Flush => {
            flush(state);
            false
        }
        Action::Sweep => {
            state.workspace.db.gc_sweep();
            false
        }
        Action::Measure => {
            let usage = vlie_salsa::memo_usage(&mut state.workspace.db);
            state.publish_memo_bytes(usage.bytes);
            if vlie_lsp_memory::oversized(usage.structs, usage.memos) {
                tracing::info!(
                    structs = usage.structs,
                    memos = usage.memos,
                    "rebuilding the database from its inputs"
                );
                true
            } else {
                false
            }
        }
    };
    let pressure = state.workspace.overlays.is_empty()
        && state.open.is_empty()
        && state.workspace.idle.limit_bytes().is_some_and(|limit| {
            let Some(mut rss) = vlie_runtime::memory::current_rss() else {
                return false;
            };
            if rss > limit {
                state.workspace.usages.release_pages();
                rss = vlie_runtime::memory::current_rss().unwrap_or(rss);
            }
            state.workspace.idle.memory_pressure(rss)
        });
    if oversized || pressure {
        rebuild(state);
        flush(state);
        state
            .workspace
            .idle
            .rebuilt(vlie_runtime::memory::current_rss());
    }
    if action == Action::Flush {
        crate::window::trace(state, "idle memory flushed", String::new);
    }
    state.workspace.idle.park_if_finished();
    let had_purge_due = state.workspace.idle.take_purge();
    matches!(action, Action::Flush | Action::Sweep) || oversized || pressure || had_purge_due
}

/// Replace the database with one built from its inputs, which drops the
/// intern tables and fixpoint memos Salsa never evicts. The file ids, the
/// VFS and the open documents stay, so a request answers as before.
///
/// Folder diagnostic configurations are copied with the other inputs;
/// the server keeps only owned configuration data and file IDs.
pub fn rebuild(state: &mut ServerState) {
    rebuild_into(state, VlieDatabase::new());
}

/// [`rebuild`] into `fresh`, an empty database.
fn rebuild_into(state: &mut ServerState, fresh: VlieDatabase) {
    state.workspace.diagnostics.lock().clear();
    state.workspace.db = state.workspace.db.rebuild_into(fresh);
    state.workspace.rebuilds.storage_rebuilt();
    set_capacities(
        &mut state.workspace.db,
        state.workspace.idle.memo_budget(),
        state.workspace.idle.diet_trees(),
    );
}

/// Start the idle ticker on this connection.
pub fn start(state: &mut ServerState) {
    vlie_lsp_memory::start(&mut state.workspace.idle, &state.client);
}

/// Register the activity hook and the tick's handler.
pub fn register(router: &mut Router<ServerState>) {
    router.on_activity(activity);
    router.event::<IdleTick>(|state, IdleTick| {
        let now = Instant::now();
        release_open_store_pages(state, now);
        tick(state, now);
        ControlFlow::Continue(())
    });
    crate::host_link::register(router);
}

/// Size every LRU-bounded query for the configuration in force, at index
/// install and after a `.vlie.toml` change.
pub fn size_memos(state: &mut ServerState) {
    let analysis = state.project_config().map(|config| config.analysis.clone());
    let analysis = analysis.as_ref();
    let limit = analysis
        .and_then(|a| a.memory_limit)
        .unwrap_or(MEMORY_LIMIT_MIB);
    state.workspace.idle.configure(
        analysis.and_then(|a| a.memo_scale),
        limit,
        analysis.and_then(|a| a.diet_trees),
    );
    set_capacities(
        &mut state.workspace.db,
        state.workspace.idle.memo_budget(),
        state.workspace.idle.diet_trees(),
    );
}

/// The soft flush: every LRU-bounded query keeps one memo, then gets its
/// capacity back, and the allocator returns the freed pages (REQ-4016).
/// Capacity 1 is the floor, because Salsa reads 0 as unbounded.
///
/// The stub cache isn't flushed here: its writer thread commits each stub
/// as it is queued, and flushing would only wait, up to two seconds, for
/// another process's write lock, while a request waits on the main loop.
/// The server flushes it once, at exit.
pub fn flush(state: &mut ServerState) {
    state.workspace.diagnostics.lock().clear();
    vlie_lsp_memory::flush_memos(
        &mut state.workspace.db,
        state.workspace.idle.memo_budget(),
        state.workspace.idle.diet_trees(),
    );
}

/// Release clean store pages at a message boundary or tick. The store
/// skips reclamation while a transaction holds its mapping gate.
fn release_open_store_pages(state: &mut ServerState, now: Instant) {
    if state.open.is_empty()
        || !state.workspace.usages.has_stores()
        || state.workspace.indexing.is_some()
        || state.workspace.usages.is_running()
    {
        return;
    }
    let Some(before) = vlie_runtime::memory::current_rss()
        .filter(|&rss| state.workspace.idle.page_release_due(now, rss))
    else {
        return;
    };
    state.workspace.usages.release_pages();
    state
        .workspace
        .idle
        .pages_released(now, before, vlie_runtime::memory::current_rss());
}
