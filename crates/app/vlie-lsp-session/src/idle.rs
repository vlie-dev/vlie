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

mod flush;
mod mapped_pages;
#[cfg(any(test, feature = "test-utils"))]
pub mod test_utils;

use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustc_hash::FxHashSet;
use tokio::sync::Notify;
use vlie_core::MemoBudget;
use vlie_core::config_defaults::MEMORY_LIMIT_MIB;
use vlie_salsa::VlieDatabase;

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

pub use self::flush::flush_memos;
use self::flush::{budget, set_capacities};
pub use self::flush::{flush, size_memos};
use self::mapped_pages::{FailedRelease, release_open_store_pages};

/// How many `didChange` notifications pass between two sweeps.
const EDITS_PER_SWEEP: u32 = 64;
/// How often the main loop checks whether the client went quiet.
const TICK: Duration = Duration::from_secs(1);
/// How long a server with no open document waits before its soft flush.
const FLUSH_AFTER: Duration = Duration::from_secs(2);
/// How long a server with an open document waits before it sweeps.
const SWEEP_AFTER: Duration = Duration::from_secs(30);
/// How long the client stays quiet before the server measures its database
/// against the ceilings and rebuilds it past one.
const MEASURE_AFTER: Duration = Duration::from_secs(5 * 60);
/// Salsa structs past which a quiet server rebuilds its database.
const STRUCT_CEILING: usize = 250_000;
/// Memos past which a quiet server rebuilds its database.
const MEMO_CEILING: usize = 100_000;

/// Where reclamation stands in the current quiet period.
pub struct Idle {
    /// When the client last acted, as [`is_activity`] counts it.
    quiet_since: Instant,
    /// `didChange` notifications since the last edit sweep.
    edits: u32,
    /// Whether a periodic edit sweep freed memos whose allocator pages are
    /// due to be purged on the next idle tick.
    purge_due: bool,
    /// The idle actions this quiet period already ran.
    done: FxHashSet<Action>,
    /// The capacities every LRU-bounded query has between flushes.
    budget: MemoBudget,
    /// The user's diet-tree cap, `[analysis] diet_trees`, which overrides
    /// the budget's (REQ-9897).
    diet_trees: Option<usize>,
    /// `[analysis] memory_limit`, in MiB of resident memory. Zero turns it off.
    memory_limit: usize,
    /// The latest page release, if it could not relieve pressure.
    failed_page_release: Option<FailedRelease>,
    /// Resident memory left after the last rebuild that could not bring the
    /// server under its limit, across quiet periods.
    pressure_floor: Option<u64>,
    /// Whether the ticker waits for activity, because every action of this
    /// quiet period ran.
    wake: IdleWake,
    /// Idle ticking on the current leader's connection.
    ticker: Option<Ticker>,
}

impl Default for Idle {
    fn default() -> Self {
        Idle {
            quiet_since: Instant::now(),
            edits: 0,
            purge_due: false,
            done: FxHashSet::default(),
            budget: budget(None),
            diet_trees: None,
            memory_limit: MEMORY_LIMIT_MIB,
            failed_page_release: None,
            pressure_floor: None,
            wake: IdleWake::default(),
            ticker: None,
        }
    }
}

/// The idle timer's activity signal, shared between its writer and timer.
#[derive(Clone, Default)]
pub struct IdleWake {
    parked: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl IdleWake {
    /// Whether all reclamation actions have run in the current quiet period.
    pub fn is_parked(&self) -> bool {
        self.parked.load(Ordering::Acquire)
    }

    /// Wait for writer activity after a parked ticker stops emitting ticks.
    pub async fn wait(&self) {
        self.notify.notified().await;
    }

    fn park(&self) {
        self.parked.store(true, Ordering::Release);
    }

    fn resume(&self) {
        if self.parked.swap(false, Ordering::AcqRel) {
            self.notify.notify_one();
        }
    }
}

/// A parked ticker must also stop when the workspace changes transport.
struct Ticker(tokio::task::JoinHandle<()>);

impl Drop for Ticker {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One idle action.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Lower every LRU-bounded query to one memo, sweep, restore the
    /// capacities and purge the allocator.
    Flush,
    /// Sweep at the configured capacities and purge the allocator.
    Sweep,
    /// Measure the database, and rebuild it past a ceiling.
    Measure,
}

impl Idle {
    /// The instant when the current quiet period began.
    pub fn quiet_since(&self) -> Instant {
        self.quiet_since
    }

    /// The memo capacity budget of the current analysis configuration.
    pub fn memo_budget(&self) -> MemoBudget {
        self.budget
    }

    /// The process's resident memory limit in MiB, zero when disabled.
    pub fn memory_limit(&self) -> usize {
        self.memory_limit
    }

    /// Update the memory limit and discard any prior pressure verdicts.
    pub fn set_memory_limit(&mut self, limit: usize) {
        if limit != self.memory_limit {
            self.memory_limit = limit;
            self.failed_page_release = None;
            self.pressure_floor = None;
        }
    }

    /// Record a completed quiet-period action.
    pub fn complete(&mut self, action: Action) {
        self.done.insert(action);
    }

