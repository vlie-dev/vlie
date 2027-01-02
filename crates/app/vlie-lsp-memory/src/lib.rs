// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP idle memory reclamation, database memo capacities, and pressure policy.
//!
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
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Each idle action comes due at its limit and not before. | a pure data structure or algorithm | REQ-4016 | `tests/crates/vlie-lsp-memory-tests/tests/it/idle.rs::each_action_comes_due_at_its_limit` |
//! | Every 64th edit sweeps and leaves one allocator purge due. | a pure data structure or algorithm | REQ-4014 | `tests/crates/vlie-lsp-memory-tests/tests/it/idle.rs::every_sixty_fourth_edit_sweeps_and_asks_for_a_purge` |
//! | A rebuild that can't bring the server under its limit waits for growth. | a pure data structure or algorithm | REQ-9897 | `tests/crates/vlie-lsp-memory-tests/tests/it/idle.rs::a_rebuild_that_cannot_reach_the_limit_waits_for_growth` |
//! | A limit of zero turns both memory checks off. | configuration, project-model or command-line parsing | REQ-9897 | `tests/crates/vlie-lsp-memory-tests/tests/it/mapped_pages.rs::a_limit_of_zero_releases_nothing` |
//! | Mapped-page reclamation retains headroom and retries an incomplete release. | an error path that no source file can reach | REQ-9897 | `tests/crates/vlie-lsp-memory-tests/tests/it/mapped_pages.rs::a_release_that_freed_nothing_waits_a_second` |
//! | A sweep keeps as many diet trees as the user allows. | incremental recomputation | REQ-9897 | `tests/crates/vlie-lsp-memory-tests/tests/it/capacities.rs::a_sweep_keeps_as_many_diet_trees_as_the_user_allows` |
//! | A flush empties the memos and restores their capacity. | incremental recomputation | REQ-9897 | `tests/crates/vlie-lsp-memory-tests/tests/it/capacities.rs::a_flush_empties_the_memos_and_restores_their_capacity` |
//! | The ticker parks after the last action, and activity wakes it. | concurrency or cancellation | REQ-4016 | `tests/crates/vlie-lsp-memory-tests/tests/it/ticker.rs::activity_wakes_a_parked_ticker_for_every_quiet_period` |
//! | A new leader takes the ticker over. | concurrency or cancellation | REQ-4016 | `tests/crates/vlie-lsp-memory-tests/tests/it/ticker.rs::a_new_leader_takes_the_ticker_over` |
//! | A session gives its memory once until the host's budget holds. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-6222 | `tests/crates/vlie-lsp-memory-tests/tests/it/host_link.rs::a_session_flushes_once_until_the_budget_holds` |
//! | A request for memory reaches the current leader and stays pending when it left. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-6222 | `tests/crates/vlie-lsp-memory-tests/tests/it/host_link.rs::a_request_to_a_leader_that_left_stays_pending` |
//! | A purge reaches the caller and every analysis worker once. | concurrency or cancellation | REQ-4014 | `tests/crates/vlie-lsp-memory-tests/tests/purge.rs::a_purge_reaches_the_caller_and_every_worker_once` |

pub mod host_link;
mod mapped_pages;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustc_hash::FxHashSet;
use tokio::sync::Notify;
use vlie_core::MemoBudget;
use vlie_core::config_defaults::MEMORY_LIMIT_MIB;
use vlie_lsp_protocol::bridge::Client;
use vlie_salsa::VlieDatabase;

