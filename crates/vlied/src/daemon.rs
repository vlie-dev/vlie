// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background daemon (`SPC-0755`): one process per user and build that
//! runs the calls of every `vlie` client, and exits once no client has been
//! connected for a while.

mod call;
mod check;
mod host;
mod launch;
mod log;
mod pipes;
mod pressure;
mod reclaim;
mod session;
mod worker;

use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinSet;
use tokio::time::Instant;
use vlie::cli::{BenchScenario, Cli, Commands};
use vlie_ipc::{Endpoint, Incoming, Listener};
use vlie_lsp::logging::{DAEMON_TARGET, RECORD_TARGET};
use vlie_project::user_config::UserConfig;

use self::host::DaemonHost;
pub(crate) use self::launch::{SERVE_ARG, launch};
pub(crate) use self::log::{RELAY_ARG, RotatingLog, relay};

/// The name a record gives the call that runs `cli`, and the workspace it
/// names, as the caller wrote it.
pub(crate) fn request_of(cli: &Cli) -> (&'static str, PathBuf) {
    let here = || PathBuf::from(".");
    match &cli.command {
        Some(Commands::Check { project_dir, .. }) => ("check", project_dir.clone()),
        Some(Commands::Bench {
            scenario: BenchScenario::Query { project_dir, .. },
        }) => ("bench query", project_dir.clone()),
        Some(Commands::Sync { project_dir, .. }) => ("sync", project_dir.clone()),
        Some(Commands::Run { workspace, .. }) => ("run", workspace.root.clone()),
        Some(Commands::Eval { workspace, .. }) => ("eval", workspace.root.clone()),
        Some(Commands::Trust { grant, revoke }) => (
            "trust",
            grant.clone().or(revoke.clone()).unwrap_or_else(here),
        ),
        Some(Commands::Fmt { paths, .. }) => ("fmt", paths.first().cloned().unwrap_or_else(here)),
        Some(Commands::Lsp { .. }) => ("lsp", here()),
        Some(Commands::Mcp { root }) => ("mcp", root.clone()),
        _ => ("command", here()),
    }
}

/// Records the daemon's stop whatever the filter says, with the workspaces it
/// held. A daemon stops only once no request is in flight.
pub(crate) fn record_stop(reason: &str, workspaces: &str) {
    tracing::info!(
        target: RECORD_TARGET,
        workspace = %workspaces,
        request = "none",
        "stopped, as {reason}"
    );
}

/// Overrides the user configuration's `[daemon] idle_timeout_secs`.
const IDLE_VAR: &str = "VLIE_DAEMON_IDLE_SECS";

/// How long the daemon outlives its last client when nothing says otherwise.
const DEFAULT_IDLE: Duration = Duration::from_secs(600);

/// How long an idle daemon waits to see a connection that has already been
/// made. The runtime reports one within a turn or two of its loop.
const PENDING_CONNECTION: Duration = Duration::from_millis(20);

/// How long the daemon waits after a failure that would repeat at once, such
/// as a full file table or a startup lock another process holds.
const RETRY: Duration = Duration::from_secs(1);

/// How often the daemon looks for memory to reclaim.
const RECLAIM: Duration = Duration::from_secs(5);

/// The threads that carry the clients' streams. Commands run in processes and
/// sessions on threads of their own, so two are plenty.
const TRANSPORT_THREADS: usize = 2;

/// Serves this user's clients until none has been connected for the idle
/// time, and returns the process's exit code. [`launch`] starts the process
/// this runs in. `log_notice` is what its log had to say about the
/// environment's filter.
pub(crate) fn serve(log_notice: Option<String>, foreground: bool) -> i32 {
    if !foreground {
        detach();
    }
    match serve_until_idle(log_notice, foreground) {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!(target: DAEMON_TARGET, "the daemon can't serve: {e}");
            1
        }
    }
}

