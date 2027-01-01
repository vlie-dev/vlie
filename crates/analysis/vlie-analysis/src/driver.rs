// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The analysis driver: what to analyze, in what order, and on how many threads.
//!
//! [`all_diagnostics`](crate::all_diagnostics) answers "what are this file's
//! diagnostics". The driver answers the question above it — *given a set of
//! files, produce every diagnostic* — and it lives here rather than in the CLI
//! so that `vlie check`, the LSP and the MCP server share one implementation
//! instead of each growing its own loop.
//!
//! # The generic bound
//!
//! [`diagnostics_for`] is generic over `D`, not `&dyn Db`, because a worker
//! needs its own database handle and `dyn Db` cannot be cloned. The bound is
//! `Db + Clone + Send` and deliberately **not** `+ Sync`: `salsa::Storage`
//! embeds a `ZalsaLocal` holding the current thread's query stack, so a database
//! value is a per-thread *view* onto shared state. Each worker holds its own
//! `db.clone()`; `&D` is never shared across threads. Keeping the driver generic
//! is also what keeps the concrete `VlieDatabase` out of this crate.
//!
//! # Cancellation
//!
//! Salsa signals cancellation by unwinding with `salsa::Cancelled`. The stage
//! and unit boundaries distinguish cancellation from unexpected panics. A
//! canceled unit abandons the batch, while a recovered panic marks its file's
//! report partial and preserves the findings that completed.
//!
//! This is also why the release profile may not set `panic = "abort"`: it would
//! turn every canceled request into a process death.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

pub use vlie_analysis_compilation::class_files::UnitReport;

/// What a batch produces: every unit's report in the caller's order, or the
/// reason the batch was abandoned.
pub type BatchResult = Result<Vec<UnitReport>, DriverError>;

/// What a server-mode run produces: the last round's reports in the
/// caller's order, with the snapshot that round ran on, so the caller reads
/// anything else it answers with on the revision the reports describe.
pub struct Resumed<D> {
    /// The snapshot of the round that finished clean.
    pub db: D,
    /// Every unit's report from that round, in the caller's order.
    pub reports: Vec<UnitReport>,
}

/// Why a batch produced no result.
///
/// Distinct from "no diagnostics": a canceled batch has an unknown answer,
/// while an empty successful batch has a known one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DriverError {
    /// A Salsa query was canceled — a pending write, or an explicit request.
    /// The caller should retry against the new revision.
    Cancelled,
}

impl std::fmt::Display for DriverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DriverError::Cancelled => f.write_str("analysis was cancelled"),
        }
    }
}

impl std::error::Error for DriverError {}

pub mod costs;
pub mod longest_first;
pub mod pool;
pub mod schedule;
pub mod unit;

pub use costs::{COST_FORMAT_VERSION, CostKey, CostLedger, order_by_cost, warm_shared_queries};
pub use schedule::{Jobs, JobsSource, Schedule, resolve_jobs};
use unit::{Unwound, catch_unit, log_panic, run_unit};

/// Every diagnostic for `units`, in the order `units` was given.
///
/// The result is always in the caller's order regardless of [`Schedule`]:
/// scheduling decides what is *computed* first, never what is *reported* first.
/// Diagnostic output that depended on scheduling would make the driver's own
/// configuration observable in its results, which is the class of bug the
/// jobs-invariance harness exists to catch.
///
/// # Errors
///
/// Returns [`DriverError::Cancelled`] if any unit was canceled. The batch is
/// abandoned as a whole — partial results from a superseded revision are not
/// worth returning.
pub fn diagnostics_for<D>(
    db: &D,
    units: &[SourceFile],
    schedule: &Schedule,
    jobs: Jobs,
) -> BatchResult
where
    D: Db + Clone + Send + 'static,
{
    diagnostics_for_streaming(db, units, schedule, jobs, |_, _| {})
}

