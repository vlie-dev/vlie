// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An in-process call with its outcome and cancellation handle. A language
//! server session has a state, a thread and a runtime of its own.

use std::io::{self, Write as _};
use std::panic::AssertUnwindSafe;

use tokio::io::DuplexStream;
use tokio::sync::oneshot;
use vlie::daemon::{CHUNK, Outcome};
use vlie_ipc::StreamKind;
use vlie_lsp::logging::Scope;

use super::call::{Body, Running};
use super::pipes;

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
}

impl Session {
    /// Starts a session. `log_notice` is what the process's log had to say
    /// about the environment's filter, which is the client's environment too.
    pub(super) fn start(
        log_notice: Option<&str>,
        link: std::sync::Arc<vlie_lsp::HostLink>,
    ) -> io::Result<Running> {
        let (input, session_input) = tokio::io::duplex(CHUNK);
        let (session_output, output) = tokio::io::duplex(CHUNK);
        // Any thread may log, and a log line must not wait for a runtime, so
        // the log goes through a pipe as a process's would.
        let (log, session_log) = pipes::output()?;
        let log_notice = log_notice.map(str::to_owned);
        let (stop, stopped) = oneshot::channel();
        let (ended, outcome) = oneshot::channel();
        std::thread::Builder::new()
            .name("vlie-session".to_owned())
            // The main loop parses each edit here (REQ-9889).
            .stack_size(vlie_common::depth::stack_size())
            .spawn(move || {
                let scope = Scope::new(session_log);
                let outcome = run(
                    session_input,
                    session_output,
                    &scope,
                    log_notice.as_deref(),
                    stopped,
                    link,
                );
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
        match self.stop.take() {
            Some(Stop::Lsp(sender)) => drop(sender),
            Some(Stop::Check(cancellation)) => cancellation.cancel(),
            None => {}
        }
    }
}

/// Serves the session and says how a process of its own would have ended.
fn run(
    input: DuplexStream,
    output: DuplexStream,
    scope: &Scope,
    log_notice: Option<&str>,
    stopped: oneshot::Receiver<()>,
    link: std::sync::Arc<vlie_lsp::HostLink>,
) -> Outcome {
    let entered = scope.context().enter();
    let mut stderr = vlie_lsp::logging::Stderr;
    // The environment is the client's own too, so its mistakes are for it to
    // hear of.
    let warnings = [vlie_common::depth::stack_size_warning(), log_notice];
    for warning in warnings.into_iter().flatten() {
        drop(writeln!(stderr, "{warning}"));
    }
    // Nothing the session owns outlives the panic, and what sessions share is
    // consistent between queries, as within one session (REQ-9888).
    let served = vlie_common::isolation::catch(AssertUnwindSafe(|| {
        vlie_lsp::serve_scoped(
            input,
            output,
            scope,
            async {
                drop(stopped.await);
            },
            |state| state.join_host(link),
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
