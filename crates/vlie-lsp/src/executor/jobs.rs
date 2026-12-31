// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Background jobs: work the main loop starts off the main loop, whose
//! result it handles when the job ends (ADR-0457, SPC-0260).

use std::ops::ControlFlow;

use vlie_salsa::VlieDatabase;

use super::reruns::{Reruns, runs};
use super::{PROPAGATED, Run, Snapshots, Work, analysis_scheduler, resumed, reused};
use crate::cancellation::is_cancellation;
use crate::router::Router;
use crate::server::ServerState;

/// Each kind of background job's latest generation, so the main loop drops
/// a result a later job of the same kind superseded (REQ-9923).
#[derive(Default)]
pub(crate) struct Jobs {
    generations: rustc_hash::FxHashMap<&'static str, u64>,
}

impl Jobs {
    fn start(&mut self, kind: &'static str) -> u64 {
        let generation = self.generations.entry(kind).or_default();
        *generation += 1;
        *generation
    }

    fn is_latest(&self, kind: &'static str, generation: u64) -> bool {
        self.generations.get(kind) == Some(&generation)
    }

    /// How many jobs of `kind` have started.
    #[cfg(test)]
    pub(crate) fn started(&self, kind: &'static str) -> u64 {
        self.generations.get(kind).copied().unwrap_or_default()
    }
}

/// A background job's result, tagged with the job's kind and generation.
struct Finished<E> {
    kind: &'static str,
    generation: u64,
    value: E,
}