/// [`diagnostics_for`] under [`Schedule::LongestFirst`], ordered by the costs
/// `ledger` recalls and recording the costs this batch measures into it.
///
/// A recorded cost has to be the cost of the work itself, so the
/// workspace-wide shared queries are forced here before any unit runs
/// ([`warm_shared_queries`]); otherwise whichever body forced one first would
/// be recorded as expensive for the rest of the ledger's life. A body the
/// ledger knows is ordered by its measured time and a body it doesn't by its
/// expression count priced at the measured rate.
///
/// # Errors
///
/// Returns [`DriverError::Cancelled`] if the shared queries or any unit was
/// canceled.
pub fn diagnostics_for_costed<D>(
    db: &D,
    units: &[SourceFile],
    jobs: Jobs,
    ledger: &dyn CostLedger,
) -> BatchResult
where
    D: Db + Clone + Send + 'static,
{
    if units.is_empty() {
        return Ok(Vec::new());
    }
    match catch_unit(db, || warm_shared_queries(db)) {
        Ok(()) => {}
        Err(Unwound::Cancelled(_)) => return Err(DriverError::Cancelled),
        // Each unit that reads the failed query fails at its own boundary,
        // which reports it on that unit's file.
        Err(Unwound::Panicked(message)) => {
            tracing::error!("a shared query panicked before the batch: {message}");
        }
    }
    longest_first::diagnostics(db, units, jobs, Some(ledger), |_, _| {})
}

/// Deliver each report on the calling thread in schedule order, then return
/// all reports in input order. The callback receives the original input index.
///
/// # Errors
///
/// Returns [`DriverError::Cancelled`] if a unit is cancelled. A consumer may
/// already have seen a prefix of the superseded revision.
pub fn diagnostics_for_streaming<D>(
    db: &D,
    units: &[SourceFile],
    schedule: &Schedule,
    jobs: Jobs,
    on_report: impl FnMut(usize, &UnitReport),
) -> BatchResult
where
    D: Db + Clone + Send + 'static,
{
    diagnostics_for_streaming_at(
        db,
        units,
        schedule,
        jobs,
        AvailabilityLevel::FullSemantic,
        on_report,
    )
}

/// Stream the diagnostics the editor can compute at its current startup level.
///
/// # Errors
///
/// Returns a cancellation error when a unit is cancelled.
pub fn diagnostics_for_streaming_at<D>(
    db: &D,
    units: &[SourceFile],
    schedule: &Schedule,
    jobs: Jobs,
    level: AvailabilityLevel,
    mut on_report: impl FnMut(usize, &UnitReport),
) -> BatchResult
where
    D: Db + Clone + Send + 'static,
{
    if units.is_empty() {
        return Ok(Vec::new());
    }
    if level == AvailabilityLevel::FullSemantic && matches!(schedule, Schedule::LongestFirst) {
        return longest_first::diagnostics(db, units, jobs, None, on_report);
    }
    let order = schedule.order(units);
    let work_units: Arc<[SourceFile]> = units.into();
    let mut computed = vec![None; units.len()];
    fan_out(
        db,
        jobs,
        &order,
        move |db, &index| run_unit_at(db, work_units[index], level),
        |step, report| {
            let index = order[step];
            on_report(index, &report);
            computed[index] = Some(report);
        },
    )?;
    Ok(computed.into_iter().flatten().collect())
}

/// One step of a server-mode run, reported as it happens.
///
/// Units are named by their index in the batch, because a `SourceFile` handle
/// says nothing readable in a log.
#[derive(Copy, Clone)]
pub enum DriverEvent<'a> {
    /// The unit at this index finished on the round's revision, with this
    /// report.
    Finished(usize, &'a UnitReport),
    /// The unit at this index was cancelled by a newer revision.
    Cancelled(usize),
    /// A round ended with this many units cancelled, and the batch runs again
    /// on the next revision.
    Requeued {
        /// Units cancelled in the round that just ended.
        cancelled: usize,
    },
}

