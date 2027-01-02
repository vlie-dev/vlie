// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An agent's session in the daemon's own process. Its calls read the
//! workspace the daemon keeps for commands and editors.

pub mod stream;
pub mod sync;

use std::io::{BufReader, BufWriter, Write as _};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clap::Parser as _;
use tokio::runtime::Handle;
use tokio::sync::{oneshot, watch};
use vlie::cli::{Cli, Commands};
use vlie::daemon::{CHUNK, Call, Outcome};
use vlie_ipc::StreamKind;
use vlie_lsp_protocol::logging::{DAEMON_TARGET, Scope};
use vlie_lsp_protocol::text_source::TextSource;
use vlie_mcp::EvalOptions;
use vlie_runtime::scheduler::Lane;
use vlied_script_commands::script::ScriptCall;

use self::stream::Interruptible;
use super::call::{Body, Running, outcome_status};
use super::host::{CanonicalRoot, DaemonHost};
use super::session::{McpStop, Session, Stop, interrupted};
use crate::mcp::{Answer, Failure, ScriptHost, text_source, warn};
use vlied_logging::trace::RequestTrace;
use vlied_transport::pipes;

/// How often a call that waits for its workspace looks for a cancellation.
const CANCELLATION_INTERVAL: Duration = Duration::from_millis(10);

/// Starts the session of an `mcp` call, or gives `None` for another command
/// and for a root that isn't there, which a worker reports.
pub(super) fn start(
    call: &Call,
    host: &Arc<DaemonHost>,
    trace: &RequestTrace,
) -> std::io::Result<Option<Running>> {
    let args = std::iter::once(std::ffi::OsString::from("vlie")).chain(call.args.iter().cloned());
    let Ok(Cli {
        command: Some(Commands::Mcp { root }),
        ..
    }) = Cli::try_parse_from(args)
    else {
        return Ok(None);
    };
    let directory = PathBuf::from(&call.directory);
    let Ok(root) = directory.join(root).canonicalize() else {
        return Ok(None);
    };
    if !directory.is_absolute() || !root.is_dir() {
        return Ok(None);
    }
    trace.set_workspace(root.to_string_lossy().into_owned());

    let (input, session_input) = tokio::io::duplex(CHUNK);
    let (session_output, output) = tokio::io::duplex(CHUNK);
    // A script can print much more than an ordinary diagnostic. Give its
    // caller-only stderr an interruptible stream just as protocol output has.
    let (session_print, print) = tokio::io::duplex(CHUNK);
    let (log, session_log) = pipes::output()?;
    let scope = Scope::for_command_with_request_id(
        session_log,
        "mcp",
        root.clone(),
        call.request_id.as_str(),
    );
    let (stop, stopped) = watch::channel(McpStop::Running);
    let (ended, outcome) = oneshot::channel();
    let notice = host.log_notice().map(str::to_owned);
    let trace = trace.clone();
    let agent = Agent {
        host: Arc::clone(host),
        // A sync gets the launch of the client it is for.
        call: call.clone(),
        runtime: Handle::current(),
    };
    std::thread::Builder::new()
        .name("vlie-mcp-session".to_owned())
        .stack_size(vlie_runtime::depth::stack_size())
        .spawn(move || {
            trace.begin_phase("work", Some("mcp"), None);
            let entered = scope.context().enter();
            if let Some(notice) = notice {
                crate::streams::report(format_args!("{notice}"));
            }
            vlied_logging::stack_warning();
            let outcome = serve(
                &agent,
                &root,
                session_input,
                session_output,
                session_print,
                &stopped,
            );
            drop(entered);
            trace.end_phase(outcome_status(
                &outcome,
                *stopped.borrow() != McpStop::Running,
                false,
            ));
            // The connection may be gone, and the session with it.
            drop(ended.send(outcome));
        })?;
    Ok(Some(Running {
        body: Body::Session(Session::new(outcome, Some(Stop::Mcp(stop)))),
        input: Box::new(input),
        outputs: vec![
            (StreamKind::Stdout, Box::new(output)),
            (StreamKind::Stderr, log),
            (StreamKind::Stderr, Box::new(print)),
        ],
    }))
}

