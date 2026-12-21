// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bounded execution for diagnostics and reachability fixtures (REQ-9431).

use std::time::Duration;

use libtest_mimic::Failed;

/// Match nextest's per-test time limit (REQ-9431).
const FIXTURE_LIMIT: Duration = Duration::from_secs(300);

type Job = Box<dyn FnOnce() -> Result<(), Failed> + Send + 'static>;
type JobOutcome = Result<Result<(), Failed>, Box<dyn std::any::Any + Send + 'static>>;

/// One reusable worker thread sized with the analysis stack so the harness
/// avoids spawning and unmapping an OS thread per fixture.
struct AnalysisWorker {
    jobs: std::sync::mpsc::SyncSender<Job>,
    outcomes: std::sync::mpsc::Receiver<JobOutcome>,
}

impl AnalysisWorker {
    fn spawn() -> Result<Self, Failed> {
        let (jobs_tx, jobs_rx) = std::sync::mpsc::sync_channel::<Job>(0);
        let (outcomes_tx, outcomes_rx) = std::sync::mpsc::sync_channel::<JobOutcome>(0);
        std::thread::Builder::new()
            .name("vlie-gold-worker".to_owned())
            .stack_size(vlie_common::depth::stack_size())
            .spawn(move || {
                while let Ok(job) = jobs_rx.recv() {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    if outcomes_tx.send(result).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| Failed::from(format!("could not start the fixture's thread: {e}")))?;
        Ok(Self {
            jobs: jobs_tx,
            outcomes: outcomes_rx,
        })
    }
}

thread_local! {
    static WORKER: std::cell::RefCell<Option<AnalysisWorker>> = const { std::cell::RefCell::new(None) };
}

/// Runs `check` on a reusable worker thread with the analysis stack, failing it
/// when it runs past [`FIXTURE_LIMIT`] or panics, so one hung fixture fails
/// by name and the rest of the run goes on. On timeout the hung worker is
/// abandoned and replaced on the next trial.
pub(super) fn within_limit(
    check: impl FnOnce() -> Result<(), Failed> + Send + 'static,
) -> Result<(), Failed> {
    let outcome = WORKER.with(|slot| -> Result<JobOutcome, Failed> {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            *guard = Some(AnalysisWorker::spawn()?);
        }
        let worker = guard
            .as_ref()
            .expect("invariant: worker initialized just above");
        if worker.jobs.send(Box::new(check)).is_err() {
            return Err(Failed::from("the fixture worker exited unexpectedly"));
        }
        match worker.outcomes.recv_timeout(FIXTURE_LIMIT) {
            Ok(outcome) => Ok(outcome),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Drop the channels so the hung worker can't poison the next
                // trial; the next trial spawns a fresh worker.
                *guard = None;
                Err(Failed::from(format!(
                    "the fixture ran past its limit of {FIXTURE_LIMIT:?}"
                )))
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                *guard = None;
                Err(Failed::from("the fixture worker disconnected"))
            }
        }
    })?;
    match outcome {
        Ok(result) => result,
        Err(panic) => {
            // Snapshot mismatches and Salsa cancellation unwind without a panic hook.
            let message = if vlie_gold::layer::is_expect_test_mismatch(&*panic) {
                "the gold file differs. See the diff above".to_owned()
            } else if let Some(cancelled) = panic.downcast_ref::<salsa::Cancelled>() {
                format!("a query was {cancelled}")
            } else {
                vlie_gold::layer::panic_payload_message(&*panic)
            };
            Err(Failed::from(message))
        }
    }
}
