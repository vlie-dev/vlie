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

mod plan;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use vlie_hir::FunctionLoc;
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

use self::plan::{Plan, Slot, Task, file_bodies};
use super::costs::{CostKey, CostLedger};
use super::unit::mark_unit_panicked;
use super::{
    BatchResult, DriverError, Jobs, UnitReport, Unwound, analysis_pool, catch_unit, log_panic,
    report_phase, run_unit,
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
            let level = crate::file_availability(db, unit, AvailabilityLevel::FullSemantic);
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
    let reports =
        if let Some(pass) = super::pool::SharedPass::current(jobs.threads().min(plan.steps())) {
            let work = Work::new(
                plan.clone(),
                meter.clone(),
                |db: &D, _: SourceFile, func: FunctionLoc<'_>| {
                    vlie_infer::inference(db, func);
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
                    vlie_infer::inference(db, func);
                },
                run_unit,
                on_report,
            )
        };
    report_phase(
        "analyze",
        started.elapsed(),
        vlie_infer::cycle_initials() as usize,
    );
    if let (Some(ledger), Ok(reports)) = (ledger, &reports) {
        ledger.record(&meter.measured(db, &plan, reports));
    }
    reports
}

/// What a batch measures while it runs: each body's inference wall time under
/// its ledger name, and each file's bodies' time summed.
struct Meter {
    bodies: Mutex<Vec<(CostKey, Duration)>>,
    /// Nanoseconds of body forcing per slot.
    forced: Box<[AtomicU64]>,
    /// Whether forcing a body of each slot panicked, which leaves the sum of
    /// the others short of the file's cost.
    unreliable: Box<[AtomicBool]>,
}

