// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Retry a cancelled analysis run when its owning revision permits it.

use std::future::Future;
use std::sync::Arc;

use async_lsp::ResponseError;
use tokio::sync::OwnedSemaphorePermit;

use crate::execution::{Run, Started};
use crate::revisions::{Reruns, SnapshotVersion, StartKind};

/// What a cancelled or deferred run goes on with.
pub enum Rerun<T> {
    /// A run on the newer revision, with that revision's version.
    Started {
        /// Work submitted on the permitted revision.
        run: Started<T>,
        /// Revision captured by that work.
        version: SnapshotVersion,
    },
    /// The change that cancelled the run is one `reruns` doesn't run again
    /// after.
    Refused,
    /// Rebuilding the workspace index failed or was cancelled, so a run that
    /// depends on the full index fails explicitly.
    Failed(ResponseError),
    /// The run held a background permit while a required scan was pending,
    /// so it gave the permit back to wait without one.
    Unindexed,
}

/// Await the first run and each allowed retry. Pass the permit back to
/// `fresh` so it can release it if the workspace index needs rebuilding.
/// A panic ends the request because the same revision would fail again.
/// A cancelled run of resuming work asks from the revision of the last
/// snapshot given by the caller's `latest` revision callback.
///
/// # Errors
/// Returns the run's failure, cancellation or panic if the request cannot
/// continue under its rerun policy.
pub async fn with_reruns<T, Fresh, Wait>(
    first: Option<Started<T>>,
    mut version: SnapshotVersion,
    reruns: Reruns,
    mut permit: Option<Arc<OwnedSemaphorePermit>>,
    latest: impl Fn() -> Option<SnapshotVersion>,
    fresh: Fresh,
) -> Result<T, Run<T>>
where
    Fresh: Fn(SnapshotVersion, StartKind, Option<Arc<OwnedSemaphorePermit>>) -> Wait,
    Wait: Future<Output = Option<(Rerun<T>, Option<Arc<OwnedSemaphorePermit>>)>>,
{
    let mut kind = StartKind::Initial;
    let mut next = first;
    loop {
        let run = match next.take() {
            Some(run) => run,
            None => match fresh(version, kind, permit).await {
                Some((
                    Rerun::Started {
                        run,
                        version: newer,
                    },
                    acquired,
                )) => {
                    permit = acquired;
                    version = newer;
                    run
                }
                Some((Rerun::Failed(error), _)) => return Err(Run::Failed(error)),
                Some((Rerun::Refused | Rerun::Unindexed, _)) | None => {
                    return Err(Run::Cancelled);
                }
            },
        };
        match run.await {
            Run::Done(value) => return Ok(value),
            Run::Cancelled if reruns != Reruns::NEVER => {
                kind = StartKind::Rerun;
                if let Some(latest) = latest() {
                    version = latest;
                }
            }
            ended => return Err(ended),
        }
    }
}