/// Run `work` on a snapshot of `state`'s revision off the main loop, as
/// background job `kind`, and hand its result back to the handler
/// [`on_job`] or [`on_each_job`] registered for `E` (ADR-0457). A newer
/// revision cancels the work, which runs again on a snapshot of the newest
/// revision when `reruns` allows it for the change that cancelled it, and
/// is dropped otherwise, because that change starts its own job of the
/// kind. A panic is logged and the server keeps running.
pub(crate) fn spawn_job<E, W>(state: &mut ServerState, kind: &'static str, reruns: Reruns, work: W)
where
    E: Send + 'static,
    W: Fn(&VlieDatabase) -> E + Send + Sync + 'static,
{
    spawn_prepared(state, kind, reruns, reused(work));
}

/// [`spawn_job`] for resuming work, which takes the newer snapshots a change
/// makes it need from its [`Snapshots`] while `reruns` allow going on after
/// that change, and answers `None` once they give out, which drops the job
/// unless `reruns` run it again.
pub(crate) fn spawn_resuming_job<E, W>(
    state: &mut ServerState,
    kind: &'static str,
    reruns: Reruns,
    work: W,
) where
    E: Send + 'static,
    W: Fn(&mut Snapshots) -> Option<E> + Send + Sync + 'static,
{
    spawn_prepared(state, kind, reruns, resumed(work));
}

/// Run the work `prepare` gives as background job `kind`, as [`spawn_job`]
/// describes.
pub(crate) fn spawn_prepared<E, P, W>(
    state: &mut ServerState,
    kind: &'static str,
    reruns: Reruns,
    prepare: P,
) where
    E: Send + 'static,
    P: Fn(&ServerState) -> W + Send + Sync + 'static,
    W: Work<Output = E>,
{
    let generation = state.workspace.jobs.start(kind);
    // A job shares the background budget with background requests, so the
    // interactive capacity it leaves free covers jobs too (REQ-1300).
    let background = state.background.as_ref().map(crate::priority::Budget::pool);
    let ended = runs(state, prepare, reruns, background, None);
    let client = state.client.clone();
    vlie_common::context::spawn(async move {
        match ended.await {
            Ok(value) => {
                let _ = client.emit(Finished {
                    kind,
                    generation,
                    value,
                });
            }
            Err(Run::Panicked(message)) => {
                crate::logging::record_panic(Some(kind), None);
                crate::window::log_error(&client, format!("the {kind} job panicked: {message}"));
            }
            Err(Run::Propagated) => {
                crate::window::log_error(&client, format!("the {kind} job {PROPAGATED}"));
            }
            Err(Run::Failed(error)) => {
                crate::window::log_error(
                    &client,
                    format!("the {kind} job failed: {}", error.message),
                );
            }
            // A change that starts its own job of the kind cancelled it.
            Err(Run::Cancelled | Run::Gated(_) | Run::Done(_)) => {}
        }
    });
}

/// Run `work`, which reads no database, as background job `kind`, as
/// [`spawn_job`] does: a build sync or a disk scan that takes seconds holds
/// no snapshot, which would hold up every edit until it ended, and so no
/// change cancels it.
///
/// Always delivers a terminal outcome to the job's handler: if the analysis
/// runtime can't start or `work` unwinds, logs the failure and emits
/// `failed(message)` so callers waiting on the job's completion never hang.
pub(crate) fn spawn_disk_job<E, W, F>(
    state: &mut ServerState,
    kind: &'static str,
    work: W,
    failed: F,
) where
    E: Send + 'static,
    W: FnOnce() -> E + Send + 'static,
    F: FnOnce(String) -> E + Send + 'static,
{
    dispatch_disk_job(state, kind, work, failed, false);
}

/// External build tools can wait for minutes without doing analysis.
pub(crate) fn spawn_external_job<E, W, F>(
    state: &mut ServerState,
    kind: &'static str,
    work: W,
    failed: F,
) where
    E: Send + 'static,
    W: FnOnce() -> E + Send + 'static,
    F: FnOnce(String) -> E + Send + 'static,
{
    dispatch_disk_job(state, kind, work, failed, true);
}

fn dispatch_disk_job<E, W, F>(
    state: &mut ServerState,
    kind: &'static str,
    work: W,
    failed: F,
    external: bool,
) where
    E: Send + 'static,
    W: FnOnce() -> E + Send + 'static,
    F: FnOnce(String) -> E + Send + 'static,
{
    let generation = state.workspace.jobs.start(kind);
    let scheduler = if external {
        None
    } else {
        match analysis_scheduler() {
            Ok(scheduler) => Some(scheduler),
            Err(message) => {
                crate::window::log_error(
                    &state.client,
                    format!("the {kind} job didn't run: {message}"),
                );
                let _ = state.client.emit(Finished {
                    kind,
                    generation,
                    value: failed(message),
                });
                return;
            }
        }
    };
    let client = state.client.clone();
    let work = vlie_common::context::carry(move || {
        let value = match run_job(work) {
            Run::Done(value) => value,
            Run::Panicked(message) => {
                crate::logging::record_panic(Some(kind), None);
                crate::window::log_error(&client, format!("the {kind} job panicked: {message}"));
                failed(message)
            }
            // Work that reads no database has no revision to be cancelled by,
            // and no query to propagate a panic from; convert any unexpected
            // unwind into a terminal failure so waiting callers never hang.
            Run::Cancelled | Run::Gated(_) | Run::Propagated | Run::Failed(_) => {
                let message = format!("the {kind} job ended unexpectedly");
                crate::window::log_error(&client, message.clone());
                failed(message)
            }
        };
        let _ = client.emit(Finished {
            kind,
            generation,
            value,
        });
    });
    if let Some(scheduler) = scheduler {
        let (pool, _) = scheduler.background();
        vlie_common::context::spawn(async move {
            if let Ok(permit) = pool.acquire_owned().await {
                drop(
                    scheduler
                        .submit(vlie_common::scheduler::Lane::Background, move || {
                            let _permit = permit;
                            work();
                        })
                        .await,
                );
            }
        });
    } else {
        tokio::task::spawn_blocking(work);
    }
}

/// Run a disk job's `work`, catching its cancellation and its panic.
fn run_job<E>(work: impl FnOnce() -> E) -> Run<E> {
    // Asserting unwind safety is sound here: `work` is moved in and dropped
    // by the unwind, so nothing it owns can be seen half-updated afterwards.
    // What it shares with the main loop is a progress token's `AtomicBool`
    // and the client's message channel, which a panic leaves consistent.
    // It works on disk through values it owns, such as a `DiskReader` or a
    // root path, never through the database, and the
    // caller hands the failure on as the job's terminal outcome instead of
    // reusing anything the work touched.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(value) => Run::Done(value),
        Err(payload) if is_cancellation(&*payload) => Run::Cancelled,
        Err(payload) => Run::Panicked(crate::panic_message(&*payload)),
    }
}

