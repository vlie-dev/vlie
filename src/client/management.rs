// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit daemon lifecycle and inspection commands.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use vlie_agent_setup::agents::HostEnv;
use vlie_agent_setup::command::{DaemonEnv, Host, drift_notice};
use vlie::cli::{DaemonCommand, LogFormat, OutputFormat};
use vlie::daemon::{self, Control, ControlReply};
use vlie_ipc::{Channel, Message};

use super::connect;
use crate::engine;

mod logs;

/// Execute an explicit administration command and return its CLI exit code.
pub(crate) fn manage(
    command: DaemonCommand,
    format: OutputFormat,
    elsewhere: bool,
    token_file: Option<&Path>,
    verbose: bool,
    log_format: LogFormat,
) -> i32 {
    let foreground = matches!(
        command,
        DaemonCommand::Start {
            foreground: true,
            ..
        }
    );
    if !foreground {
        crate::init_local_log(verbose, log_format);
    }
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
        .and_then(|runtime| {
            check_local_administration(elsewhere)?;
            match command {
                DaemonCommand::Start {
                    foreground,
                    listen,
                    allow_roots,
                    token_roots,
                    library_roots,
                } if listen.is_some()
                    || !allow_roots.is_empty()
                    || !token_roots.is_empty()
                    || !library_roots.is_empty() =>
                {
                    let mut args = Vec::new();
                    if let Some(address) = listen {
                        args.extend(["--listen".into(), address.into()]);
                    }
                    if let Some(file) = token_file {
                        args.extend(["--token-file".into(), file.as_os_str().to_owned()]);
                    }
                    for (flag, roots) in [
                        ("--allow-root", allow_roots),
                        ("--token-root", token_roots),
                        ("--allow-library-root", library_roots),
                    ] {
                        for root in roots {
                            args.extend([flag.into(), root.into_os_string()]);
                        }
                    }
                    listen_at(foreground, &args, verbose, log_format)
                }
                command => runtime.block_on(run(command, format, verbose, log_format)),
            }
        });
    match result {
        Ok(code) => code,
        Err(error) => {
            if foreground {
                crate::init_local_log(verbose, log_format);
            }
            super::report(&error);
            2
        }
    }
}

fn check_local_administration(elsewhere: bool) -> Result<(), String> {
    if elsewhere {
        return Err("remote daemon administration is unavailable".into());
    }
    Ok(())
}

/// Starts a daemon with explicit listener or root grants. The engine takes
/// the startup lock itself and checks any daemon already serving the build.
fn listen_at(
    foreground: bool,
    args: &[std::ffi::OsString],
    verbose: bool,
    log_format: LogFormat,
) -> Result<i32, String> {
    let engine = engine::sibling().map_err(|e| e.to_string())?;
    engine::check_build(&engine).map_err(|e| e.to_string())?;
    let mut command = std::process::Command::new(engine);
    command.arg(if foreground {
        "--foreground"
    } else {
        "--background"
    });
    if foreground && verbose {
        command.arg("--verbose");
    }
    if foreground && log_format == LogFormat::Json {
        command.args(["--log-format", "json"]);
    }
    command.args(args);
    // The engine gets this process's streams by name. The handles they were
    // copied from would go to the daemon too, which would keep a pipe to them
    // open long after the command ended.
    #[cfg(windows)]
    if !foreground {
        vlie::handoff::console::withhold_streams();
    }
    let status = command.status().map_err(|e| e.to_string())?;
    Ok(status.code().unwrap_or(2))
}

