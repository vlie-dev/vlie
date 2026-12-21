// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Run each fixture on the analysis stack with a per-trial timeout (REQ-9431).

use std::time::Duration;

use libtest_mimic::{Failed, Trial};

const FIXTURE_LIMIT: Duration = Duration::from_secs(300);

/// One reusable worker thread sized with the analysis stack so the harness
/// avoids spawning and unmapping an OS thread per fixture.
type Job = Box<dyn FnOnce() -> Result<(), Failed> + Send + 'static>;
type JobOutcome = Result<Result<(), Failed>, Box<dyn std::any::Any + Send + 'static>>;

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
                    // The job owns its fixture and database. Neither is reused after a panic.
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

type WorkerSlot = std::cell::RefCell<Option<AnalysisWorker>>;

thread_local! {
    static WORKER: WorkerSlot = const { std::cell::RefCell::new(None) };
}

/// Runs a named fixture on the analysis stack with a five-minute deadline.
/// A panic or timeout fails this trial and leaves the runner free for the next one.
pub fn fixture_trial(
    name: String,
    check: impl FnOnce() -> Result<(), Failed> + Send + 'static,
) -> Trial {
    Trial::test(name, move || within_limit(FIXTURE_LIMIT, check))
}

fn within_limit(
    limit: Duration,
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
        match worker.outcomes.recv_timeout(limit) {
            Ok(outcome) => Ok(outcome),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Drop the channels so the hung worker can't poison the next
                // trial; the next trial spawns a fresh worker.
                *guard = None;
                Err(Failed::from(format!(
                    "the fixture ran past its limit of {limit:?}"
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
            // This is the outermost boundary of the fixture. The job and its
            // database have already been dropped, so report Salsa cancellation
            // as a failure of this trial. Its unwind bypasses the panic hook.
            let message = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .or_else(|| {
                    panic
                        .downcast_ref::<salsa::Cancelled>()
                        .map(|c| format!("a query was {c}"))
                })
                .unwrap_or_else(|| "the fixture panicked".to_owned());
            Err(Failed::from(message))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{FIXTURE_LIMIT, within_limit};

    #[test]
    fn a_timed_out_fixture_cannot_block_the_next_trial() {
        let (release, blocked) = mpsc::channel();
        let result = within_limit(Duration::ZERO, move || {
            blocked.recv().unwrap();
            Ok(())
        });
        assert!(result.is_err());
        // Keep the first job blocked until its replacement has returned.
        within_limit(FIXTURE_LIMIT, || Ok(())).unwrap();
        release.send(()).unwrap();
    }
}