/// [`diagnostics_for`] for the server: a cancellation requeues the batch on
/// the next revision instead of abandoning it (REQ-9887).
///
/// `snapshot` hands out a database view on the latest revision, or `None`
/// when the request is no longer wanted, which ends the run with
/// [`DriverError::Cancelled`]. Each round runs every unit at `level`, and a
/// unit cancelled mid-round doesn't stop the others. `events` sees each
/// unit's outcome on the calling thread, in schedule order, as soon as every
/// unit scheduled before it is done, with the snapshot the round runs on, so
/// a caller renders a report on the revision that produced it. The round's
/// snapshot and every worker's handle drop before `snapshot` is asked for the
/// next one, so a write waiting on the old revision is never held up by the
/// run that waits for the new one.
///
/// When any unit was cancelled, the next round runs the whole batch again on
/// a fresh snapshot: the stages that finished come back as Salsa memo hits
/// wherever the edit didn't touch their inputs, so their work is kept without
/// the driver holding any result that could go stale. The result is the last
/// round's reports, in caller order, with that round's snapshot; an empty
/// batch takes one snapshot and runs no round.
///
/// # Errors
///
/// Returns [`DriverError::Cancelled`] when `snapshot` returns `None`.
pub fn diagnostics_resuming<D>(
    snapshot: impl FnMut() -> Option<D>,
    units: &[SourceFile],
    schedule: &Schedule,
    jobs: Jobs,
    level: AvailabilityLevel,
    events: impl FnMut(&D, DriverEvent<'_>),
) -> Result<Resumed<D>, DriverError>
where
    D: Db + Clone + Send + 'static,
{
    resume_with(snapshot, units, schedule, jobs, events, move |db, unit| {
        run_unit_at(db, unit, level)
    })
}

/// [`diagnostics_resuming`] using the caller’s unit analysis.
///
/// # Errors
/// Returns a cancellation when no newer snapshot is available.
pub fn resume_with<D>(
    mut snapshot: impl FnMut() -> Option<D>,
    units: &[SourceFile],
    schedule: &Schedule,
    jobs: Jobs,
    mut events: impl FnMut(&D, DriverEvent<'_>),
    run: impl Fn(&D, SourceFile) -> Result<UnitReport, DriverError> + Send + Sync + 'static,
) -> Result<Resumed<D>, DriverError>
where
    D: Db + Clone + Send + 'static,
{
    if units.is_empty() {
        let db = snapshot().ok_or(DriverError::Cancelled)?;
        return Ok(Resumed {
            db,
            reports: Vec::new(),
        });
    }
    let order = schedule.order(units);
    let work_units: Arc<[SourceFile]> = units.into();
    let run = Arc::new(run);
    loop {
        // Dropped at the end of a round that requeues, before the next one
        // asks for a snapshot of the newer revision.
        let db = snapshot().ok_or(DriverError::Cancelled)?;
        let mut computed: Vec<Option<UnitReport>> = vec![None; units.len()];
        let mut cancelled = 0;
        // A cancellation is a round event here, so siblings still run.
        fan_out(
            &db,
            jobs,
            &order,
            {
                let (run, units) = (run.clone(), work_units.clone());
                move |db, &index| Ok(run(db, units[index]))
            },
            |step, result| {
                let index = order[step];
                match result {
                    Ok(report) => {
                        events(&db, DriverEvent::Finished(index, &report));
                        computed[index] = Some(report);
                    }
                    Err(DriverError::Cancelled) => {
                        events(&db, DriverEvent::Cancelled(index));
                        cancelled += 1;
                    }
                }
            },
        )?;
        if cancelled == 0 {
            return Ok(Resumed {
                db,
                reports: computed.into_iter().flatten().collect(),
            });
        }
        events(&db, DriverEvent::Requeued { cancelled });
    }
}

/// Run on an owned pool with one parent-cloned handle per worker. The
/// atomic cursor keeps workers busy even for uneven body costs. Delivery
/// follows input order and runs on the caller, including in the serial path.
///
/// # Errors
/// Returns the error of a stopped worker.
pub fn fan_out<D, I, T>(
    db: &D,
    jobs: Jobs,
    items: &[I],
    work: impl Fn(&D, &I) -> Result<T, DriverError> + Send + Sync + 'static,
    mut deliver: impl FnMut(usize, T),
) -> Result<(), DriverError>
where
    D: Db + Clone + Send + 'static,
    I: Clone + Send + Sync + 'static,
    T: Send + 'static,
{
    let threads = jobs.threads().min(items.len());
    if let Some(pass) = pool::SharedPass::current(threads) {
        let items: Arc<[I]> = items.into();
        let mut ordered = InOrder::new(items.len());
        return pass.run(
            db,
            items.len(),
            move |db, step| Some(work(db, &items[step]).map(|value| (step, value))),
            |(step, value)| ordered.complete(step, value, &mut deliver),
        );
    }
    let mut ordered = InOrder::new(items.len());
    pool::run_owned(
        db,
        threads,
        items.len(),
        |db, step| Some(work(db, &items[step]).map(|value| (step, value))),
        |(step, value)| ordered.complete(step, value, &mut deliver),
    )
}

/// Results that finish in any order, delivered in the order of their steps.
struct InOrder<T> {
    ready: Vec<Option<T>>,
    /// The first step not yet delivered.
    next: usize,
}

impl<T> InOrder<T> {
    fn new(steps: usize) -> Self {
        Self {
            ready: (0..steps).map(|_| None).collect(),
            next: 0,
        }
    }

    /// Keep the value of `step`, then deliver every step in line.
    fn complete(&mut self, step: usize, value: T, deliver: &mut impl FnMut(usize, T)) {
        self.ready[step] = Some(value);
        while let Some(value) = self.ready.get_mut(self.next).and_then(Option::take) {
            deliver(self.next, value);
            self.next += 1;
        }
    }
}

/// One phase of the forcing pass, summed over every batch this process ran:
/// its wall time, in nanoseconds, and the work it counted.
struct PhaseTotal {
    nanos: AtomicU64,
    count: AtomicU64,
}

impl PhaseTotal {
    const fn new() -> Self {
        Self {
            nanos: AtomicU64::new(0),
            count: AtomicU64::new(0),
        }
    }
}

/// The serial pass lowering every body and sorting them by estimated cost;
/// it counts bodies.
static ESTIMATE: PhaseTotal = PhaseTotal::new();
/// The pass forcing every body's inference; it counts the passes run.
static FORCE: PhaseTotal = PhaseTotal::new();

fn record_phase(total: &PhaseTotal, elapsed: Duration, count: u64) {
    total.nanos.fetch_add(
        u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX),
        Ordering::Relaxed,
    );
    total.count.fetch_add(count, Ordering::Relaxed);
}

/// The tracing target of the batch phase reports, which `vlie check`
/// prints under `VLIE_PHASES=1`.
pub const PHASE_TARGET: &str = "vlie_phases";

/// What the longest-first scheduler measured across every batch.
///
/// Splitting `estimate` from `force` is what localized a parallel regression on
/// pmd to inference rather than to the cost model: the estimate pass is serial
/// and looked like an obvious Amdahl bottleneck, and measured 0.38 s against a
/// forcing phase that grew by four seconds. `cycle_initials` is there because
/// cross-thread cycle recovery is the one place a parallel run can differ from
/// a serial one in results rather than timing.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ForcingTotals {
    /// Wall time of the estimate passes: lowering every body and sorting the
    /// bodies by estimated cost.
    pub estimate: Duration,
    /// Bodies the estimate passes measured.
    pub bodies: u64,
    /// Wall time of body inference and file collection combined.
    pub force: Duration,
    /// Forcing passes that ran to the end, one per batch.
    pub passes: u64,
    /// Cycle fixpoint seeds Salsa forced in this process
    /// ([`vlie_inference_bodies::cycle_initials`]).
    pub cycle_initials: u64,
}