fn serve_until_idle(log_notice: Option<String>, foreground: bool) -> std::io::Result<()> {
    let endpoint = vlie::daemon::endpoint()?;
    // A foreground daemon logs to its terminal.
    let log_path = (!foreground).then(|| vlie::daemon::log_path(&endpoint));
    if let Some(path) = &log_path {
        vlie_lsp::logging::set_process_log(RotatingLog::open(path)?);
    }
    let mut config = vlie_project::user_config::load().unwrap_or_else(|e| {
        tracing::warn!(target: DAEMON_TARGET, "ignoring the user configuration: {e}");
        UserConfig::default()
    });
    let (idle, warning) = idle_time(
        std::env::var_os(IDLE_VAR).as_deref(),
        config.daemon.idle_timeout_secs,
    );
    let memory_warning = config.daemon.override_max_memory_mb(
        std::env::var_os(vlie_project::user_config::MAX_MEMORY_VAR).as_deref(),
    );
    let budget = reclaim::budget(
        config.daemon.max_memory_mb,
        vlie_common::memory::physical_memory(),
    );
    for warning in warning.into_iter().chain(memory_warning) {
        tracing::warn!(target: DAEMON_TARGET, "{warning}");
    }
    let mut host = DaemonHost::of_this_process(log_notice);
    host.log = log_path;
    let host = Arc::new(host);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(TRANSPORT_THREADS)
        .thread_name("vlied")
        .enable_all()
        .build()?;
    let served = runtime.block_on(async {
        let signal = if foreground {
            Some(foreground_signal()?)
        } else {
            None
        };
        let listener = if foreground {
            let bound =
                vlie::daemon::while_locked(&endpoint, Duration::from_secs(30), async || {
                    if endpoint.probe().await? == vlie_ipc::EndpointState::Live {
                        return Ok::<_, std::io::Error>(None);
                    }
                    endpoint.remove_stale().await?;
                    endpoint.bind().map(Some)
                })
                .await?
                .ok_or_else(|| std::io::Error::other("startup lock is busy"))??;
            let Some(listener) = bound else {
                return Ok(());
            };
            listener
        } else {
            endpoint.bind()?
        };
        tracing::info!(
            target: DAEMON_TARGET,
            process = std::process::id(),
            build = crate::BUILD_ID,
            idle_secs = idle.as_secs(),
            "started"
        );
        pressure::watch(host.pressed.clone());
        tokio::spawn(reclaim::run(Arc::clone(&host), budget, RECLAIM));
        let reason = accept_calls(&endpoint, listener, idle, &host, signal).await;
        record_stop(reason, &host.held_workspaces());
        Ok(())
    });
    // A read of a stream nothing writes to anymore must not hold up the exit.
    runtime.shutdown_background();
    served
}

/// Register terminal signals before serving foreground clients.
#[cfg(unix)]
fn foreground_signal() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {},
            _ = terminate.recv() => {},
        }
    })
}

#[cfg(windows)]
fn foreground_signal() -> std::io::Result<impl Future<Output = ()>> {
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        let _ = interrupt.recv().await;
    })
}

/// Leaves the terminal and the session of the client that started the daemon,
/// and takes signals as a process started afresh does, because the workers
/// inherit that.
fn detach() {
    #[cfg(unix)]
    {
        if let Err(e) = rustix::process::setsid() {
            tracing::warn!(target: DAEMON_TARGET, "the daemon kept its session: {e}");
        }
        // SAFETY: `signal` with `SIG_DFL` only restores the platform's own
        // disposition, and no other thread runs yet.
        unsafe { libc::signal(libc::SIGINT, libc::SIG_DFL) };
    }
}

/// The idle time the environment `variable` or else the user configuration's
/// `configured` sets, with what to report about a value that sets none.
fn idle_time(variable: Option<&OsStr>, configured: Option<u64>) -> (Duration, Option<String>) {
    let mut warning = None;
    if let Some(value) = variable.filter(|value| !value.is_empty()) {
        match value.to_str().and_then(|value| value.trim().parse().ok()) {
            Some(secs) => return (Duration::from_secs(secs), None),
            None => {
                warning = Some(format!(
                    "ignoring {IDLE_VAR}={value:?}, which is no whole number of seconds"
                ));
            }
        }
    }
    let idle = configured.map_or(DEFAULT_IDLE, Duration::from_secs);
    (idle, warning)
}