use self::mapped_pages::FailedRelease;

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
struct IdleWake {
    parked: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl IdleWake {
    /// Whether all reclamation actions have run in the current quiet period.
    fn is_parked(&self) -> bool {
        self.parked.load(Ordering::Acquire)
    }

    /// Wait for writer activity after a parked ticker stops emitting ticks.
    async fn wait(&self) {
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
    /// Configure memo capacities, resident memory and diet-tree limits.
    pub fn configure(
        &mut self,
        memo_scale: Option<usize>,
        memory_limit: usize,
        diet_trees: Option<usize>,
    ) {
        self.budget = budget(memo_scale);
        self.set_memory_limit(memory_limit);
        self.diet_trees = diet_trees;
    }

    /// The user-selected diet-tree memo capacity.
    pub fn diet_trees(&self) -> Option<usize> {
        self.diet_trees
    }

    /// Park the ticker once no action can come due before the client acts
    /// again: [`Action::Measure`] is the last tier, and it runs after the
    /// tier below it.
    pub fn park_if_finished(&self) {
        if self.has_completed(Action::Measure) {
            self.wake.park();
        }
    }

    /// The memo capacity budget of the current analysis configuration.
    pub fn memo_budget(&self) -> MemoBudget {
        self.budget
    }

    /// Update the memory limit and discard any prior pressure verdicts.
    fn set_memory_limit(&mut self, limit: usize) {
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
    fn has_completed(&self, action: Action) -> bool {
        self.done.contains(&action)
    }

    /// Take the deferred allocator purge, if an edit sweep scheduled one.
    pub fn take_purge(&mut self) -> bool {
        std::mem::take(&mut self.purge_due)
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
        let quiet = now.saturating_duration_since(self.quiet_since);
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

/// Whether the database's intern tables or memos exceed the idle budget.
pub fn oversized(structs: usize, memos: usize) -> bool {
    structs > STRUCT_CEILING || memos > MEMO_CEILING
}

/// The capacities for a server whose `.vlie.toml` asks for `memo_scale`:
/// the request threads share one pool, sized as `vlie check` sizes it.
fn budget(memo_scale: Option<usize>) -> MemoBudget {
    MemoBudget::Restore {
        threads: std::thread::available_parallelism().map_or(1, usize::from),
        scale: memo_scale.unwrap_or(vlie_core::config_defaults::MEMO_SCALE),
    }
}

/// Size every LRU-bounded query the server runs for `budget`, with the
/// user's diet-tree cap `diet_trees` over the budget's, because it is the
/// user's memory bound for closed files (REQ-9897). A flush lowers the diet
/// trees with everything else, so it passes no cap.
pub fn set_capacities(db: &mut VlieDatabase, budget: MemoBudget, diet_trees: Option<usize>) {
    vlie_analysis::set_memo_capacity(db, budget);
    vlie_ide_workspace_indexes::set_memo_capacity(db, budget);
    if let Some(trees) = diet_trees.filter(|_| budget != MemoBudget::Flush) {
        vlie_parse_queries::queries::set_diet_capacity(db, trees);
    }
}

/// Flush `db`'s memos and then give it back the capacities of `restore` and
/// `diet_trees`. `restore` must set every capacity, because the flush lowered
/// every one.
pub fn flush_memos(db: &mut VlieDatabase, restore: MemoBudget, diet_trees: Option<usize>) {
    set_capacities(db, MemoBudget::Flush, None);
    db.gc_sweep();
    set_capacities(db, restore, diet_trees);
    vlie_runtime::memory::purge();
}

/// Collect the main loop's heap and ask every shared analysis worker to
/// collect its heap when available.
pub fn purge_allocator() {
    vlie_runtime::memory::purge();
    if let Some((scheduler, _)) = vlie_runtime::scheduler::Scheduler::current() {
        scheduler.purge_workers();
    }
}

/// The loopback event the ticker sends each second.
pub struct IdleTick;

/// Start the ticker that checks each second whether the client went quiet.
/// It parks while no idle action can come due, so an idle server doesn't
/// wake its main loop each second. Replacing the ticker stops the one
/// owned by the previous transport.
pub fn start(idle: &mut Idle, client: &Client) {
    idle.stop_ticker();
    let client = client.clone();
    let wake = idle.wake.clone();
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
    idle.ticker = Some(Ticker(ticker));
}