async fn run(
    command: DaemonCommand,
    format: OutputFormat,
    verbose: bool,
    log_format: LogFormat,
) -> Result<i32, String> {
    let endpoint = daemon::endpoint().map_err(|e| e.to_string())?;
    if let DaemonCommand::Logs { follow, lines, .. } = command {
        return logs::print(&endpoint, follow, lines).await;
    }
    let channel = connect::running(&endpoint)
        .await
        .map_err(|e| e.to_string())?;
    if let DaemonCommand::Start { foreground, .. } = command {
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
                if log_format == LogFormat::Json {
                    command.args(["--log-format", "json"]);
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
            crate::init_local_log(verbose, log_format);
        }
        return Ok(0);
    }
    if let DaemonCommand::Trace { output, seconds } = command {
        let Some(channel) = channel else {
            return Err("no daemon running".into());
        };
        let output = std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(output);
        return record_trace(channel, output, seconds, format).await;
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
        DaemonCommand::Start { .. } | DaemonCommand::Logs { .. } | DaemonCommand::Trace { .. } => {
            return Ok(0);
        }
    };
    let Some(mut channel) = channel else {
        match request {
            Control::Status => {
                let log = daemon::log_path(&endpoint).display().to_string();
                let drift = agent_drift_notice();
                let output = if format == OutputFormat::Json {
                    let mut value = serde_json::json!({"running": false, "log": log});
                    if let Some(notice) = drift {
                        value["agent_drift"] = notice.into();
                    }
                    value.to_string()
                } else if let Some(notice) = drift {
                    format!("No daemon running.\nLog: {log}\n{notice}")
                } else {
                    format!("No daemon running.\nLog: {log}")
                };
                writeln!(io::stdout(), "{output}").map_err(|e| e.to_string())?;
            }
            Control::List => {
                let output = if format == OutputFormat::Json {
                    r#"{"running":false}"#
                } else {
                    "No daemon running."
                };
                writeln!(io::stdout(), "{output}").map_err(|e| e.to_string())?;
            }
            Control::Evict(_)
            | Control::Stop
            | Control::Gc
            | Control::BufferPaths { .. }
            | Control::EditorBuffers { .. }
            | Control::UnsavedOverlays { .. }
            | Control::EditorSession { .. }
            | Control::Serves { .. }
            | Control::Trace { .. } => {}
        }
        return Ok(0);
    };
    let response = ask(&mut channel, &request).await?;
    render(response, format).map_err(|e| e.to_string())?;
    Ok(0)
}

/// Sends one administration request and reads its reply.
pub(super) async fn ask(channel: &mut Channel, request: &Control) -> Result<ControlReply, String> {
    let payload = daemon::to_payload(request).map_err(|e| e.to_string())?;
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
    daemon::from_payload(&payload).map_err(|e| e.to_string())
}

