// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite check calls on a daemon-owned workspace, with their own streams.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use tokio::sync::oneshot;
use vlie::cli::{Cli, Commands};
use vlie::daemon::{Call, Outcome};
use vlie::handoff::Handoff;
use vlie_ipc::StreamKind;
use vlie_lsp::logging::Scope;

use super::call::{Body, Running};
use super::host::{CanonicalRoot, DaemonHost};
use super::session::{Session, Stop};
use vlied_logging::trace::RequestTrace;
use vlied_transport::pipes;

/// Start a command on its retained workspace when its launch permits sharing.
pub(super) fn start(
    call: &Call,
    host: &DaemonHost,
    trace: &RequestTrace,
) -> io::Result<Option<Running>> {
    let mut args = vec![OsString::from("vlie")];
    args.extend(call.args.iter().cloned());
    let Ok(cli) = Cli::try_parse_from(&args) else {
        return Ok(None);
    };
    let (request, _) = vlied_logging::request_of(&cli);
    let (project_dir, may_sync) = match cli.command {
        Some(Commands::Check(check))
            if !check.watch
                && !check.dump_cst
                && !check.stdin
                && !check
                    .overlay
                    .iter()
                    .any(|(_, file)| file == std::path::Path::new("-")) =>
        {
            (check.project, !check.no_sync && check.base.is_none())
        }
        Some(Commands::Bench {
            scenario: vlie::cli::BenchScenario::Query { project_dir, .. },
        }) => (project_dir, false),
        command => match command.as_ref().and_then(Commands::query_workspace) {
            Some(workspace) => (workspace.root.clone(), !workspace.no_sync),
            // A `--stdin` check, like `fmt --stdin`, reads its input in a
            // worker.
            None => return Ok(None),
        },
    };
    let directory = PathBuf::from(&call.directory);
    let Ok(root) = CanonicalRoot::new(&directory.join(project_dir)) else {
        return Ok(None);
    };
    if !root.path().is_dir() || !directory.is_absolute() {
        return Ok(None);
    }
    // A check that may run a trusted build uses the existing worker-process
    // path, so interrupts still reach the external build's process group.
    // First try in-process build-fingerprint template reuse so a sibling
    // worktree with identical build files stays in the daemon and attaches via
    // the interner without spawning a build tool.
    if may_sync && super::host::needs_build(root.path()) {
        return Ok(None);
    }
    // These measurements report process-wide values. A fresh worker gives
    // their callers the same isolated counters as a standalone invocation.
    if [
        "VLIE_PHASES",
        "VLIE_ALLOC_STATS",
        "VLIE_TIMINGS",
        "VLIE_MEMORY",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some())
    {
        return Ok(None);
    }
    let notice = host.log_notice().map(str::to_owned);
    let recorded_root = root.path().to_path_buf();
    trace.set_workspace(root.path().to_string_lossy().into_owned());
    let workspace = host.workspace(root);
    let (stdout, writer) = pipes::output()?;
    let mut outputs = vec![(StreamKind::Stdout, stdout)];
    let stderr = if call.one_stream {
        writer.try_clone()?
    } else {
        let (stderr, writer) = pipes::output()?;
        outputs.push((StreamKind::Stderr, stderr));
        writer
    };
    let handoff = Handoff {
        stdout_terminal: Some(call.stdout_terminal),
        stderr_terminal: Some(call.stderr_terminal),
        ..Default::default()
    };
    let stop = Arc::new(vlied::CallCancellation::default());
    let cancellation = Arc::clone(&stop);
    let request_id = call.request_id.clone();
    let trace = trace.clone();
    let (ended, outcome) = oneshot::channel();
    let scheduler = host.scheduler.clone();
    // Register `slot_wait` before spawning so it is active before `call::answer`
    // logs admission and before any trace cutoff can observe the request.
    trace.begin_phase("slot_wait", None, None);
    tokio::spawn(async move {
        // Serialize calls for the same root before claiming any worker or
        // batch permit, so queued calls cannot starve independent sessions.
        let admission = async {
            let root = workspace.admission.lock().await;
            let permit = scheduler.batch().acquire_owned().await.ok()?;
            Some((root, permit))
        };
        let admitted = tokio::select! {
            admission = admission => admission,
            () = cancelled(&cancellation) => None,
        };
        let Some((root, permit)) = admitted else {
            trace.end_phase("cancelled");
            drop(ended.send(super::session::interrupted()));
            return;
        };
        trace.end_phase("ok");
        let workspace = workspace.clone();
        let result = scheduler
            .submit(vlie_runtime::scheduler::Lane::Batch, move || {
                let _permit = permit;
                let scope = Scope::for_command_with_request_id(
                    stderr,
                    request,
                    recorded_root,
                    request_id.as_str(),
                );
                let _entered = scope.context().enter();
                let _stdout = crate::streams::set_stdout(writer);
                if let Some(notice) = notice {
                    crate::streams::report(format_args!("{notice}"));
                }
                vlied_logging::stack_warning();
                let invocation = match vlie::cli::parse(&args, crate::terminal_state(&handoff)) {
                    Ok(invocation) => invocation,
                    Err(code) => return Outcome::Exited(code),
                };
                let is_check = matches!(invocation.cli.command, Some(Commands::Check(_)));
                let answer =
                    workspace.run_traced(&cancellation, Some(&trace), is_check, |workspace| {
                        if cancellation.is_cancelled() {
                            return super::session::interrupted();
                        }
                        workspace.set_cancellation(Some(cancellation.clone()));
                        let code = cancellation.scoped(|| {
                            crate::run_command(
                                &args,
                                &handoff,
                                invocation,
                                Some((workspace, &directory)),
                            )
                        });
                        if cancellation.finish() {
                            // A canceled Salsa handle stays canceled; discard it while
                            // keeping the slot's daemon interner hooks.
                            workspace.reset_retained();
                            super::session::interrupted()
                        } else {
                            workspace.set_cancellation(None);
                            Outcome::Exited(code)
                        }
                    });
                let outcome = answer
                    .unwrap_or_else(|_| {
                        if cancellation.is_cancelled() {
                            Some(super::session::interrupted())
                        } else {
                            crate::streams::report(format_args!(
                                "Error: internal failure; the analysis panicked"
                            ));
                            Some(Outcome::Exited(2))
                        }
                    })
                    .unwrap_or_else(super::session::interrupted);
                cancellation.finish();
                outcome
            })
            .await;
        drop(root);
        let outcome = result
            .ok()
            .and_then(Result::ok)
            .unwrap_or(Outcome::Exited(2));
        drop(ended.send(outcome));
    });
    Ok(Some(Running {
        body: Body::Session(Session {
            outcome,
            stop: Some(Stop::Check(stop)),
        }),
        input: Box::new(tokio::io::sink()),
        outputs,
    }))
}

/// Wait for a queued call to be interrupted without occupying a worker.
async fn cancelled(cancellation: &vlied::CallCancellation) {
    while !cancellation.is_cancelled() {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}
