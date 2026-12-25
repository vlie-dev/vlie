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
use super::pipes;
use super::session::{Session, Stop};

/// Start a command on its retained workspace when its launch permits sharing.
pub(super) fn start(call: &Call, host: &DaemonHost) -> io::Result<Option<Running>> {
    let mut args = vec![OsString::from("vlie")];
    args.extend(call.args.iter().cloned());
    let Ok(cli) = Cli::try_parse_from(&args) else {
        return Ok(None);
    };
    if cli.verbose {
        return Ok(None);
    }
    let (request, _) = super::request_of(&cli);
    let (project_dir, may_sync) = match cli.command {
        Some(Commands::Check {
            project_dir,
            watch: false,
            dump_cst: false,
            no_sync,
            ..
        }) => (project_dir, !no_sync),
        Some(Commands::Bench {
            scenario: vlie::cli::BenchScenario::Query { project_dir, .. },
        }) => (project_dir, false),
        _ => return Ok(None),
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
    if may_sync && vlie_project::is_workspace_trusted(root.path()) {
        let model = vlie_project::sync::inspect_model(root.path());
        if matches!(
            model.freshness,
            Some(vlie_project::sync::Freshness::Stale { .. })
        ) || (matches!(model.model, Ok(None))
            && vlie_project::detect_project(root.path()).is_some())
        {
            return Ok(None);
        }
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
        ..Default::default()
    };
    let stop = Arc::new(vlied::CallCancellation::default());
    let cancellation = Arc::clone(&stop);
    let (ended, outcome) = oneshot::channel();
    std::thread::Builder::new()
        .name("vlie-check".to_owned())
        .stack_size(vlie_common::depth::stack_size())
        .spawn(move || {
            let scope = Scope::for_command(stderr, request, recorded_root);
            let _entered = scope.context().enter();
            crate::streams::set_stdout(writer);
            if let Some(notice) = notice {
                crate::streams::report(format_args!("{notice}"));
            }
            crate::logging::stack_warning();
            let invocation = match vlie::cli::parse(&args, crate::terminal_state(&handoff)) {
                Ok(invocation) => invocation,
                Err(code) => {
                    drop(ended.send(Outcome::Exited(code)));
                    return;
                }
            };
            let answer = workspace.run(&cancellation, |workspace| {
                if cancellation.is_cancelled() {
                    return super::session::interrupted();
                }
                workspace.set_cancellation(Some(cancellation.clone()));
                let code = cancellation.scoped(|| {
                    crate::run_command(&args, &handoff, invocation, Some((workspace, &directory)))
                });
                if cancellation.finish() {
                    // A canceled Salsa handle stays canceled; discard it.
                    *workspace = vlied::WorkspaceSession::retained();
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
            drop(ended.send(outcome));
        })?;
    Ok(Some(Running {
        body: Body::Session(Session {
            outcome,
            stop: Some(Stop::Check(stop)),
        }),
        input: Box::new(tokio::io::sink()),
        outputs,
    }))
}