async fn record_trace(
    mut channel: Channel,
    output: PathBuf,
    seconds: Option<u64>,
    format: OutputFormat,
) -> Result<i32, String> {
    // Install SIGINT/SIGTERM handlers before announcing that recording has
    // started so an immediate Ctrl+C triggers graceful trace finalization
    // instead of terminating the process with the default disposition.
    let stop_signal = trace_stop_signal()?;
    tokio::pin!(stop_signal);
    let request = Control::Trace {
        output: output.into_os_string(),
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
    match channel.receive().await.map_err(|e| e.to_string())? {
        Some(Message::Progress {
            id: daemon::CALL_ID,
            ..
        }) => {
            tracing::info!(target: "vlie::client", "recording daemon trace");
        }
        Some(Message::Response {
            id: daemon::CALL_ID,
            payload,
        }) => {
            let response: ControlReply =
                daemon::from_payload(&payload).map_err(|e| e.to_string())?;
            render(response, format).map_err(|e| e.to_string())?;
            return Ok(0);
        }
        _ => return Err("daemon did not start trace recording".into()),
    }
    let timer = async {
        match seconds {
            Some(secs) => tokio::time::sleep(Duration::from_secs(secs)).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::pin!(timer);
    tokio::select! {
        () = &mut stop_signal => {}
        () = &mut timer => {}
        incoming = channel.receive() => {
            let Some(Message::Response {
                id: daemon::CALL_ID,
                payload,
            }) = incoming.map_err(|e| e.to_string())?
            else {
                return Err("daemon closed before finishing trace recording".into());
            };
            let response: ControlReply =
                daemon::from_payload(&payload).map_err(|e| e.to_string())?;
            render(response, format).map_err(|e| e.to_string())?;
            return Ok(0);
        }
    }
    channel
        .send(&Message::Cancel {
            id: daemon::CALL_ID,
        })
        .await
        .map_err(|e| e.to_string())?;
    let Some(Message::Response {
        id: daemon::CALL_ID,
        payload,
    }) = channel.receive().await.map_err(|e| e.to_string())?
    else {
        return Err("daemon did not confirm trace completion".into());
    };
    let response: ControlReply = daemon::from_payload(&payload).map_err(|e| e.to_string())?;
    render(response, format).map_err(|e| e.to_string())?;
    Ok(0)
}

#[cfg(unix)]
fn trace_stop_signal() -> Result<impl std::future::Future<Output = ()>, String> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|e| e.to_string())?;
    let mut terminate = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

#[cfg(windows)]
fn trace_stop_signal() -> Result<impl std::future::Future<Output = ()>, String> {
    let mut interrupt = tokio::signal::windows::ctrl_c().map_err(|e| e.to_string())?;
    Ok(async move {
        let _ = interrupt.recv().await;
    })
}

fn render(response: ControlReply, format: OutputFormat) -> io::Result<()> {
    let mut out = io::stdout().lock();
    match response {
        ControlReply::Status(status) if format == OutputFormat::Json => {
            // Display only: the channel carries the path as it is.
            let log = status
                .log
                .as_ref()
                .map(|log| log.to_string_lossy().into_owned());
            let mut value = serde_json::to_value(&status)?;
            value["log"] = log.into();
            if let Some(notice) = agent_drift_notice() {
                value["agent_drift"] = notice.into();
            }
            writeln!(out, "{value}")
        }
        ControlReply::Status(status) => {
            let rss = status
                .rss_bytes
                .map_or_else(|| "unavailable".into(), |bytes| format!("{bytes} bytes"));
            writeln!(
                out,
                "PID: {}\nUptime: {} s\nRSS: {}\nStub memo: {} entries\nSessions: {}\nConnected clients: {}\nReconnects: {}\nLog: {}",
                status.pid,
                status.uptime_secs,
                rss,
                status.stub_memo_size,
                status.sessions.len(),
                status.connected_clients,
                status.reconnects,
                status.log.as_ref().map_or_else(
                    || "standard error of the foreground daemon".into(),
                    |log| log.to_string_lossy()
                )
            )?;
            write_sessions(&mut out, &status.sessions)?;
            if let Some(notice) = agent_drift_notice() {
                writeln!(out, "{notice}")?;
            }
            Ok(())
        }
        ControlReply::List(sessions) if format == OutputFormat::Json => {
            writeln!(out, "{}", serde_json::to_string(&sessions)?)
        }
        ControlReply::List(sessions) => write_sessions(&mut out, &sessions),
        ControlReply::BufferPaths(_)
        | ControlReply::EditorBuffers(_)
        | ControlReply::UnsavedOverlays(_) => Err(io::Error::other("unexpected editor buffers")),
        ControlReply::Done | ControlReply::Serves(_) => Ok(()),
        ControlReply::Error(error) => Err(io::Error::other(error)),
    }
}

fn agent_drift_notice() -> Option<String> {
    let project_root = std::env::current_dir().unwrap_or_default();
    let host = Host {
        env: HostEnv::from_process(),
        project_root,
        daemon: DaemonEnv::default(),
        build_id: vlie::BUILD_ID,
    };
    drift_notice(&host)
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
        let group = session
            .repo_group
            .as_deref()
            .map_or("-", |hex| &hex[..hex.floor_char_boundary(8)]);
        let shared = session
            .shared_entries
            .map_or_else(|| "-".into(), |n| format!("{n}"));
        let delta = session
            .delta_files
            .map_or_else(|| "-".into(), |n| format!("{n}"));
        writeln!(
            out,
            "{}\t{}\t{}\t{} files\t{} bytes\tgroup {}\t{} shared\tdelta {}",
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
            memory,
            group,
            shared,
            delta
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_sessions_handles_non_ascii_repo_group_without_panicking() {
        let session = daemon::SessionInfo {
            root: "/work".to_owned(),
            kind: daemon::SessionKind::Check,
            busy: false,
            hibernated: false,
            files: Some(12),
            memory_bytes: None,
            repo_group: Some("ééééé".to_owned()),
            shared_entries: None,
            delta_files: None,
        };
        let mut out = Vec::new();
        write_sessions(&mut out, &[session]).unwrap();
        let rendered = String::from_utf8(out).unwrap();
        assert!(rendered.contains("group éééé\t"), "{rendered}");
    }

    async fn channel_pair() -> (tempfile::TempDir, Channel, Channel) {
        let directory = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(
            directory.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let endpoint = vlie_ipc::Endpoint::in_directory("mgmt-test", directory.path()).unwrap();
        endpoint.create_run_dir().unwrap();
        let listener = endpoint.bind().unwrap();
        let (client, server) = tokio::join!(endpoint.connect(), async {
            listener.accept().await.unwrap().handshake().await.unwrap()
        });
        (directory, client.unwrap(), server)
    }

    #[test]
    fn remote_daemon_administration_is_refused() {
        assert_eq!(
            check_local_administration(true).unwrap_err(),
            "remote daemon administration is unavailable"
        );
        assert!(check_local_administration(false).is_ok());
        assert_eq!(
            manage(
                DaemonCommand::Status,
                OutputFormat::Text,
                true,
                None,
                false,
                LogFormat::Human
            ),
            2
        );
    }

    #[tokio::test]
    async fn ask_and_record_trace_report_missing_daemon_replies() {
        // `ask` fails when the daemon closes without answering.
        let (_dir, mut client, server) = channel_pair().await;
        let ((), err) = tokio::join!(
            async {
                let mut server = server;
                let _ = server.receive().await;
                drop(server);
            },
            ask(&mut client, &Control::Status)
        );
        assert_eq!(
            err.unwrap_err(),
            "daemon did not answer the administration request"
        );

        // `record_trace` fails when the daemon closes before confirming start.
        let (_dir, client, server) = channel_pair().await;
        let ((), err) = tokio::join!(
            async {
                let mut server = server;
                let _ = server.receive().await;
                drop(server);
            },
            record_trace(
                client,
                PathBuf::from("trace.json"),
                Some(1),
                OutputFormat::Text
            )
        );
        assert_eq!(err.unwrap_err(), "daemon did not start trace recording");

        // `record_trace` fails when the daemon closes mid-recording.
        let (_dir, client, server) = channel_pair().await;
        let ((), err) = tokio::join!(
            async {
                let mut server = server;
                let _ = server.receive().await;
                server
                    .send(&Message::Progress {
                        id: daemon::CALL_ID,
                        payload: Vec::new(),
                    })
                    .await
                    .unwrap();
                drop(server);
            },
            record_trace(
                client,
                PathBuf::from("trace.json"),
                None,
                OutputFormat::Text
            )
        );
        assert_eq!(
            err.unwrap_err(),
            "daemon closed before finishing trace recording"
        );

        // `record_trace` fails when the daemon does not confirm completion after Cancel.
        let (_dir, client, server) = channel_pair().await;
        let ((), err) = tokio::join!(
            async {
                let mut server = server;
                let _ = server.receive().await;
                server
                    .send(&Message::Progress {
                        id: daemon::CALL_ID,
                        payload: Vec::new(),
                    })
                    .await
                    .unwrap();
                let _ = server.receive().await; // Cancel
                drop(server);
            },
            record_trace(
                client,
                PathBuf::from("trace.json"),
                Some(0),
                OutputFormat::Text
            )
        );
        assert_eq!(err.unwrap_err(), "daemon did not confirm trace completion");
    }

    #[test]
    fn render_reports_unexpected_buffer_and_error_replies() {
        let err = render(ControlReply::BufferPaths(Vec::new()), OutputFormat::Text)
            .expect_err("buffer reply is unexpected for CLI administration");
        assert!(
            err.to_string().contains("unexpected editor buffers"),
            "{err}"
        );

        let err = render(ControlReply::Error("cannot gc".into()), OutputFormat::Text)
            .expect_err("daemon error reply must fail");
        assert!(err.to_string().contains("cannot gc"), "{err}");
    }
}
