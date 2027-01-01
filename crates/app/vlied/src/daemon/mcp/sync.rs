// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bringing the project model up to date before a call. A build runs in a
//! worker process, so what ends the call ends the build tool and everything
//! it started.

use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use tokio::io::AsyncReadExt as _;
use vlie::daemon::{Call, Outcome};
use vlie_ipc::StreamKind;

use super::super::call::{END_PATIENCE, Running};
use super::super::host::needs_build;
use super::super::worker::Worker;
use super::{Agent, cancellation};
use crate::mcp::{Failure, ensure_synced};
use vlied_transport::pipes::Output;
use vlied_transport::streams::SILENCE;

impl Agent {
    /// Syncs a stale model of `root` when a tool is available (REQ-0678).
    pub(super) fn sync(&self, root: &Path, cancelled: &Arc<AtomicBool>) -> Result<(), Failure> {
        if !needs_build(root) {
            return ensure_synced(root, cancelled);
        }
        let call = Call {
            args: ["sync", "--if-stale", "--project-dir"]
                .into_iter()
                .map(Into::into)
                .chain([root.as_os_str().to_owned()])
                .collect(),
            stdout_terminal: false,
            stderr_terminal: false,
            one_stream: false,
            no_release_check: false,
            // The worker's launch is that of the session's client.
            ..self.call.clone()
        };
        self.runtime
            .block_on(run(&call, self.host.log.as_deref(), cancelled))
    }
}

/// Runs the worker to its end, or until `cancelled` is set, and passes on
/// what it reports.
async fn run(call: &Call, log: Option<&Path>, cancelled: &AtomicBool) -> Result<(), Failure> {
    let Running {
        mut body,
        input,
        outputs,
    } = Worker::start(call, log).map_err(Failure::tool)?;
    drop(input);
    // The protocol owns the session's output, and a sync writes nothing to
    // its own.
    let mut report = Report::new(
        outputs
            .into_iter()
            .find_map(|(kind, output)| (kind == StreamKind::Stderr).then_some(output)),
    );
    let worker = async {
        tokio::select! {
            outcome = body.wait() => Some(outcome),
            () = cancellation(cancelled) => {
                body.interrupt();
                if tokio::time::timeout(END_PATIENCE, body.wait()).await.is_err() {
                    body.kill();
                }
                None
            }
        }
    };
    let Some(outcome) = report.read_during(worker).await else {
        return Err(Failure::cancelled());
    };
    let report = report.finish().await;
    drop(vlie_lsp::logging::Stderr.write_all(report.as_bytes()));
    if outcome == Outcome::Exited(0) {
        return Ok(());
    }
    let reason = report.trim_end();
    Err(Failure::tool(reason.strip_prefix("Error: ").unwrap_or(
        if reason.is_empty() {
            "the project sync ended early"
        } else {
            reason
        },
    )))
}

/// What a worker writes to its standard error.
struct Report {
    /// The stream, until it ends.
    stream: Option<Output>,
    text: Vec<u8>,
}

impl Report {
    fn new(stream: Option<Output>) -> Self {
        Self {
            stream,
            text: Vec::new(),
        }
    }

    /// Reads what there is next. An unreadable stream has nothing more to
    /// say, as one that ended.
    async fn read(&mut self) {
        if let Some(stream) = &mut self.stream
            && !matches!(stream.read_buf(&mut self.text).await, Ok(1..))
        {
            self.stream = None;
        }
    }

    /// Reads until `worker` ends, so its writes never wait.
    async fn read_during<T>(&mut self, worker: impl Future<Output = T>) -> T {
        let mut worker = std::pin::pin!(worker);
        loop {
            tokio::select! {
                ended = &mut worker => return ended,
                () = self.read(), if self.stream.is_some() => {}
            }
        }
    }

    /// The whole text of a worker that ended. A build tool's own daemon can
    /// hold the stream open for hours, so the text ends at a silence.
    async fn finish(mut self) -> String {
        let rest = async {
            while self.stream.is_some() && tokio::time::timeout(SILENCE, self.read()).await.is_ok()
            {
            }
        };
        // One that keeps writing has had its time.
        drop(tokio::time::timeout(END_PATIENCE, rest).await);
        String::from_utf8_lossy(&self.text).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt as _;

    use super::*;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    /// What a worker wrote survives a process it left behind that holds the
    /// stream open, and the stream closes with the report.
    #[test]
    fn a_report_ends_while_its_stream_is_held_open() {
        runtime().block_on(async {
            let (mut held, stream) = tokio::io::duplex(8);
            let mut report = Report::new(Some(Box::new(stream)));
            // More than the stream holds, so the worker needs its reader.
            let worker = async {
                held.write_all(b"Error: the build failed\n").await.unwrap();
                2
            };
            assert_eq!(report.read_during(worker).await, 2);
            assert_eq!(report.finish().await, "Error: the build failed\n");
            assert!(held.write_all(b"later").await.is_err());
        });
    }

    /// A stream that ended before its worker leaves only the worker to wait
    /// for.
    #[test]
    fn a_report_outlives_its_stream() {
        runtime().block_on(async {
            let mut report = Report::new(Some(Box::new(&b"warning: old model\n"[..])));
            let worker = tokio::time::sleep(std::time::Duration::from_millis(20));
            report.read_during(worker).await;
            assert!(report.stream.is_none());
            assert_eq!(report.finish().await, "warning: old model\n");
        });
    }
}