/// Serves the session until its input ends or it is stopped, and says how a
/// process of its own would have ended.
fn serve(
    agent: &Agent,
    root: &Path,
    input: tokio::io::DuplexStream,
    output: tokio::io::DuplexStream,
    print: tokio::io::DuplexStream,
    stopped: &watch::Receiver<McpStop>,
) -> Outcome {
    let stream = |stream| Interruptible::new(stream, agent.runtime.clone(), stopped.clone());
    let print = parking_lot::Mutex::new(stream(print));
    let script_host = ScriptHost::new(
        |script, options, cancelled| {
            let call = ScriptCall {
                script,
                arguments: vlie_script::Arguments::Json(&options.args),
                ticks: options.max_steps,
                attached: vlie_script::Attached::Diagnostics,
                cancelled,
            };
            agent.answer(call, options, cancelled)
        },
        |text| {
            drop(print.lock().write_all(text.as_bytes()));
        },
    );
    let served = vlie_mcp::serve_with_shutdown(
        BufReader::new(stream(input)),
        // A message is written in many small pieces and then flushed.
        BufWriter::new(stream(output)),
        &script_host,
        root,
        vlie::version(),
        std::time::Instant::now,
        || matches!(*stopped.borrow(), McpStop::Shutdown { .. }),
    );
    if *stopped.borrow() != McpStop::Running {
        return interrupted();
    }
    Outcome::Exited(crate::mcp::exit_code(served, root))
}

/// What the calls of one session run with.
struct Agent {
    host: Arc<DaemonHost>,
    call: Call,
    runtime: Handle,
}

impl Agent {
    /// Runs a script on the daemon's analysis of its workspace.
    ///
    /// The script runs on the session's evaluation thread. A worker of the
    /// shared pool would be lost to completion and hover for as long as the
    /// script takes.
    fn answer(
        &self,
        call: ScriptCall<'_>,
        options: &EvalOptions,
        cancelled: &Arc<AtomicBool>,
    ) -> Result<Answer, Failure> {
        let _lane = self.host.scheduler.enter(Lane::Interactive);
        if !options.no_sync {
            self.sync(&options.root, cancelled)?;
        }
        let answer = self.read(call, options);
        vlie_runtime::memory::purge();
        answer
    }

    /// Logs what a call did in the daemon's log, not in its client's.
    fn log(&self, message: std::fmt::Arguments<'_>) {
        vlie_runtime::context::without(|| {
            tracing::debug!(
                target: DAEMON_TARGET,
                request_id = self.call.request_id.as_str(),
                "{message}"
            );
        });
    }

    /// Runs a script on the workspace of an attached editor, and otherwise on
    /// the session the root's commands share.
    fn read(&self, call: ScriptCall<'_>, options: &EvalOptions) -> Result<Answer, Failure> {
        let source = text_source(options);
        // Looked up for each call, because the daemon drops the slot of a
        // root that disappears.
        let root = CanonicalRoot::new(&options.root).map_err(Failure::tool)?;
        let slot = self.host.workspace(root);
        let root = options.root.as_path();
        let mut on_start =
            |source: vlied::RunSource| self.log(format_args!("a script reads {source}"));
        if let Some(editor) = slot.editor() {
            // The editor's own state is consistent between queries, so a
            // panic here ends the call alone.
            let run = vlie_runtime::isolation::catch(AssertUnwindSafe(|| {
                vlied::run_script_with_editor(&editor, root, source, call, &mut warn, &mut on_start)
            }))
            .map_err(|_| Failure::panicked())?;
            match run {
                Ok(run) => {
                    return Ok(Answer {
                        output: run.output,
                        unsaved: run
                            .unsaved
                            .into_iter()
                            .filter(|path| path.starts_with(root))
                            .collect(),
                    });
                }
                Err(error) if error.can_fallback() => {
                    self.log(format_args!(
                        "a script can't read the editor's workspace: {error}"
                    ));
                }
                Err(error) => return Err(Failure::from(error)),
            }
        }

        // Commands on one root take turns, and a cancelled call leaves the
        // queue.
        let admission = Arc::clone(&slot.admission);
        let admitted = self.runtime.block_on(async {
            tokio::select! {
                admitted = admission.lock_owned() => Some(admitted),
                () = cancellation(call.cancelled) => None,
            }
        });
        let Some(_admitted) = admitted else {
            return Err(Failure::cancelled());
        };
        let buffers: Vec<_> = slot
            .editor()
            .map_or_else(Vec::new, |editor| editor.unsaved_buffers())
            .into_iter()
            .filter(|(path, _)| path.starts_with(root))
            .collect();
        let overlays = match source {
            TextSource::Overlay => buffers.as_slice(),
            TextSource::Disk => &[],
        };
        // Only maintenance can hold the session now, and not for long.
        let output = slot
            .run(&vlie_salsa::CallCancellation::default(), |session| {
                session.run_script(root, overlays, call, &mut warn, &mut on_start)
            })
            .map_err(|_| Failure::panicked())?
            .ok_or_else(Failure::panicked)?
            .map_err(Failure::from)?;
        Ok(Answer {
            output,
            unsaved: buffers.into_iter().map(|(path, _)| path).collect(),
        })
    }
}

/// Waits until `cancelled` is set.
async fn cancellation(cancelled: &AtomicBool) {
    while !cancelled.load(Ordering::Acquire) {
        tokio::time::sleep(CANCELLATION_INTERVAL).await;
    }
}