/// The forcing passes' totals so far in this process.
pub fn forcing_totals() -> ForcingTotals {
    ForcingTotals {
        estimate: Duration::from_nanos(ESTIMATE.nanos.load(Ordering::Relaxed)),
        bodies: ESTIMATE.count.load(Ordering::Relaxed),
        force: Duration::from_nanos(FORCE.nanos.load(Ordering::Relaxed)),
        passes: FORCE.count.load(Ordering::Relaxed),
        cycle_initials: vlie_inference_bodies::cycle_initials(),
    }
}

fn run_unit_at<D: Db + Clone + Send + 'static>(
    db: &D,
    unit: SourceFile,
    level: AvailabilityLevel,
) -> Result<UnitReport, DriverError> {
    unit::run_unit_with(db, unit, || {
        crate::compute_file_diagnostics(db, unit, level)
    })
}

/// A phase of the longest-first schedule that ran to its end.
#[derive(Copy, Clone)]
enum Phase {
    /// Lowering every body and sorting them by cost, which counts bodies.
    Estimate,
    /// Forcing every body and collecting every file, which counts passes.
    Force,
}

impl Phase {
    /// Add one run of the phase to the process totals and report it.
    fn record(self, elapsed: Duration, count: u64) {
        let (name, total, shown) = match self {
            Phase::Estimate => ("estimate", &ESTIMATE, count),
            // The report shows the cycle seeds so far, the one count here
            // that a parallel run can change.
            Phase::Force => ("analyze", &FORCE, vlie_inference_bodies::cycle_initials()),
        };
        record_phase(total, elapsed, count);
        tracing::info!(target: PHASE_TARGET, "  [phase] {name} {elapsed:?} n={shown}");
    }
}
