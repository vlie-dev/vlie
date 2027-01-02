// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! [`Schedule::LongestFirst`](super::Schedule::LongestFirst): force function
//! bodies most expensive first, and collect each file the moment its last body
//! is forced.
//!
//! The unit of parallelism is the body, because `inference` is keyed on
//! `FunctionLoc`: a single generated file with thousands of bodies divides as
//! many ways as it has bodies, where file-level scheduling would leave one
//! worker on it while the rest idle.
//!
//! Forcing and collection share one pool and one work list, with no barrier
//! between them. Each file keeps a counter of its bodies still to force; the
//! worker whose decrement takes it to zero collects that file at once. A
//! barrier would idle every worker behind the slowest body before collecting
//! anything, and would let the bounded memos of a file forced early be evicted
//! before its collection read them. Collecting on the worker that forced the
//! last body reads them while they are still hot.

pub mod plan;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use vlie_hir_queries::FunctionLoc;
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

use self::plan::{Plan, Slot, Task, file_bodies};
use super::costs::{CostKey, CostLedger};
use super::pool::{SharedPass, run_owned};
use super::unit::mark_unit_panicked;
use super::{
    BatchResult, DriverError, Jobs, Phase, UnitReport, Unwound, catch_unit, log_panic, run_unit,
};

/// Every report for `units` under the longest-first schedule, delivered to
/// `on_report` on the calling thread in caller order.
///
/// With a `ledger` the work list follows the costs it recalls, and the costs
/// this batch measures are recorded into it once the batch has finished.
pub(super) fn diagnostics<D>(
    db: &D,
    units: &[SourceFile],
    jobs: Jobs,
    ledger: Option<&dyn CostLedger>,
    on_report: impl FnMut(usize, &UnitReport),
) -> BatchResult
where
    D: Db + Clone + Send + 'static,
{
    let plan = Arc::new(Plan::estimate(
        db,
        units,
        |unit| {
            let level =
                crate::composition::file_availability(db, unit, AvailabilityLevel::FullSemantic);
            if level == AvailabilityLevel::FullSemantic {
                file_bodies(db, unit)
            } else {
                Vec::new()
            }
        },
        ledger,
    )?);
    let meter = Arc::new(Meter::new(&plan));
    let started = Instant::now();
    let reports = if let Some(pass) = SharedPass::current(jobs.threads().min(plan.steps())) {
        let work = Work::new(
            plan.clone(),
            meter.clone(),
            |db: &D, _: SourceFile, func: FunctionLoc<'_>| {
                vlie_inference_bodies::inference(db, func);
            },
            run_unit,
        );
        let mut delivery = Delivery::new(&plan);
        let mut on_report = on_report;
        pass.run(
            db,
            plan.steps(),
            move |db, step| work.plan.task(step).and_then(|task| work.run(db, task)),
            |(slot, report)| delivery.complete(slot, report, &mut on_report),
        )
        .map(|()| delivery.finish())
    } else {
        run(
            db,
            &plan,
            &meter,
            jobs,
            |db, _, func| {
                vlie_inference_bodies::inference(db, func);
            },
            run_unit,
            on_report,
        )
    };
    let reports = reports?;
    Phase::Force.record(started.elapsed(), 1);
    if let Some(ledger) = ledger {
        ledger.record(&meter.measured(db, &plan, &reports));
    }
    Ok(reports)
}

/// What a batch measures while it runs: each body's inference wall time under
/// its ledger name, and each file's bodies' time summed.
pub struct Meter {
    bodies: Mutex<Vec<(CostKey, Duration)>>,
    /// Nanoseconds of body forcing per slot.
    forced: Box<[AtomicU64]>,
    /// Whether forcing a body of each slot panicked, which leaves the sum of
    /// the others short of the file's cost.
    unreliable: Box<[AtomicBool]>,
}

impl Meter {
    /// An empty meter for this batch plan.
    pub fn new(plan: &Plan) -> Self {
        Meter {
            bodies: Mutex::new(Vec::new()),
            forced: plan.slots.iter().map(|_| AtomicU64::new(0)).collect(),
            unreliable: plan.slots.iter().map(|_| AtomicBool::new(false)).collect(),
        }
    }

    /// Note that forcing a body of `slot` panicked.
    fn failed(&self, slot: usize) {
        self.unreliable[slot].store(true, Ordering::Relaxed);
    }

    /// Note that forcing `body` took `elapsed`.
    fn forced(&self, body: &plan::Body, elapsed: Duration) {
        let nanos = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        self.forced[body.slot].fetch_add(nanos, Ordering::Relaxed);
        if let Some(key) = body.key {
            self.bodies.lock().push((key, elapsed));
        }
    }

    /// Every cost the finished batch measured: its bodies', and each file's,
    /// which is its bodies' forcing plus its collection. A file whose costing,
    /// forcing or collection panicked has no cost: what it took is the time to
    /// the panic, not the file's.
    pub fn measured(
        &self,
        db: &dyn Db,
        plan: &Plan,
        reports: &[UnitReport],
    ) -> Vec<(CostKey, Duration)> {
        let mut measured = self.bodies.lock().clone();
        for (slot, file) in plan.slots.iter().enumerate() {
            let hash = file.unit.content_hash(db);
            let Some(report) = file.indices.first().and_then(|&index| reports.get(index)) else {
                continue;
            };
            if plan.panicked[slot]
                || self.unreliable[slot].load(Ordering::Relaxed)
                || report.partial
                || hash.is_unknown()
            {
                continue;
            }
            let forced = Duration::from_nanos(self.forced[slot].load(Ordering::Relaxed));
            measured.push((CostKey::File(hash), forced + report.elapsed));
        }
        measured
    }
}