    /// Whether an action has already run in the current quiet period.
    pub fn has_completed(&self, action: Action) -> bool {
        self.done.contains(&action)
    }

    /// Take the deferred allocator purge, if an edit sweep scheduled one.
    pub fn take_purge(&mut self) -> bool {
        std::mem::take(&mut self.purge_due)
    }

    /// Signal used by the transport's idle timer.
    pub fn wake_handle(&self) -> IdleWake {
        self.wake.clone()
    }

    /// Stop ticking on a departed workspace leader's connection.
    pub fn stop_ticker(&mut self) {
        self.ticker = None;
    }

    /// The limit in bytes, or `None` when it is off.
    pub fn limit_bytes(&self) -> Option<u64> {
        (self.memory_limit != 0).then(|| (self.memory_limit as u64).saturating_mul(1 << 20))
    }

    /// Whether the current RSS calls for a rebuild. Past a
    /// rebuild that left the server over its limit, holding what only its
    /// inputs keep, another rebuild waits until an eighth of the limit has
    /// grown on top, because rebuilding again would drop nothing.
    pub fn memory_pressure(&mut self, rss: u64) -> bool {
        let Some(limit) = self.limit_bytes().filter(|&limit| rss > limit) else {
            self.pressure_floor = None;
            return false;
        };
        self.pressure_floor
            .is_none_or(|floor| rss >= floor.saturating_add(limit / 8))
    }

    /// Record the resident memory a rebuild left.
    pub fn rebuilt(&mut self, rss: Option<u64>) {
        self.pressure_floor = rss.filter(|&p| self.limit_bytes().is_some_and(|l| p > l));
    }

    /// The client acted at `now`, which starts a new quiet period and wakes
    /// a parked ticker.
    pub fn active(&mut self, now: Instant) {
        self.quiet_since = now;
        self.done.clear();
        self.wake.resume();
    }

    /// Count one edit, and say whether it is the one that sweeps.
    pub fn edited(&mut self) -> bool {
        self.edits += 1;
        if self.edits < EDITS_PER_SWEEP {
            return false;
        }
        self.edits = 0;
        self.purge_due = true;
        self.wake.resume();
        true
    }

    /// The idle action due at `now` that this quiet period hasn't run yet,
    /// the earliest tier first: a period that reached `Measure` before any
    /// tick was free still flushes or sweeps, on the tick before it measures.
    pub fn due(&self, now: Instant, documents_open: bool) -> Option<Action> {
        let quiet = now.saturating_duration_since(self.quiet_since());
        let (first, after) = if documents_open {
            (Action::Sweep, SWEEP_AFTER)
        } else {
            (Action::Flush, FLUSH_AFTER)
        };
        [(first, after), (Action::Measure, MEASURE_AFTER)]
            .into_iter()
            .find(|(action, after)| quiet >= *after && !self.has_completed(*action))
            .map(|(action, _)| action)
    }

    /// Whether no action can come due before the client acts again:
    /// `Measure` is the last tier, and it runs after the tier below it.
    pub fn finished(&self) -> bool {
        self.has_completed(Action::Measure)
    }
}

/// Whether a message with `method` is the client acting, which starts a new
/// quiet period. A cancellation, a trace or progress message and a
/// watched-file change aren't: the client sends them without a person
/// waiting on an answer, and a client that sends one on a timer would
/// otherwise never let an idle action run. Every other request and
/// notification is; a workspace diagnostic pull too, because its answer
/// reads the analysis of every file, and a flush between two pulls makes
/// the next one compute the workspace again.
pub fn is_activity(method: &str) -> bool {
    !(method.starts_with("$/")
        || method == "window/workDoneProgress/cancel"
        || method == "workspace/didChangeWatchedFiles")
}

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

/// Collect the main loop's heap and ask every shared analysis worker to
/// collect its heap when available.
fn purge_allocator() {
    vlie_runtime::memory::purge();
    if let Some((scheduler, _)) = vlie_runtime::scheduler::Scheduler::current() {
        scheduler.purge_workers();
    }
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
            if usage.structs > STRUCT_CEILING || usage.memos > MEMO_CEILING {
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
    if state.workspace.idle.finished() {
        state.workspace.idle.wake.park();
    }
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
        state.workspace.idle.diet_trees,
    );
}

/// The loopback event the ticker sends each second.
struct IdleTick;

/// Start the ticker that checks each second whether the client went quiet.
/// It parks while no idle action can come due, so an idle server doesn't
/// wake its main loop each second. Replacing the ticker stops the one
/// owned by the previous transport.
pub fn start(state: &mut ServerState) {
    state.workspace.idle.stop_ticker();
    let client = state.client.clone();
    let wake = state.workspace.idle.wake_handle();
    let ticker = vlie_runtime::context::spawn(async move {
        let mut ticks = tokio::time::interval(TICK);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            if wake.is_parked() {
                wake.wait().await;
                ticks.reset();
                continue;
            }
            if client.emit(IdleTick).is_err() {
                return;
            }
        }
    });
    state.workspace.idle.ticker = Some(Ticker(ticker));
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
