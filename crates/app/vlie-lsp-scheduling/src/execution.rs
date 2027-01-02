// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Submission and completion of an admitted snapshot run.

use std::any::Any;
use std::future::Future;
use std::pin::Pin;

use async_lsp::ResponseError;
use vlie_lsp_protocol::cancellation::{is_cancellation, is_propagated};
use vlie_runtime::scheduler::{Lane, Scheduler};

/// A run of some work already handed to an analysis thread with its
/// snapshot, to await.
pub type Started<T> = Pin<Box<dyn Future<Output = Run<T>> + Send>>;

/// How one run of a request's work ended.
pub enum Run<T> {
    /// The work returned this value.
    Done(T),
    /// A change or a newer request ended the run before the work returned.
    Cancelled,
    /// Salsa's `PropagatedPanic` while no write waited on the revision: a
    /// query the run needs panicked, on another thread or in an earlier
    /// execution of its cycle head in this revision, and every run on the
    /// revision meets it again (BUG-0854).
    Propagated,
    /// The work panicked with this message.
    Panicked(String),
    /// The workspace index this run needed couldn't be built (cancelled or
    /// failed).
    Failed(ResponseError),
}

/// Direct routers also use fixed analysis workers. Served sessions always
/// have their process scheduler bound by the main loop.
pub fn analysis_scheduler() -> Result<vlie_runtime::scheduler::Scheduler, String> {
    use vlie_runtime::scheduler::Scheduler;
    if let Some((scheduler, _)) = Scheduler::current() {
        return Ok(scheduler);
    }
    static DIRECT: std::sync::OnceLock<Result<Scheduler, String>> = std::sync::OnceLock::new();
    DIRECT
        .get_or_init(|| {
            crate::priority::scheduler(vlie_analysis::Jobs::auto())
                .map_err(|error| error.to_string())
        })
        .clone()
}

/// Submit admitted work to its scheduler lane and translate its outcome.
pub fn submit<T: Send + 'static>(
    scheduler: &Scheduler,
    lane: Lane,
    work: impl FnOnce() -> Run<T> + Send + 'static,
) -> Started<T> {
    let task = scheduler.submit(lane, work);
    Box::pin(async move {
        match task.await {
            Ok(Ok(run)) => run,
            Ok(Err(payload)) => Run::Panicked(vlie_lsp_protocol::panic_message(&*payload)),
            Err(error) => Run::Panicked(error.to_string()),
        }
    })
}

/// What a run that unwound with `payload` ended as. Salsa's
/// `PropagatedPanic` is a cancellation when a write cancelled the revision
/// the run was on, which `revision_cancelled` tells, because the query the
/// run waited on unwound for that write, and the panic it names otherwise.
pub fn unwound<T>(payload: &(dyn Any + Send), revision_cancelled: impl FnOnce() -> bool) -> Run<T> {
    if is_propagated(payload) {
        if revision_cancelled() {
            Run::Cancelled
        } else {
            Run::Propagated
        }
    } else if is_cancellation(payload) {
        Run::Cancelled
    } else {
        Run::Panicked(vlie_lsp_protocol::panic_message(payload))
    }
}
