// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Run each fixture on the analysis stack with a per-trial timeout (REQ-9431).

use std::time::Duration;

use libtest_mimic::{Failed, Trial};

use crate::unwind;

const FIXTURE_LIMIT: Duration = Duration::from_secs(30 * 60);

/// One reusable worker thread sized with the analysis stack so the harness
/// avoids spawning and unmapping an OS thread per fixture.
type Job = Box<dyn FnOnce() -> Result<(), Failed> + Send + 'static>;

struct AnalysisWorker {
    jobs: std::sync::mpsc::SyncSender<Job>,
    outcomes: std::sync::mpsc::Receiver<Result<(), Failed>>,
}

impl AnalysisWorker {
    fn spawn() -> Result<Self, Failed> {
        unwind::record_panics();
        let (jobs_tx, jobs_rx) = std::sync::mpsc::sync_channel::<Job>(0);
        let (outcomes_tx, outcomes_rx) = std::sync::mpsc::sync_channel::<Result<(), Failed>>(0);
        std::thread::Builder::new()
            .name("vlie-gold-worker".to_owned())
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn(move || {
                while let Ok(job) = jobs_rx.recv() {
                    // The job owns its fixture and database. Neither is reused after a panic.
                    // This is the outermost boundary of the fixture, so Salsa's
                    // cancellation is a failure of this trial too.
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                        .unwrap_or_else(|unwound| {
                            Err(Failed::from(unwind::describe("the fixture", &*unwound)))
                        });
                    if outcomes_tx.send(outcome).is_err() {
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
    WORKER.with(|slot| {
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
            Ok(outcome) => outcome,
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
    })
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

    fn failure(check: impl FnOnce() -> Result<(), super::Failed> + Send + 'static) -> String {
        let failed = within_limit(FIXTURE_LIMIT, check).unwrap_err();
        failed.message().unwrap().to_owned()
    }

    #[test]
    fn a_panic_is_reported_with_its_message_and_place() {
        let line = line!() + 1;
        let formatted = failure(|| panic!("no type for {}", "x"));
        let place = format!("the fixture panicked at {}:{line}:", file!());
        assert!(formatted.starts_with(&place), "{formatted}");
        assert!(formatted.ends_with(":\nno type for x"), "{formatted}");

        assert!(failure(|| panic!("no type")).ends_with(":\nno type"));
    }

    #[test]
    fn a_gold_mismatch_is_no_panic() {
        // The place of an earlier panic on the worker says nothing of it.
        failure(|| panic!("no type"));
        let message = failure(|| std::panic::resume_unwind(Box::new(())));
        assert_eq!(message, "the gold file differs; its diff is printed above");
    }

    #[test]
    fn an_unwind_past_the_panic_hook_has_no_place() {
        failure(|| panic!("no type"));
        let message = failure(|| std::panic::resume_unwind(Box::new("cancelled")));
        assert_eq!(message, "the fixture panicked: cancelled");
        let message = failure(|| std::panic::resume_unwind(Box::new(42_u32)));
        assert_eq!(message, "the fixture panicked with no message");
    }
}