/// Serves every client that connects, until none has been for `idle`, or
/// none is at all once the system warns of memory pressure.
async fn accept_calls(
    endpoint: &Endpoint,
    listener: Listener,
    idle: Duration,
    host: &Arc<DaemonHost>,
    signal: Option<impl Future<Output = ()>>,
) -> &'static str {
    let mut listener = listener;
    let mut clients = JoinSet::new();
    let signal = async {
        if let Some(signal) = signal {
            signal.await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    tokio::pin!(signal);
    let mut idle_since = Instant::now();
    let mut retry = Duration::ZERO;
    let mut flushing = None;
    let mut flushed = false;
    let mut pressure = host.pressed.subscribe();
    loop {
        let stopping = *host.stopping.borrow();
        let pressed = *pressure.borrow_and_update();
        if stopping && clients.is_empty() && !flushed && flushing.is_none() {
            flushing = Some(tokio::task::spawn_blocking(vlie_stubs::drain_stub_cache));
        }
        let left = if stopping || pressed {
            retry
        } else {
            idle.saturating_sub(idle_since.elapsed()).max(retry)
        };
        tokio::select! {
            // Wakes the loop, which then sees the warning.
            Ok(()) = pressure.changed(), if !pressed => {},
            () = &mut signal, if !stopping => {
                host.stopping.send_replace(true);
            },
            result = async { if let Some(task) = &mut flushing { Some(task.await) } else { None } }, if flushing.is_some() => {
                if let Some(Err(error)) = result {
                    tracing::warn!(target: DAEMON_TARGET, "the stub cache wasn't flushed: {error}");
                }
                flushing = None;
                flushed = true;
            },
            incoming = listener.accept() => match incoming {
                Ok(incoming) => {
                    clients.spawn(answer(incoming, Arc::clone(host)));
                }
                Err(vlie_ipc::Error::Peer(e)) => {
                    tracing::warn!(target: DAEMON_TARGET, "a connection was refused: {e}");
                }
                Err(e) => {
                    tracing::warn!(target: DAEMON_TARGET, "no connection can be accepted: {e}");
                    tokio::time::sleep(RETRY).await;
                }
            },
            Some(served) = clients.join_next() => {
                // A connection that only looked whether a daemon is there
                // keeps none.
                if !matches!(served, Ok(Served::Nothing)) {
                    idle_since = Instant::now();
                }
                retry = Duration::ZERO;
            }
            () = tokio::time::sleep(left), if clients.is_empty() && (!stopping || flushed) => {
                match retire(endpoint, listener, stopping).await {
                    Retired::Yes => return if stopping {
                        "shutdown was requested"
                    } else if pressed {
                        "the system reports memory pressure"
                    } else {
                        "no client is connected"
                    },
                    Retired::Client(kept, incoming) => {
                        listener = kept;
                        clients.spawn(answer(*incoming, Arc::clone(host)));
                    }
                    Retired::Later(kept) => {
                        listener = kept;
                        retry = RETRY;
                    }
                }
            }
        }
    }
}

/// What became of an idle daemon's attempt to end.
enum Retired {
    /// It listens no longer.
    Yes,
    /// A client connected in between.
    Client(Listener, Box<Incoming>),
    /// Another process holds the startup lock, so a client may be about to
    /// connect.
    Later(Listener),
}

/// Stops listening, under the startup lock, unless a client connected in
/// between.
///
/// A client that connects after the last look finds its connection closed
/// before the handshake, which it takes for no daemon, and waits for the lock
/// to start one.
async fn retire(endpoint: &Endpoint, listener: Listener, stopping: bool) -> Retired {
    let mut listening = Some(listener);
    let client = vlie::daemon::while_locked(endpoint, Duration::ZERO, async || {
        let listener = listening.as_ref()?;
        if let Some(incoming) = pending(listener).await {
            return Some(incoming);
        }
        // The next process starts from the stubs this one parsed (REQ-3114).
        // Clients that connect meanwhile wait in the listener's queue.
        if !stopping {
            let flushed = tokio::task::spawn_blocking(vlie_stubs::flush_stub_cache).await;
            if let Err(e) = flushed {
                tracing::warn!(target: DAEMON_TARGET, "the stub cache wasn't flushed: {e}");
            }
        }
        if let Some(incoming) = pending(listener).await {
            return Some(incoming);
        }
        if let Some(Err(e)) = listening.take().map(Listener::close) {
            tracing::warn!(target: DAEMON_TARGET, "the socket stays behind: {e}");
        }
        None
    })
    .await;
    match (listening, client) {
        (None, _) => Retired::Yes,
        (Some(listener), Ok(Some(Some(incoming)))) => Retired::Client(listener, Box::new(incoming)),
        (Some(listener), Ok(_)) => Retired::Later(listener),
        // The run directory is gone, and the socket with it, so no client
        // can reach this daemon again.
        (Some(_), Err(e)) => {
            tracing::warn!(target: DAEMON_TARGET, "the startup lock can't be taken: {e}");
            Retired::Yes
        }
    }
}

/// A connection that waits in the listener's queue.
async fn pending(listener: &Listener) -> Option<Incoming> {
    tokio::time::timeout(PENDING_CONNECTION, listener.accept())
        .await
        .ok()?
        .ok()
}

/// What a connection was for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Served {
    Call,
    /// It ended without a handshake, as a look for a daemon does.
    Nothing,
}