/// The work a batch shares across workers: the plan, each slot's count of
/// bodies still to force and whether its analysis panicked, and what forcing
/// and collecting mean.
struct Work<P, M, F, C> {
    plan: P,
    meter: M,
    /// Atomic because the body that empties a slot can finish on any worker.
    outstanding: Box<[AtomicUsize]>,
    force: F,
    collect: C,
}

/// A finished slot's report, or the cancellation that abandons the batch.
type Completion = Result<(usize, UnitReport), DriverError>;

impl<P: std::borrow::Borrow<Plan>, M: std::borrow::Borrow<Meter>, F, C> Work<P, M, F, C> {
    fn new(plan: P, meter: M, force: F, collect: C) -> Self {
        let outstanding = plan
            .borrow()
            .counts
            .iter()
            .map(|&n| AtomicUsize::new(n))
            .collect();
        Work {
            plan,
            meter,
            outstanding,
            force,
            collect,
        }
    }

    /// Run `task` and the collection it completes, if any.
    ///
    /// A body whose forcing panics still counts as forced, so the counter
    /// never strands its file. Collect the file even when costing or forcing
    /// failed, so its independent diagnostic stages can still contribute.
    /// A cancellation returns at once and abandons the batch.
    fn run<D>(&self, db: &D, task: Task<'_>) -> Option<Completion>
    where
        D: Db,
        F: Fn(&D, SourceFile, FunctionLoc<'_>),
        C: Fn(&D, SourceFile) -> Result<UnitReport, DriverError>,
    {
        let plan = self.plan.borrow();
        let meter = self.meter.borrow();
        let slot = match task {
            Task::Force(body) => {
                let unit = plan.slots[body.slot].unit;
                let started = Instant::now();
                match catch_unit(db, || (self.force)(db, unit, body.func.locate(db))) {
                    Ok(()) => meter.forced(body, started.elapsed()),
                    Err(Unwound::Cancelled(_)) => return Some(Err(DriverError::Cancelled)),
                    Err(Unwound::Panicked(message)) => {
                        if let Err(cancelled) = log_panic(db, unit, "forcing", &message) {
                            return Some(Err(cancelled));
                        }
                        // Relaxed: the decrement below releases it to the
                        // worker that empties the slot.
                        meter.failed(body.slot);
                    }
                }
                // AcqRel makes the one worker that sees 1 here observe every
                // other worker's forcing of this file's bodies, and the marks
                // they left, as done.
                if self.outstanding[body.slot].fetch_sub(1, Ordering::AcqRel) != 1 {
                    return None;
                }
                body.slot
            }
            Task::Collect(slot) => slot,
        };
        let unit = plan.slots[slot].unit;
        Some((self.collect)(db, unit).and_then(|mut report| {
            let preparation_failed =
                plan.panicked[slot] || meter.unreliable[slot].load(Ordering::Relaxed);
            if preparation_failed && !report.partial {
                mark_unit_panicked(db, &mut report)?;
            }
            Ok((slot, report))
        }))
    }
}

/// Reports waiting to be delivered in caller order.
///
/// Files finish in work-list order, not caller order, on one thread as on a
/// pool: a body-less file at index 0 is collected last. A finished report
/// waits here until every index before it is delivered.
struct Delivery<'p> {
    slots: &'p [Slot],
    ready: Vec<Option<UnitReport>>,
    /// The first caller index not yet delivered.
    next: usize,
}

impl<'p> Delivery<'p> {
    fn new(plan: &'p Plan) -> Self {
        Delivery {
            slots: &plan.slots,
            ready: vec![None; plan.len],
            next: 0,
        }
    }

    /// File `slot`'s report under each of its indices, then deliver every
    /// contiguous index from the first undelivered one.
    fn complete(
        &mut self,
        slot: usize,
        report: UnitReport,
        deliver: &mut impl FnMut(usize, &UnitReport),
    ) {
        if let Some((&first, repeated)) = self.slots[slot].indices.split_first() {
            for &index in repeated {
                self.ready[index] = Some(report.clone());
            }
            self.ready[first] = Some(report);
        }
        while let Some(Some(report)) = self.ready.get(self.next) {
            deliver(self.next, report);
            self.next += 1;
        }
    }

    /// Every report, in caller order.
    fn finish(self) -> Vec<UnitReport> {
        self.ready.into_iter().flatten().collect()
    }
}

/// Run `plan`, forcing bodies with `force` and collecting files with
/// `collect`, and deliver each report on the calling thread in caller order.
///
/// The caller supplies body forcing and file collection.
///
/// # Errors
/// Returns a cancellation if the batch becomes stale.
pub fn run<D, F, C>(
    db: &D,
    plan: &Plan,
    meter: &Meter,
    jobs: Jobs,
    force: F,
    collect: C,
    mut deliver: impl FnMut(usize, &UnitReport),
) -> BatchResult
where
    D: Db + Clone + Send + 'static,
    F: Fn(&D, SourceFile, FunctionLoc<'_>) + Sync,
    C: Fn(&D, SourceFile) -> Result<UnitReport, DriverError> + Sync,
{
    let work = Work::new(plan, meter, force, collect);
    let mut delivery = Delivery::new(plan);
    // Sized by tasks, not files: one file with many bodies uses every worker.
    run_owned(
        db,
        jobs.threads(),
        plan.steps(),
        |db, step| plan.task(step).and_then(|task| work.run(db, task)),
        |(slot, report)| delivery.complete(slot, report, &mut deliver),
    )?;
    Ok(delivery.finish())
}