impl Meter {
    fn new(plan: &Plan) -> Self {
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
    fn measured(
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
        if let Some((&first, rest)) = self.slots[slot].indices.split_first() {
            for &index in rest {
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

/// Raises the stop flag when the coordinator leaves, however it leaves: a
/// cancellation, a finished batch, or the delivery callback unwinding.
struct StopOnDrop<'a>(&'a AtomicBool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Run `plan`, forcing bodies with `force` and collecting files with
/// `collect`, and deliver each report on the calling thread in caller order.
///
/// `force` and `collect` are parameters so a test can observe and stall them;
/// the batch passes inference and [`run_unit`].
fn run<D, F, C>(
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
    let threads = jobs.threads().min(plan.steps());
    let pool = if threads > 1 {
        analysis_pool(threads)
    } else {
        None
    };
    let Some(pool) = pool else {
        let mut step = 0;
        while let Some(task) = plan.task(step) {
            if let Some(done) = work.run(db, task) {
                let (slot, report) = done?;
                delivery.complete(slot, report, &mut deliver);
            }
            step += 1;
        }
        return Ok(delivery.finish());
    };

    let handles: Vec<D> = (0..threads).map(|_| db.clone()).collect();
    let cursor = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (work, cursor, stop) = (&work, &cursor, &stop);
    // The coordinator stays on the caller's thread, so the delivery callback
    // need not be Send and runs where the caller expects it.
    let parent = super::worker_trace_context();
    pool.in_place_scope(move |scope| {
        // A full channel means the callback is behind; a worker that finished
        // a file waits for it rather than buffering reports without bound.
        let (sender, receiver) = std::sync::mpsc::sync_channel::<Completion>(threads);
        for worker in handles {
            let sender = sender.clone();
            let work_on_thread = super::carry_worker(parent.clone(), move || {
                while !stop.load(Ordering::Relaxed) {
                    let step = cursor.fetch_add(1, Ordering::Relaxed);
                    let Some(task) = plan.task(step) else {
                        break;
                    };
                    let Some(done) = work.run(&worker, task) else {
                        continue;
                    };
                    if done.is_err() {
                        stop.store(true, Ordering::Relaxed);
                    }
                    if sender.send(done).is_err() {
                        break;
                    }
                }
            });
            scope.spawn(move |_| work_on_thread());
        }
        drop(sender);
        let _stop = StopOnDrop(stop);
        for done in receiver {
            let (slot, report) = done?;
            delivery.complete(slot, report, &mut deliver);
        }
        Ok(delivery.finish())
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use parking_lot::{Condvar, Mutex};

    use smol_str::SmolStr;
    use vlie_salsa::TestDb;

    use super::super::unit::{PANIC_SUMMARY, run_unit_with};
    use super::*;

    /// Long enough that only a missing worker reaches it.
    const LATCH_TIMEOUT: Duration = Duration::from_secs(5);

    fn files(sources: &[&str]) -> (TestDb, Vec<SourceFile>) {
        let mut db = TestDb::new();
        let units = sources.iter().map(|src| db.add_java(src).0).collect();
        // An unsealed workspace analyzes every file clean, which would let the
        // assertions below pass by comparing empty lists.
        db.seal_workspace();
        (db, units)
    }

    fn plan_of(db: &TestDb, units: &[SourceFile]) -> Plan {
        Plan::estimate(db.db(), units, |unit| file_bodies(db.db(), unit), None).unwrap()
    }

    fn render(reports: &[UnitReport]) -> Vec<Vec<String>> {
        reports
            .iter()
            .map(|r| r.diagnostics.iter().map(|d| format!("{d:?}")).collect())
            .collect()
    }

    /// Whether `report` is one internal error and nothing else.
    fn is_internal_error(report: &UnitReport) -> bool {
        matches!(
            &report.diagnostics[..],
            [only] if only.kind == vlie_common::DiagnosticKind::JInternalError
                && only.args.get(1).map(SmolStr::as_str) == Some(PANIC_SUMMARY)
        )
    }

    /// REQ-7385: the schedule `vlie check` runs forces and collects on at
    /// most `jobs` workers named `vlie-analysis-{i}`, and `Jobs::Serial` runs
    /// on the calling thread.
    #[test]
    fn analysis_workers_never_exceed_jobs() {
        let caller = std::thread::current().id();
        for (jobs, count, threads) in [
            (Jobs::Serial, 4, 1),
            (Jobs::pool(2), 6, 2),
            (Jobs::pool(4), 12, 4),
            (Jobs::pool(8), 3, 3),
        ] {
            let sources: Vec<String> = (0..count)
                .map(|i| format!("interface F{i} {{ default int f() {{ return {i}; }} }}"))
                .collect();
            let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
            let (db, units) = files(&sources);
            let plan = plan_of(&db, &units);
            // Every forced body waits for `threads` callers at once, so the
            // pool provably reaches its width and `peak` shows any excess.
            let rendezvous = std::sync::Barrier::new(threads);
            let (active, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
            let seen = Mutex::new(Vec::new());
            let observe = || {
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                let thread = std::thread::current();
                let worker = (
                    thread.id() == caller,
                    thread.name().unwrap_or_default().to_owned(),
                );
                let mut seen = seen.lock();
                if !seen.contains(&worker) {
                    seen.push(worker);
                }
            };
            run(
                db.db(),
                &plan,
                &Meter::new(&plan),
                jobs,
                |db, _, func| {
                    observe();
                    rendezvous.wait();
                    vlie_infer::inference(db, func);
                    active.fetch_sub(1, Ordering::SeqCst);
                },
                |db, unit| {
                    observe();
                    let report = run_unit(db, unit);
                    active.fetch_sub(1, Ordering::SeqCst);
                    report
                },
                |_, _| {},
            )
            .unwrap();

            assert_eq!(peak.load(Ordering::SeqCst), threads, "{jobs:?}");
            let seen = seen.into_inner();
            assert_eq!(seen.len(), threads, "{jobs:?}: {seen:?}");
            assert!(
                seen.iter().all(|(on_caller, name)| if threads == 1 {
                    *on_caller
                } else {
                    !on_caller && name.starts_with("vlie-analysis-")
                }),
                "{jobs:?}: {seen:?}"
            );
        }
    }

    /// No barrier between forcing and collection: files whose bodies are
    /// done are collected while another file's body is still forcing, and
    /// reports still come back in caller order.
    #[test]
    fn a_file_is_collected_while_another_files_body_is_still_forcing() {
        let (db, units) = files(&[
            concat!(
                "interface Heavy { default int h(int a) { ",
                "int b = a + 1; int c = b * 2; return a + b + c; } }"
            ),
            "interface Light { default int l() { return 1; } }",
            "interface Empty {}",
        ]);
        let (heavy, light, empty) = (units[0], units[1], units[2]);
        let plan = plan_of(&db, &units);
        assert_eq!(plan.counts, [1, 1, 0]);
        assert_eq!(
            plan.bodies[0].slot, 0,
            "the heavy body must be claimed first"
        );

        let collected = Mutex::new(Vec::new());
        let changed = Condvar::new();
        let mut delivered = Vec::new();
        let reports = run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            Jobs::pool(2),
            |db, unit, func| {
                if unit == heavy {
                    let mut guard = collected.lock();
                    changed.wait_while_for(&mut guard, |done| done.len() < 2, LATCH_TIMEOUT);
                    // Release the latch before a tracked function runs.
                    drop(guard);
                }
                vlie_infer::inference(db, func);
            },
            |db, unit| {
                let report = run_unit(db, unit);
                collected.lock().push(unit);
                changed.notify_all();
                report
            },
            |index, _| delivered.push(index),
        )
        .unwrap();

        let collected = collected.into_inner();
        assert!(
            collected == [light, empty, heavy],
            "light and empty files must be collected before the heavy body finishes"
        );
        assert_eq!(delivered, [0, 1, 2]);
        assert!(reports.iter().map(|r| r.unit).eq(units.iter().copied()));
    }

    /// Serially too, a file is collected the moment its last body is
    /// forced, and a report waits for every index before it: the body-less
    /// file at index 0 is collected last, so nothing is delivered until it
    /// is, then everything at once, in caller order.
    #[test]
    fn serial_collection_is_immediate_and_delivery_waits_for_caller_order() {
        let (db, units) = files(&[
            "interface Empty {}",
            "interface One { default int f() { return 1; } }",
        ]);
        let plan = plan_of(&db, &units);
        let events = Mutex::new(Vec::new());
        run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            Jobs::Serial,
            |db, _, func| {
                vlie_infer::inference(db, func);
            },
            |db, unit| {
                let index = units.iter().position(|&u| u == unit).unwrap();
                events.lock().push(format!("collect {index}"));
                run_unit(db, unit)
            },
            |index, _| events.lock().push(format!("deliver {index}")),
        )
        .unwrap();
        assert_eq!(
            events.into_inner(),
            ["collect 1", "collect 0", "deliver 0", "deliver 1"]
        );
    }

    /// A one-file batch is sized by its bodies, so two bodies of one file
    /// force at the same time, and the file is collected once, after both.
    #[test]
    fn one_file_forces_its_bodies_in_parallel_and_collects_once() {
        let (db, units) = files(&[
            "interface Two { default int a() { return 1; } default int b() { return 2; } }",
        ]);
        let plan = plan_of(&db, &units);
        assert_eq!(plan.counts, [2]);

        let arrived = Mutex::new(0_usize);
        let all_in = Condvar::new();
        let met = AtomicUsize::new(0);
        let collections = Mutex::new(Vec::new());
        let reports = run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            Jobs::pool(2),
            |db, _, func| {
                let mut count = arrived.lock();
                *count += 1;
                all_in.notify_all();
                let waited = all_in.wait_while_for(&mut count, |count| *count < 2, LATCH_TIMEOUT);
                if !waited.timed_out() {
                    met.fetch_add(1, Ordering::SeqCst);
                }
                drop(count);
                vlie_infer::inference(db, func);
            },
            |db, unit| {
                collections.lock().push(met.load(Ordering::SeqCst));
                run_unit(db, unit)
            },
            |_, _| {},
        )
        .unwrap();

        assert_eq!(
            met.load(Ordering::SeqCst),
            2,
            "both bodies must force at once"
        );
        assert_eq!(collections.into_inner(), [2]);
        assert_eq!(reports.len(), 1);
    }

    /// A panic that happens once, while costing one file and while forcing
    /// another's body, is reported for that file even though collecting it
    /// again would succeed, and every sibling keeps its own diagnostics.
    #[test]
    fn a_one_time_panic_is_reported_even_when_a_retry_would_succeed() {
        let (db, units) = files(&[
            "interface Bad { default int f() { return true; } }",
            "interface Uncosted { default void g() { undefined(); } }",
            "interface Good { default void h() { undefined(); } }",
        ]);
        let (bad, uncosted) = (units[0], units[1]);
        for jobs in [Jobs::Serial, Jobs::pool(2)] {
            let costing_broke = AtomicBool::new(false);
            let plan = Plan::estimate(
                db.db(),
                &units,
                |unit| {
                    if unit == uncosted && !costing_broke.swap(true, Ordering::SeqCst) {
                        panic!("costing broke");
                    }
                    file_bodies(db.db(), unit)
                },
                None,
            )
            .unwrap();
            assert_eq!(plan.counts, [1, 0, 1]);

            let forcing_broke = AtomicBool::new(false);
            let reports = run(
                db.db(),
                &plan,
                &Meter::new(&plan),
                jobs,
                |db, unit, func| {
                    if unit == bad && !forcing_broke.swap(true, Ordering::SeqCst) {
                        panic!("inference broke");
                    }
                    vlie_infer::inference(db, func);
                },
                run_unit,
                |_, _| {},
            )
            .unwrap();

            assert!(reports.iter().map(|r| r.unit).eq(units.iter().copied()));
            for (report, healthy_code) in reports.iter().zip(["J08001", "J06005"]) {
                assert!(report.partial);
                let mut codes: Vec<_> = report.diagnostics.iter().map(|d| d.code()).collect();
                codes.sort_unstable();
                assert_eq!(codes, [healthy_code, "J90001"]);
            }
            assert!(!reports[2].diagnostics.is_empty());
            assert!(!reports[2].partial);
        }
    }

    /// A file whose forcing or collection panicked records no file cost, since
    /// what it took is the time to the panic; its sibling that finished does,
    /// and so do the bodies that were forced.
    #[test]
    fn a_panicked_file_records_no_file_cost() {
        use super::super::costs::MemoryCosts;

        let (db, units) = files(&[
            "interface ForcePanic { default int f() { return 1; } }",
            "interface CollectPanic { default int g() { return 2; } }",
            "interface Fine { default int h() { return 3; } }",
        ]);
        let (forced, collected, fine) = (units[0], units[1], units[2]);
        let plan = plan_of(&db, &units);
        for jobs in [Jobs::Serial, Jobs::pool(2)] {
            let meter = Meter::new(&plan);
            let reports = run(
                db.db(),
                &plan,
                &meter,
                jobs,
                |db, unit, func| {
                    if unit == forced {
                        panic!("inference broke");
                    }
                    vlie_infer::inference(db, func);
                },
                |db, unit| {
                    run_unit_with(db, unit, || {
                        if unit == collected {
                            panic!("collection broke");
                        }
                        crate::compute_file_diagnostics(
                            db,
                            unit,
                            vlie_salsa::AvailabilityLevel::FullSemantic,
                        )
                    })
                },
                |_, _| {},
            )
            .unwrap();
            assert!(is_internal_error(&reports[0]));
            assert!(is_internal_error(&reports[1]));

            let ledger = MemoryCosts::default();
            ledger.record(&meter.measured(db.db(), &plan, &reports));
            let recorded = |unit: SourceFile| {
                let hash = unit.content_hash(db.db());
                ledger.0.lock().contains_key(&CostKey::File(hash))
            };
            assert!(!recorded(forced), "a forcing panic records no file cost");
            assert!(
                !recorded(collected),
                "a collection panic records no file cost"
            );
            assert!(recorded(fine));
        }
    }

    /// Two bodies of one file that read one failing query: the worker that
    /// runs the query unwinds with its panic, and the other, blocked on it,
    /// with `PropagatedPanic`. Which body is which depends on the schedule,
    /// so both orders, serially and on a pool, must report the same bytes.
    #[test]
    fn a_shared_failure_reports_the_same_whichever_body_owns_the_query() {
        let (db, units) = files(&[concat!(
            "interface Two { default int big(int a) { int b = a + 1; return a + b; } ",
            "default int small() { return 1; } }"
        )]);
        let plan = plan_of(&db, &units);
        let first = plan.bodies[0].func.locate(db.db());
        let mut seen = Vec::new();
        for first_owns in [true, false] {
            for jobs in [Jobs::Serial, Jobs::pool(2)] {
                let reports = run(
                    db.db(),
                    &plan,
                    &Meter::new(&plan),
                    jobs,
                    |_, _, func| {
                        if (func == first) == first_owns {
                            panic!("the shared query broke");
                        }
                        std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic));
                    },
                    run_unit,
                    |_, _| {},
                )
                .unwrap();
                assert!(is_internal_error(&reports[0]));
                seen.push(render(&reports));
            }
        }
        assert!(seen.windows(2).all(|pair| pair[0] == pair[1]), "{seen:?}");
    }

    /// A cancellation while forcing abandons the whole batch, serially and
    /// on a pool.
    #[test]
    fn a_cancelled_body_abandons_the_batch() {
        let (db, units) = files(&[
            "class A { int a() { return 1; } }",
            "class B { int b() { return 2; } }",
        ]);
        let plan = plan_of(&db, &units);
        for jobs in [Jobs::Serial, Jobs::pool(2)] {
            let result = run(
                db.db(),
                &plan,
                &Meter::new(&plan),
                jobs,
                |_, unit, _| {
                    if unit == units[1] {
                        std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
                    }
                },
                run_unit,
                |_, _| {},
            );
            assert!(matches!(result, Err(DriverError::Cancelled)));
        }
    }

    /// Interrupting the finite call cancels the cloned database a driver
    /// uses while it is forcing a body, and stops the entire batch.
    #[test]
    fn an_interrupted_call_cancels_the_workers() {
        use salsa::Database as _;
        let (mut db, units) = files(&[
            "class A { int a() { return 1; } }",
            "class B { int b() { return 2; } }",
        ]);
        let call = Arc::new(vlie_salsa::CallCancellation::default());
        db.db_mut().set_call(Some(call.clone()));
        let plan = plan_of(&db, &units);
        let result = run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            Jobs::pool(2),
            |worker, _, _| {
                call.cancel();
                assert!(worker.call_cancelled());
                assert!(worker.cancellation_token().is_cancelled());
                worker.unwind_if_revision_cancelled();
            },
            run_unit,
            |_, _| {},
        );
        assert!(matches!(result, Err(DriverError::Cancelled)));
        assert!(call.finish());
    }

    /// A cancellation while collecting a file abandons the batch, serially
    /// and on a pool, and delivers nothing past it.
    #[test]
    fn a_cancelled_collection_abandons_the_batch() {
        let (db, units) = files(&[
            "class A { int a() { return 1; } }",
            "class B { int b() { return 2; } }",
            "class C {}",
        ]);
        let plan = plan_of(&db, &units);
        for jobs in [Jobs::Serial, Jobs::pool(2)] {
            let mut delivered = Vec::new();
            let result = run(
                db.db(),
                &plan,
                &Meter::new(&plan),
                jobs,
                |db, _, func| {
                    vlie_infer::inference(db, func);
                },
                |db, unit| {
                    run_unit_with(db, unit, || {
                        if unit == units[0] {
                            std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
                        }
                        crate::compute_file_diagnostics(
                            db,
                            unit,
                            vlie_salsa::AvailabilityLevel::FullSemantic,
                        )
                    })
                },
                |index, _| delivered.push(index),
            );
            assert!(matches!(result, Err(DriverError::Cancelled)));
            assert!(
                delivered.is_empty(),
                "nothing follows the cancelled first file"
            );
        }
    }

    /// A delivery callback that unwinds while workers still have reports
    /// to send stops the batch: the coordinator drops the receiver and
    /// raises the stop flag, so every worker blocked on the bounded channel
    /// or claiming work exits, and the unwind reaches the caller.
    #[test]
    fn an_unwinding_callback_releases_every_worker() {
        let sources: Vec<String> = (0..16)
            .map(|i| format!("interface F{i} {{ default int f() {{ return {i}; }} }}"))
            .collect();
        let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
        let (db, units) = files(&sources);
        let plan = plan_of(&db, &units);
        let collected = AtomicUsize::new(0);
        // `AssertUnwindSafe`: after the unwind the test reads only the
        // counter, an atomic every write leaves whole, and drops the
        // database, whose Salsa state survives an unwind through a query.
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run(
                db.db(),
                &plan,
                &Meter::new(&plan),
                Jobs::pool(2),
                |db, _, func| {
                    vlie_infer::inference(db, func);
                },
                |db, unit| {
                    collected.fetch_add(1, Ordering::SeqCst);
                    run_unit(db, unit)
                },
                |_, _| panic!("callback broke"),
            )
        }));
        let Err(payload) = unwound else {
            panic!("the callback's panic must reach the caller");
        };
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"callback broke"));
        assert!(collected.load(Ordering::SeqCst) <= units.len());
    }

    /// A file named twice is costed and collected once and reported at
    /// both of its indices.
    #[test]
    fn a_repeated_file_is_collected_once_and_reported_at_each_index() {
        let (db, units) = files(&["class A { void f() { undefined(); } }", "class B {}"]);
        let batch = [units[0], units[1], units[0]];
        let plan = plan_of(&db, &batch);

        for jobs in [Jobs::Serial, Jobs::pool(2)] {
            let collections = AtomicUsize::new(0);
            let mut delivered = Vec::new();
            let reports = run(
                db.db(),
                &plan,
                &Meter::new(&plan),
                jobs,
                |db, _, func| {
                    vlie_infer::inference(db, func);
                },
                |db, unit| {
                    collections.fetch_add(1, Ordering::SeqCst);
                    run_unit(db, unit)
                },
                |index, _| delivered.push(index),
            )
            .unwrap();
            assert_eq!(collections.load(Ordering::SeqCst), 2);
            assert_eq!(delivered, [0, 1, 2]);
            assert!(reports.iter().map(|r| r.unit).eq(batch.iter().copied()));
            assert!(Arc::ptr_eq(
                &reports[0].diagnostics,
                &reports[2].diagnostics
            ));
        }
    }
}
