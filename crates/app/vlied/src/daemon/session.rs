// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An in-process call with its outcome and cancellation handle. A language
//! server session has a state and main-loop thread of its own, sharing the daemon runtime.

use std::io::{self, Write as _};
use std::panic::AssertUnwindSafe;

use tokio::io::DuplexStream;
use tokio::sync::oneshot;
use tokio::time::Instant;
use vlie::daemon::{CHUNK, Outcome, RequestId};
use vlie_ipc::StreamKind;
use vlie_lsp::logging::Scope;

use super::call::{Body, Running, outcome_status};
use vlied_logging::trace::RequestTrace;
use vlied_transport::pipes;

/// A running in-process call.
pub(super) struct Session {
    pub(super) outcome: oneshot::Receiver<Outcome>,
    /// Interrupts the in-process call.
    pub(super) stop: Option<Stop>,
}

/// The cancellation mechanism belonging to a running call.
pub(super) enum Stop {
    /// Dropping the sender ends a language server session.
    Lsp(oneshot::Sender<()>),
    /// Signal a finite workspace call.
    Check(std::sync::Arc<vlied::CallCancellation>),
    /// Interrupt a script and its workspace analysis.
    Script(std::sync::Arc<std::sync::atomic::AtomicBool>),
    /// End the streams of an agent's session.
    Mcp(tokio::sync::watch::Sender<McpStop>),
}

/// Distinguishes closing the session from a server-initiated shutdown whose
/// subscription streams have terminal protocol messages to send.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum McpStop {
    Running,
    Interrupted,
    Shutdown { deadline: Instant },
}

impl McpStop {
    /// Give an active relay a bounded chance to finish terminal frames. The
    /// deadline belongs to the whole session, including its stderr stream,
    /// so partial writes cannot renew the shutdown budget.
    pub(super) fn shutdown() -> Self {
        const DRAIN: std::time::Duration = std::time::Duration::from_secs(1);
        Self::Shutdown {
            deadline: Instant::now() + DRAIN,
        }
    }
}

impl Session {
    /// Starts a session. `log_notice` is what the process's log had to say
    /// about the environment's filter, which is the client's environment too.
    pub(super) fn start(
        log_notice: Option<&str>,
        roots: super::host::LspRoots,
        scheduler: vlie_runtime::scheduler::Scheduler,
        request_id: RequestId,
        trace: RequestTrace,
        no_release_check: bool,
    ) -> io::Result<Running> {
        let (input, session_input) = tokio::io::duplex(CHUNK);
        let (session_output, output) = tokio::io::duplex(CHUNK);
        // Any thread may log, and a log line must not wait for a runtime, so
        // the log goes through a pipe as a process's would.
        let (log, session_log) = pipes::output()?;
        let log_notice = log_notice.map(str::to_owned);
        let (stop, stopped) = oneshot::channel();
        let (ended, outcome) = oneshot::channel();
        let runtime = tokio::runtime::Handle::current();
        std::thread::Builder::new()
            .name("vlie-session".to_owned())
            // The main loop parses each edit here (REQ-9889).
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn(move || {
                trace.begin_phase("work", Some("lsp"), None);
                let scope = Scope::with_request_id(session_log, request_id.as_str());
                let outcome = run(
                    session_input,
                    session_output,
                    &scope,
                    (log_notice.as_deref(), no_release_check),
                    stopped,
                    &roots,
                    (&scheduler, &runtime),
                );
                trace.end_phase(outcome_status(&outcome, false, false));
                // The connection may be gone, and the session with it.
                drop(ended.send(outcome));
            })?;
        Ok(Running {
            body: Body::Session(Session {
                outcome,
                stop: Some(Stop::Lsp(stop)),
            }),
            input: Box::new(input),
            outputs: vec![
                (StreamKind::Stdout, Box::new(output)),
                (StreamKind::Stderr, log),
            ],
        })
    }

    pub(super) async fn wait(&mut self) -> Outcome {
        // Every way out of the thread sends an outcome.
        (&mut self.outcome).await.unwrap_or(Outcome::Exited(2))
    }

    /// Ends the session where it stands.
    pub(super) fn stop(&mut self) {
        self.stop_with(McpStop::Interrupted);
    }

    /// Ends the session during daemon shutdown.
    pub(super) fn shutdown(&mut self) {
        self.stop_with(McpStop::shutdown());
    }

