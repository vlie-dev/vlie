// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit daemon lifecycle and inspection commands.

use std::io::{self, Write as _};

use vlie::cli::{DaemonCommand, OutputFormat};
use vlie::daemon::{self, Control, ControlReply};
use vlie_ipc::Message;

use super::connect;
use crate::engine;

/// Execute an explicit administration command and return its CLI exit code.
pub(crate) fn manage(command: DaemonCommand, format: OutputFormat, verbose: bool) -> i32 {
    let foreground = matches!(command, DaemonCommand::Start { foreground: true });
    if !foreground {
        crate::init_local_log(verbose);
    }
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
        .and_then(|runtime| runtime.block_on(run(command, format, verbose)));
    match result {
        Ok(code) => code,
        Err(error) => {
            if foreground {
                crate::init_local_log(verbose);
            }
            super::report(&error);
            2
        }
    }
}

async fn run(command: DaemonCommand, format: OutputFormat, verbose: bool) -> Result<i32, String> {
    if std::env::var_os(super::ADDRESS_VAR).is_some() {
        return Err("remote daemon administration is unavailable".into());
    }
    let endpoint = daemon::endpoint().map_err(|e| e.to_string())?;
    let channel = connect::running(&endpoint)
        .await
        .map_err(|e| e.to_string())?;
    if let DaemonCommand::Start { foreground } = command {
        if channel.is_none() {
            let engine = engine::sibling().map_err(|e| e.to_string())?;
            engine::check_build(&engine).map_err(|e| e.to_string())?;
            if foreground {
                let handoff = vlie::handoff::Handoff {
                    client_build_id: Some(vlie::BUILD_ID.to_owned()),
                    ..Default::default()
                };
                let mut command = std::process::Command::new(engine);
                command.arg("--foreground").args(handoff.to_args());
                if verbose {
                    command.arg("--verbose");
                }
                #[cfg(unix)]
                {
                    use std::os::unix::process::CommandExt as _;
                    return Err(command.exec().to_string());
                }
                #[cfg(windows)]
                {
                    // Both processes receive the console event; the engine drains.
                    let _interrupt = tokio::signal::windows::ctrl_c().map_err(|e| e.to_string())?;
                    let status = command.status().map_err(|e| e.to_string())?;
                    return Ok(status.code().unwrap_or(2));
                }
            }
            connect::connect(&engine).await.map_err(|e| e.0)?;
        } else if foreground {
            // No engine handoff occurs when the daemon is already running.
            crate::init_local_log(verbose);
        }
        return Ok(0);
    }
    let request = match command {
        DaemonCommand::Status => Control::Status,
        DaemonCommand::List => Control::List,
        DaemonCommand::Evict { path } => Control::Evict(
            std::env::current_dir()
                .map_err(|e| e.to_string())?
                .join(path)
                .into_os_string(),
        ),
        DaemonCommand::Stop => Control::Stop,
        DaemonCommand::Gc => Control::Gc,
        DaemonCommand::Start { .. } => return Ok(0),
    };
    let Some(mut channel) = channel else {
        if matches!(request, Control::Status | Control::List) {
            let output = if format == OutputFormat::Json {
                r#"{"running":false}"#
            } else {
                "No daemon running."
            };
            writeln!(io::stdout(), "{output}").map_err(|e| e.to_string())?;
        }
        return Ok(0);
    };
    let payload = daemon::to_payload(&request).map_err(|e| e.to_string())?;
    channel
        .send(&Message::Request {
            id: daemon::CALL_ID,
            method: daemon::CONTROL_METHOD.to_owned(),
            payload,
        })
        .await
        .map_err(|e| e.to_string())?;
    let Some(Message::Response {
        id: daemon::CALL_ID,
        payload,
    }) = channel.receive().await.map_err(|e| e.to_string())?
    else {
        return Err("daemon did not answer the administration request".into());
    };
    let response: ControlReply = daemon::from_payload(&payload).map_err(|e| e.to_string())?;
    render(response, format).map_err(|e| e.to_string())?;
    Ok(0)
}

fn render(response: ControlReply, format: OutputFormat) -> io::Result<()> {
    let mut out = io::stdout().lock();
    match response {
        ControlReply::Status(status) if format == OutputFormat::Json => {
            writeln!(out, "{}", serde_json::to_string(&status)?)
        }
        ControlReply::Status(status) => {
            let rss = status
                .rss_bytes
                .map_or_else(|| "unavailable".into(), |bytes| format!("{bytes} bytes"));
            writeln!(
                out,
                "PID: {}\nUptime: {} s\nRSS: {}\nStub memo: {} entries\nSessions: {}\nConnected clients: {}",
                status.pid,
                status.uptime_secs,
                rss,
                status.stub_memo_size,
                status.sessions.len(),
                status.connected_clients
            )?;
            write_sessions(&mut out, &status.sessions)
        }
        ControlReply::List(sessions) if format == OutputFormat::Json => {
            writeln!(out, "{}", serde_json::to_string(&sessions)?)
        }
        ControlReply::List(sessions) => write_sessions(&mut out, &sessions),
        ControlReply::BufferPaths(_) => Err(io::Error::other("unexpected buffer paths")),
        ControlReply::Done => Ok(()),
        ControlReply::Error(error) => Err(io::Error::other(error)),
    }
}

fn write_sessions(out: &mut dyn io::Write, sessions: &[daemon::SessionInfo]) -> io::Result<()> {
    for session in sessions {
        let kind = match session.kind {
            daemon::SessionKind::Check => "check",
            daemon::SessionKind::Lsp => "lsp",
        };
        let files = session
            .files
            .map_or_else(|| "unavailable".into(), |n| format!("{n}"));
        let memory = session
            .memory_bytes
            .map_or_else(|| "unavailable".into(), |n| format!("{n}"));
        writeln!(
            out,
            "{}\t{}\t{}\t{} files\t{} bytes",
            session.root,
            kind,
            if session.hibernated {
                "hibernated"
            } else if session.busy {
                "busy"
            } else {
                "idle"
            },
            files,
            memory
        )?;
    }
    Ok(())
}