/// Handle the result `E` of the latest job of its kind, dropping one a
/// later job superseded.
pub(crate) fn on_job<E: Send + 'static>(
    router: &mut Router<ServerState>,
    handler: impl Fn(&mut ServerState, E) + Send + 'static,
) {
    on_job_if(router, move |state, value| {
        handler(state, value);
        true
    });
}

/// Handle the latest result and trace its completion only if it was delivered.
pub(crate) fn on_job_if<E: Send + 'static>(
    router: &mut Router<ServerState>,
    handler: impl Fn(&mut ServerState, E) -> bool + Send + 'static,
) {
    router.event::<Finished<E>>(move |state, finished| {
        if state
            .workspace
            .jobs
            .is_latest(finished.kind, finished.generation)
            && handler(state, finished.value)
        {
            crate::window::trace(state, format!("{} finished", finished.kind), String::new);
        }
        ControlFlow::Continue(())
    });
}

/// Handle every result `E` of its kind's jobs, for jobs whose scopes
/// differ, such as publishing different documents' diagnostics.
pub(crate) fn on_each_job<E: Send + 'static>(
    router: &mut Router<ServerState>,
    handler: impl Fn(&mut ServerState, E) + Send + 'static,
) {
    router.event::<Finished<E>>(move |state, finished| {
        handler(state, finished.value);
        ControlFlow::Continue(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-9923: a job's panic is caught with its message, for the log, and
    /// a cancellation is told apart from it.
    #[test]
    fn a_panicking_job_is_caught_with_its_message() {
        assert!(matches!(run_job(|| 7), Run::Done(7)));
        let panicked = run_job(|| -> u8 { panic!("a broken job") });
        assert!(matches!(panicked, Run::Panicked(ref m) if m.contains("a broken job")));
        let cancelled = run_job(|| -> u8 {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite))
        });
        assert!(matches!(cancelled, Run::Cancelled));
    }

    /// REQ-9923: a job's result counts only while no later job of its kind
    /// started, and kinds don't supersede each other.
    #[test]
    fn a_later_job_supersedes_an_earlier_one_of_its_kind() {
        let mut jobs = Jobs::default();
        let first = jobs.start("usage collection");
        let other = jobs.start("indexing");
        assert!(jobs.is_latest("usage collection", first));
        let second = jobs.start("usage collection");
        assert!(!jobs.is_latest("usage collection", first));
        assert!(jobs.is_latest("indexing", other));
        assert!(jobs.is_latest("usage collection", second));
    }

    /// REQ-9865, REQ-9923: a panicking disk job still delivers a terminal
    /// failure outcome to its handler rather than leaving callers waiting.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_panicking_disk_job_delivers_its_failure_outcome() {
        use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

        let (delivered, wait_delivered) = tokio::sync::oneshot::channel::<String>();
        let delivered = parking_lot::Mutex::new(Some(delivered));
        let (client_io, server_io) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_io);
        let (main_loop, socket) = async_lsp::MainLoop::new_server(|socket| {
            let filter = std::sync::Arc::new(crate::capabilities::CapabilityFilter::new());
            let client = crate::bridge::Client::new(socket, filter.clone());
            let mut router = Router::new(ServerState::new(client), filter);
            on_job::<Result<(), String>>(&mut router, move |_, outcome| {
                if let Err(message) = outcome
                    && let Some(tx) = delivered.lock().take()
                {
                    let _ = tx.send(message);
                }
            });
            router.event::<()>(|state, ()| {
                spawn_disk_job(
                    state,
                    "indexing",
                    || -> Result<(), String> { panic!("scan exploded") },
                    Err,
                );
                ControlFlow::Continue(())
            });
            router
        });
        let loop_task = tokio::spawn(async move {
            let _ = main_loop
                .run(
                    futures::io::BufReader::new(server_read.compat()),
                    server_write.compat_write(),
                )
                .await;
        });
        socket.emit(()).unwrap();
        let message = tokio::time::timeout(std::time::Duration::from_secs(10), wait_delivered)
            .await
            .expect("the panicking disk job delivered no terminal outcome")
            .unwrap();
        assert!(message.contains("scan exploded"), "{message}");
        drop(client_io);
        let _ = loop_task.await;
    }
}