    fn stop_with(&mut self, reason: McpStop) {
        match self.stop.take() {
            Some(Stop::Lsp(sender)) => drop(sender),
            Some(Stop::Check(cancellation)) => cancellation.cancel(),
            Some(Stop::Script(cancelled)) => {
                cancelled.store(true, std::sync::atomic::Ordering::Release);
            }
            Some(Stop::Mcp(stop)) => {
                stop.send_replace(reason);
            }
            None => {}
        }
    }
}

/// Serves the session and says how a process of its own would have ended.
fn run(
    input: DuplexStream,
    output: DuplexStream,
    scope: &Scope,
    notices: (Option<&str>, bool),
    stopped: oneshot::Receiver<()>,
    roots: &super::host::LspRoots,
    execution: (&vlie_runtime::scheduler::Scheduler, &tokio::runtime::Handle),
) -> Outcome {
    let (log_notice, no_release_check) = notices;
    let (scheduler, runtime) = execution;
    let entered = scope.context().enter();
    let mut stderr = vlie_lsp::logging::Stderr;
    // The environment is the client's own too, so its mistakes are for it to
    // hear of.
    vlied_logging::stack_warning();
    if let Some(notice) = log_notice {
        drop(writeln!(stderr, "{notice}"));
    }
    // Nothing the session owns outlives the panic, and what sessions share is
    // consistent between queries, as within one session (REQ-9888).
    let served = vlie_runtime::isolation::catch(AssertUnwindSafe(|| {
        vlie_lsp::serve_scoped(
            input,
            output,
            scope,
            scheduler,
            runtime,
            async {
                drop(stopped.await);
            },
            |state| {
                if !no_release_check {
                    state.enable_release_notices();
                }
                roots.attach(state);
            },
        )
    }));
    let outcome = match served {
        Ok(Ok(Some(code))) => Outcome::Exited(code),
        Ok(Ok(None)) => interrupted(),
        Ok(Err(e)) => {
            drop(writeln!(stderr, "Error: {e}"));
            Outcome::Exited(1)
        }
        // The panic hook has printed the panic.
        Err(_) => {
            drop(writeln!(
                stderr,
                "Error: internal failure; the analysis panicked"
            ));
            Outcome::Exited(2)
        }
    };
    drop(entered);
    outcome
}

/// How an interrupt ends a server without a daemon.
pub(super) fn interrupted() -> Outcome {
    #[cfg(unix)]
    return Outcome::Signaled(libc::SIGINT);
    #[cfg(windows)]
    return Outcome::Exited(vlie::handoff::console::INTERRUPTED_EXIT);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn a_session_delivers_its_outcome_or_failed_run_when_sender_disappears() {
        let (sender, outcome) = oneshot::channel();
        let mut session = Session {
            outcome,
            stop: None,
        };
        sender.send(Outcome::Exited(1)).unwrap();
        assert_eq!(session.wait().await, Outcome::Exited(1));
        let (sender, outcome) = oneshot::channel();
        let mut session = Session {
            outcome,
            stop: None,
        };
        drop(sender);
        assert_eq!(session.wait().await, Outcome::Exited(2));
    }

    #[test]
    fn every_session_stop_variant_signals_its_owner_once() {
        let session = |stop| {
            let (_sender, outcome) = oneshot::channel();
            Session {
                outcome,
                stop: Some(stop),
            }
        };
        let (sender, mut stopped) = oneshot::channel();
        let mut lsp = session(Stop::Lsp(sender));
        lsp.stop();
        assert!(matches!(
            stopped.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));
        let cancellation = Arc::new(vlied::CallCancellation::default());
        let mut check = session(Stop::Check(cancellation.clone()));
        check.stop();
        assert!(cancellation.is_cancelled());
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut script = session(Stop::Script(cancelled.clone()));
        script.stop();
        assert!(cancelled.load(Ordering::Acquire));
        let (stop, stopped) = tokio::sync::watch::channel(McpStop::Running);
        let mut mcp = session(Stop::Mcp(stop));
        mcp.stop();
        assert_eq!(*stopped.borrow(), McpStop::Interrupted);
        let (stop, stopped) = tokio::sync::watch::channel(McpStop::Running);
        let mut shutting_down = session(Stop::Mcp(stop));
        shutting_down.shutdown();
        assert!(matches!(*stopped.borrow(), McpStop::Shutdown { .. }));
        for session in [&mut lsp, &mut check, &mut script, &mut mcp] {
            assert!(session.stop.is_none());
            session.stop();
        }
    }
}