async fn answer(incoming: Incoming, host: Arc<DaemonHost>) -> Served {
    let _connected = host.connected();
    match incoming.handshake().await {
        Ok(channel) => {
            call::answer(channel, &host).await;
            Served::Call
        }
        Err(vlie_ipc::Error::Closed) => Served::Nothing,
        Err(e) => {
            tracing::warn!(target: DAEMON_TARGET, "a client was refused: {e}");
            Served::Nothing
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A warning from any platform's source ends a daemon with no client,
    /// long before its idle time.
    #[test]
    fn a_warned_daemon_with_no_client_exits() {
        // A socket's path is short, and so is this one, with every ancestor
        // of it trusted.
        #[cfg(unix)]
        let dir = {
            use std::os::unix::fs::PermissionsExt as _;
            tempfile::Builder::new()
                .permissions(std::fs::Permissions::from_mode(0o700))
                .tempdir_in(std::path::Path::new("/tmp").canonicalize().unwrap())
                .unwrap()
        };
        #[cfg(not(unix))]
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::in_directory("test", dir.path()).unwrap();
        endpoint.create_run_dir().unwrap();
        let host = Arc::new(DaemonHost::of_this_process(None));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let why = runtime.block_on(async {
            let listener = endpoint.bind().unwrap();
            host.pressed.send_replace(true);
            let idle = Duration::from_secs(3600);
            let signal = None::<std::future::Ready<()>>;
            accept_calls(&endpoint, listener, idle, &host, signal).await
        });
        assert_eq!(why, "the system reports memory pressure");
    }

    /// A record names the workspace the command was pointed at.
    #[test]
    fn a_request_names_the_workspace_of_its_command() {
        use clap::Parser as _;

        for (args, request, workspace) in [
            (&["check", "a"][..], "check", "a"),
            (&["sync", "--project-dir", "a"], "sync", "a"),
            (&["run", "--root", "a", "x"], "run", "a"),
            (&["eval", "--root", "a", "1"], "eval", "a"),
            (&["trust", "--grant", "a"], "trust", "a"),
            (&["trust", "--revoke", "a"], "trust", "a"),
            (&["fmt", "a"], "fmt", "a"),
            (&["lsp"], "lsp", "."),
            (&["mcp", "--root", "a"], "mcp", "a"),
        ] {
            let cli = Cli::try_parse_from(["vlie"].iter().chain(args)).expect("parses");
            assert_eq!(
                request_of(&cli),
                (request, PathBuf::from(workspace)),
                "{args:?}"
            );
        }
    }

    /// The environment outranks the user configuration, and a value that is
    /// no number is reported rather than taken for zero.
    #[test]
    fn the_idle_time_comes_from_the_environment_then_the_user_configuration() {
        for (variable, config, secs, warned) in [
            (None, None, 600, false),
            (None, Some(30), 30, false),
            (Some("5"), Some(30), 5, false),
            (Some("0"), None, 0, false),
            (Some(""), Some(30), 30, false),
            (Some("ten"), Some(30), 30, true),
            (Some("-1"), None, 600, true),
        ] {
            let (idle, warning) = idle_time(variable.map(OsStr::new), config);
            let case = format!("{variable:?} over {config:?}");
            assert_eq!(idle, Duration::from_secs(secs), "{case}");
            assert_eq!(warning.is_some(), warned, "{case}: {warning:?}");
        }
    }
}
