// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Disk-only worker admission and cancellation.

use vlie_lsp_protocol::cancellation::is_cancellation;
use vlie_lsp_scheduling::execution::Run;

/// Failure to admit or finish a disk worker.
#[derive(Debug, thiserror::Error)]
pub enum DiskAdmissionError {
    /// The pool closed before it gave the work a permit.
    #[error("disk admission closed")]
    AdmissionClosed(#[from] tokio::sync::AcquireError),
    /// The worker went without an answer.
    #[error("disk worker closed")]
    WorkerClosed(#[from] tokio::sync::oneshot::error::RecvError),
    /// The work panicked with this message.
    #[error("disk worker panicked: {0}")]
    WorkerPanicked(String),
}

/// Admit disk work on the shared background lane. The permit belongs to
/// the worker through completion, including after its caller stops waiting.
///
/// # Errors
/// Returns why the work gave no answer: a closed pool or a panic.
pub async fn admit_disk<E: Send + 'static>(
    scheduler: vlie_runtime::scheduler::Scheduler,
    pool: std::sync::Arc<tokio::sync::Semaphore>,
    work: impl FnOnce() -> E + Send + 'static,
) -> Result<E, DiskAdmissionError> {
    let permit = pool.acquire_owned().await?;
    scheduler
        .submit(vlie_runtime::scheduler::Lane::Background, move || {
            let _permit = permit;
            work()
        })
        .await?
        .map_err(|payload| {
            DiskAdmissionError::WorkerPanicked(vlie_lsp_protocol::panic_message(&*payload))
        })
}

/// Run a disk job, distinguishing cancellation from a panic.
pub fn run_job<E>(work: impl FnOnce() -> E) -> Run<E> {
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
        Err(payload) => Run::Panicked(vlie_lsp_protocol::panic_message(&*payload)),
    }
}
