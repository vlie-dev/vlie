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
use super::super::pipes::Output;
use super::super::worker::Worker;
use super::{Agent, cancellation};
use crate::mcp::{Failure, ensure_synced};

impl Agent {
    /// Syncs the model of `root` when its build files changed (REQ-0678).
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
            one_stream: false,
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
    let report = outputs
        .into_iter()
        .find_map(|(kind, output)| (kind == StreamKind::Stderr).then_some(output));
    let report = tokio::spawn(collect(report));
    let outcome = tokio::select! {
        outcome = body.wait() => outcome,
        () = cancellation(cancelled) => {
            body.interrupt();
            let ended = tokio::time::timeout(END_PATIENCE, body.wait()).await;
            if ended.is_err() {
                body.kill();
            }
            return Err(Failure::cancelled());
        }
    };
    // A build tool's own daemon can hold the stream open for hours.
    let report = tokio::time::timeout(END_PATIENCE, report)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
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

async fn collect(output: Option<Output>) -> String {
    let mut text = Vec::new();
    if let Some(mut output) = output {
        // An unreadable stream has nothing more to say.
        drop(output.read_to_end(&mut text).await);
    }
    String::from_utf8_lossy(&text).into_owned()
}
