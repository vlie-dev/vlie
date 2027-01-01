// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Script calls share the daemon's execution lanes and their own streams.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::Parser;
use tokio::sync::oneshot;
use vlie::cli::{Cli, Commands, TransactionMode};
use vlie::daemon::{Call, Outcome};
use vlie_ipc::StreamKind;
use vlie_lsp::logging::Scope;
use vlie_runtime::scheduler::Lane;

use super::call::{Body, Running, outcome_status};
use super::host::{CanonicalRoot, DaemonHost};
use super::session::{Session, Stop, interrupted};
use crate::script_cli;
use vlied_logging::trace::RequestTrace;
use vlied_transport::pipes;

/// Start a script that can run with the daemon's launch environment.
pub(super) fn start(
    call: &Call,
    host: &DaemonHost,
    trace: &RequestTrace,
) -> io::Result<Option<Running>> {
    let args = std::iter::once(std::ffi::OsString::from("vlie")).chain(call.args.iter().cloned());
    let Ok(cli) = Cli::try_parse_from(args) else {
        return Ok(None);
    };
    let (request, _) = vlied_logging::request_of(&cli);
    let (source, arguments, target, evaluation, mut transform) = match cli.command {
        Some(Commands::Run {
            script,
            args,
            workspace,
            evaluation,
            transform,
        }) => (
            Source::Run(script),
            args,
            workspace,
            evaluation,
            Some(transform),
        ),
        Some(Commands::Eval {
            code,
            workspace,
            evaluation,
        }) => (Source::Eval(code), Vec::new(), workspace, evaluation, None),
        _ => return Ok(None),
    };
    let directory = PathBuf::from(&call.directory);
    if !directory.is_absolute() {
        return Ok(None);
    }
    if let Some(path) = transform.as_mut().and_then(|options| options.diff.as_mut()) {
        *path = directory.join(&*path);
    }
    let root = directory.join(&target.root);
    if !root.is_dir() {
        return Ok(None);
    }
    // External builds still need a worker process so signals reach the entire
    // build process group, as for a check.
    if !target.no_sync && target.base.is_none() && super::host::needs_worker_for_sync(&root) {
        return Ok(None);
    }
    let slot = if matches!(evaluation.mode, TransactionMode::Commit) {
        Some(host.workspace(CanonicalRoot::new(&root)?))
    } else {
        None
    };
    let (stdout, writer) = pipes::output()?;
    let mut outputs = vec![(StreamKind::Stdout, stdout)];
    let stderr = if call.one_stream {
        writer.try_clone()?
    } else {
        let (stderr, writer) = pipes::output()?;
        outputs.push((StreamKind::Stderr, stderr));
        writer
    };
    let recorded_root = root.canonicalize().unwrap_or_else(|_| root.clone());
    let scope = Scope::for_command_with_request_id(
        stderr,
        request,
        recorded_root.clone(),
        call.request_id.as_str(),
    );
    let config = cli.config.map(|path| directory.join(path));
    let quiet = cli.quiet;
    let format = cli.format;
    let stderr_terminal = call.stderr_terminal;
    let no_sync = target.no_sync;
    let base = target.base.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let scheduler = host.scheduler.clone();
    let (ended, outcome) = oneshot::channel();
    let explore_writer = writer.try_clone()?;
    let notice = host.log_notice().map(str::to_owned);
    let trace = trace.clone();
    trace.set_workspace(recorded_root.to_string_lossy().into_owned());
    trace.set_session_kind("script");
    // Exploration can answer a script without ever taking a batch permit.
    // Trace its own admission and work as well as the semantic pass.
    trace.begin_phase("slot_wait", Some("script"), None);
    tokio::spawn(async move {
        let explored = scheduler
            .submit(Lane::Interactive, {
                let scope = scope.clone();
                let root = root.clone();
                let cancelled = cancelled.clone();
                let trace = trace.clone();
                move || {
                    trace.end_phase("ok");
                    trace.begin_phase("work", Some("script"), None);
                    let _scope = scope.context().enter();
                    let _stdout = crate::streams::set_stdout(explore_writer);
                    if let Some(notice) = notice {
                        crate::streams::report(format_args!("{notice}"));
                    }
                    vlied_logging::stack_warning();
                    tracing::info!(target: "vlied", "running command");
                    let script = match source {
                        Source::Run(name) => script_cli::prepare_run(&name, &root, &directory),
                        Source::Eval(code) => script_cli::prepare_eval(&code, &root),
                    }?;
                    let options = script_cli::Options {
                        config: None,
                        quiet,
                        format,
                        stderr_terminal,
                        evaluation,
                        transform: transform.as_ref(),
                        editor: None,
                    };
                    let script = script_cli::configure(script, &root, &target, options)?;
                    if let Some(code) =
                        script_cli::explore(&root, &script, &arguments, options, &cancelled)
                    {
                        return Err(code);
                    }
                    Ok((script, arguments, transform))
                }
            })
            .await;
        let explored_status = match &explored {
            Ok(Ok(Ok(_))) if !cancelled.load(Ordering::Acquire) => "ok",
            Ok(Ok(Err(code))) => outcome_status(
                &Outcome::Exited(*code),
                cancelled.load(Ordering::Acquire),
                false,
            ),
            _ if cancelled.load(Ordering::Acquire) => "cancelled",
            _ => "failed",
        };
        trace.end_phase(explored_status);
        let outcome = match explored {
            Ok(Ok(Ok((script, arguments, transform)))) => {
                trace.begin_phase("slot_wait", Some("script"), None);
                tracing::debug!(target: vlie_lsp::logging::DAEMON_TARGET, "semantic script waiting for batch admission");
                let permit = tokio::select! {
                    permit = scheduler.batch().acquire_owned() => permit.ok(),
                    () = wait_cancelled(&cancelled) => None,
                };
                let outcome = if let Some(permit) = permit {
                    let script_cancelled = cancelled.clone();
                    let command_scope = scope.clone();
                    let work_trace = trace.clone();
                    scheduler
                        .submit(Lane::Batch, move || {
                            let _permit = permit;
                            work_trace.end_phase("ok");
                            work_trace.begin_phase("work", Some("script"), None);
                            tracing::debug!(target: vlie_lsp::logging::DAEMON_TARGET, "semantic script admitted");
                            let _scope = command_scope.context().enter();
                            let _stdout = crate::streams::set_stdout(writer);
                            if script_cancelled.load(Ordering::Acquire) {
                                return interrupted();
                            }
                            let editor = slot.as_ref().and_then(|slot| slot.editor());
                            let code = script_cli::evaluate_workspace(
                                &root,
                                no_sync,
                                base.as_deref(),
                                &script,
                                &arguments,
                                script_cli::Options {
                                    config: config.as_deref(),
                                    quiet,
                                    format,
                                    stderr_terminal,
                                    transform: transform.as_ref(),
                                    evaluation,
                                    editor: editor.as_ref(),
                                },
                                &script_cancelled,
                            );
                            if script_cancelled.load(Ordering::Acquire) {
                                interrupted()
                            } else {
                                Outcome::Exited(code)
                            }
                        })
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or_else(|| panicked(&scope, &cancelled))
                } else {
                    interrupted()
                };
                trace.end_phase(outcome_status(
                    &outcome,
                    cancelled.load(Ordering::Acquire),
                    false,
                ));
                outcome
            }
            Ok(Ok(Err(code))) => Outcome::Exited(code),
            _ => panicked(&scope, &cancelled),
        };
        drop(ended.send(if cancelled.load(Ordering::Acquire) {
            interrupted()
        } else {
            outcome
        }));
    });
    Ok(Some(Running {
        body: Body::Session(Session {
            outcome,
            stop: Some(Stop::Script(stop)),
        }),
        input: Box::new(tokio::io::sink()),
        outputs,
    }))
}

enum Source {
    Run(String),
    Eval(String),
}

async fn wait_cancelled(cancelled: &AtomicBool) {
    while !cancelled.load(Ordering::Acquire) {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

fn panicked(scope: &Scope, cancelled: &AtomicBool) -> Outcome {
    if cancelled.load(Ordering::Acquire) {
        return interrupted();
    }
    let _scope = scope.context().enter();
    crate::streams::report(format_args!(
        "Error: internal failure; the analysis panicked"
    ));
    Outcome::Exited(2)
}
