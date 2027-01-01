// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background daemon (`SPC-0755`): one process per user and build that
//! runs the calls of every `vlie` client, and exits once no client has been
//! connected for a while.

mod call;
mod check;
mod editors;
mod host;
mod launch;
mod listen;
mod log;
mod mcp;
mod path_stream;
mod paths;
mod pipes;
mod pressure;
mod reclaim;
mod root_watch;
mod script;
mod session;
pub(crate) mod trace;
mod worker;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinSet;
use tokio::time::Instant;
use vlie::cli::{BenchScenario, Cli, Commands};
use vlie_ipc::Endpoint;
use vlie_lsp::logging::{DAEMON_TARGET, RECORD_TARGET};
use vlie_sync_dispatch::config::{DEFAULT_IDLE_TIMEOUT_SECS, DaemonConfig};

use self::host::DaemonHost;
pub(crate) use self::launch::{SERVE_ARG, launch};
pub(crate) use self::log::{RELAY_ARG, RotatingLog, relay};

/// The name a record gives the call that runs `cli`, and the workspace it
/// names, as the caller wrote it.
pub(crate) fn request_of(cli: &Cli) -> (&'static str, PathBuf) {
    let here = || PathBuf::from(".");
    match &cli.command {
        Some(Commands::Check(check)) => ("check", check.project.clone()),
        Some(Commands::Bench {
            scenario: BenchScenario::Query { project_dir, .. },
        }) => ("bench query", project_dir.clone()),
        Some(Commands::Sync { project_dir, .. }) => ("sync", project_dir.clone()),
        Some(Commands::Run { workspace, .. }) => ("run", workspace.root.clone()),
        Some(Commands::Eval { workspace, .. }) => ("eval", workspace.root.clone()),
        Some(Commands::Def(query)) => ("def", query.workspace.root.clone()),
        Some(Commands::TypeDef(query)) => ("type-def", query.workspace.root.clone()),
        Some(Commands::Impls(query)) => ("impls", query.workspace.root.clone()),
        Some(Commands::Refs(query)) => ("refs", query.workspace.root.clone()),
        Some(Commands::Hierarchy { query, .. }) => ("hierarchy", query.workspace.root.clone()),
        Some(Commands::Symbols(query)) => ("symbols", query.workspace.root.clone()),
        Some(Commands::Outline(query)) => ("outline", query.workspace.root.clone()),
        Some(Commands::Hover(query)) => ("hover", query.workspace.root.clone()),
        Some(Commands::TypeAt(query)) => ("type-at", query.workspace.root.clone()),
        Some(Commands::Trust { grant, revoke }) => (
            "trust",
            grant.clone().or(revoke.clone()).unwrap_or_else(here),
        ),
        Some(Commands::Fmt { paths, .. }) => ("fmt", paths.first().cloned().unwrap_or_else(here)),
        Some(Commands::Fix { project_dir, .. }) => ("fix", project_dir.clone()),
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
pub(crate) use self::listen::{Listen, RootPolicy};
use self::listen::{Listeners, Origin, PendingHandshake};
pub(crate) use self::paths::translate_cli;

/// How long an idle daemon waits to see a connection that has already been
/// made. The runtime reports one within a turn or two of its loop.
const PENDING_CONNECTION: Duration = Duration::from_millis(20);

/// How long the daemon waits after a failure that would repeat at once, such
/// as a full file table or a startup lock another process holds.
const RETRY: Duration = Duration::from_secs(1);

/// How often the daemon looks for memory to reclaim.
const RECLAIM: Duration = Duration::from_secs(5);

/// The shared runtime threads that carry clients' streams and timers.
const TRANSPORT_THREADS: usize = 2;

/// Serves this user's clients until none has been connected for the idle
/// time, and returns the process's exit code. [`launch`] starts the process
/// this runs in. `log_notice` is what its log had to say about the
/// environment's filter.
pub(crate) fn serve(
    config: &DaemonConfig,
    log_notice: Option<String>,
    foreground: bool,
    listen: Option<&Listen>,
) -> i32 {
    if !foreground {
        detach();
    }
    // A build tool may outlive the daemon. One that held its standard error
    // would keep the log relay, or whoever reads a foreground daemon, waiting.
    #[cfg(windows)]
    vlie::handoff::console::withhold_streams();
    match serve_until_idle(config, log_notice, foreground, listen) {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!(target: DAEMON_TARGET, "the daemon can't serve: {e}");
            record_stop(&format!("serving failed: {e}"), "none");
            1
        }
    }
}

fn serve_until_idle(
    config: &DaemonConfig,
    log_notice: Option<String>,
    foreground: bool,
    listen: Option<&Listen>,
) -> std::io::Result<()> {
    let endpoint = vlie::daemon::endpoint()?;
    // A foreground daemon logs to its terminal.
    let log_path = (!foreground).then(|| vlie::daemon::log_path(&endpoint));
    if let Some(path) = &log_path {
        vlie_lsp::logging::set_process_log(RotatingLog::open(path)?);
    }
    let idle = Duration::from_secs(
        config
            .idle_timeout_secs
            .unwrap_or(DEFAULT_IDLE_TIMEOUT_SECS),
    );
    let budget = reclaim::budget(
        config.max_memory_mb,
        vlie_runtime::memory::physical_memory(),
    );
    let mut host = DaemonHost::of_this_process(log_notice)?;
    host.log = log_path;
    host.listens_at = listen.and_then(Listen::address).map(ToString::to_string);
    if let Some(listen) = listen {
        host.roots = listen.roots.clone();
    }
    let host = Arc::new(host);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(TRANSPORT_THREADS)
        .thread_name("vlied")
        .thread_stack_size(vlie_runtime::depth::stack_size())
        .enable_all()
        .build()?;
    let served = runtime.block_on(async {
        let signal = termination_signal(foreground)?;
        let listeners = if foreground {
            let bound =
                vlie::daemon::while_locked(&endpoint, Duration::from_secs(30), async || {
                    if endpoint.probe().await? == vlie_ipc::EndpointState::Live {
                        return match listen {
                            Some(listen) if !listen.is_served_by(&endpoint).await => {
                                Err(listen.taken())
                            }
                            _ => Ok(None),
                        };
                    }
                    endpoint.remove_stale().await?;
                    bind(&endpoint, listen).await.map(Some)
                })
                .await?
                .ok_or_else(|| std::io::Error::other("startup lock is busy"))??;
            let Some(listeners) = bound else {
                return Ok(());
            };
            listeners
        } else {
            bind(&endpoint, listen).await?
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
        if let Some(address) = listen.and_then(Listen::address) {
            tracing::info!(target: DAEMON_TARGET, "listening at {address}");
        }
        let reason = accept_calls(&endpoint, listeners, idle, &host, signal).await;
        record_stop(reason, &host.held_workspaces());
        Ok(())
    });
    // A read of a stream nothing writes to anymore must not hold up the exit.
    runtime.shutdown_background();
    served
}

/// Binds the address first, so that a daemon whose local endpoint answers
/// serves it too.
async fn bind(endpoint: &Endpoint, listen: Option<&Listen>) -> std::io::Result<Listeners> {
    let address = match listen {
        Some(listen) => listen.bind().await?,
        None => None,
    };
    let local = match endpoint.bind() {
        Ok(local) => local,
        Err(error) => {
            if let Some(address) = address
                && let Err(close) = address.close()
            {
                tracing::warn!(target: DAEMON_TARGET, "the addressed listener couldn't be closed: {close}");
            }
            return Err(error);
        }
    };
    Ok(Listeners::new(local, address))
}

/// Register termination signals so both foreground and background daemons
/// drain cleanly and record their stop reason.
#[cfg(unix)]
fn termination_signal(
    _foreground: bool,
) -> std::io::Result<Option<impl Future<Output = &'static str>>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(Some(async move {
        tokio::select! {
            _ = interrupt.recv() => "received SIGINT",
            _ = terminate.recv() => "received SIGTERM",
        }
    }))
}

#[cfg(windows)]
fn termination_signal(
    foreground: bool,
) -> std::io::Result<Option<impl Future<Output = &'static str>>> {
    if !foreground {
        return Ok(None);
    }
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    Ok(Some(async move {
        let _ = interrupt.recv().await;
        "received Ctrl+C"
    }))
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

/// Serves every client that connects, until none has been for `idle`, or
/// none is at all once the system warns of memory pressure.
async fn accept_calls(
    endpoint: &Endpoint,
    listeners: Listeners,
    idle: Duration,
    host: &Arc<DaemonHost>,
    signal: Option<impl Future<Output = &'static str>>,
) -> &'static str {
    let mut listeners = listeners;
    let mut clients = JoinSet::new();
    let signal = async {
        if let Some(signal) = signal {
            signal.await
        } else {
            std::future::pending::<&'static str>().await
        }
    };
    tokio::pin!(signal);
    let mut idle_since = Instant::now();
    let mut retry = Duration::ZERO;
    let mut flushing = None;
    let mut flushed = false;
    let mut signal_reason: Option<&'static str> = None;
    let mut pressure_logged = false;
    let mut pressure = host.pressed.subscribe();
    loop {
        let stopping = *host.stopping.borrow();
        let pressed = *pressure.borrow_and_update();
        if pressed && !pressure_logged {
            pressure_logged = true;
            tracing::info!(
                target: DAEMON_TARGET,
                "the system warns of memory pressure"
            );
        }
        if stopping && clients.is_empty() && !flushed && flushing.is_none() {
            flushing = Some(tokio::task::spawn_blocking(vlie_library_index::drain_stub_cache));
        }
        let left = if stopping || pressed {
            retry
        } else {
            idle.saturating_sub(idle_since.elapsed()).max(retry)
        };
        tokio::select! {
            // Wakes the loop, which then sees the warning.
            Ok(()) = pressure.changed(), if !pressed => {},
            reason = &mut signal, if !stopping => {
                signal_reason = Some(reason);
                host.stopping.send_replace(true);
            },
            result = async { if let Some(task) = &mut flushing { Some(task.await) } else { None } }, if flushing.is_some() => {
                if let Some(Err(error)) = result {
                    tracing::warn!(target: DAEMON_TARGET, "the stub cache wasn't flushed: {error}");
                }
                flushing = None;
                flushed = true;
            },
            (incoming, origin) = listeners.accept() => match incoming {
                Ok(incoming) => {
                    clients.spawn(answer(incoming, origin, Arc::clone(host)));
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
                match retire(endpoint, listeners, stopping).await {
                    Retired::Yes => return if let Some(reason) = signal_reason {
                        reason
                    } else if stopping {
                        "shutdown was requested"
                    } else if pressed {
                        "the system reports memory pressure"
                    } else {
                        "no client is connected"
                    },
                    Retired::Client(kept, incoming, origin) => {
                        listeners = kept;
                        clients.spawn(answer(*incoming, origin, Arc::clone(host)));
                    }
                    Retired::Later(kept) => {
                        listeners = kept;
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
    Client(Listeners, Box<PendingHandshake>, Origin),
    /// Another process holds the startup lock, so a client may be about to
    /// connect.
    Later(Listeners),
}

/// Stops listening, under the startup lock, unless a client connected in
/// between.
///
/// A client that connects after the last look finds its connection closed
/// before the handshake, which it takes for no daemon, and waits for the lock
/// to start one.
async fn retire(endpoint: &Endpoint, listeners: Listeners, stopping: bool) -> Retired {
    let mut listening = Some(listeners);
    let client = vlie::daemon::while_locked(endpoint, Duration::ZERO, async || {
        let listener = listening.as_ref()?;
        if let Some(incoming) = pending(listener).await {
            return Some(incoming);
        }
        // The next process starts from the stubs this one parsed (REQ-3114).
        // Clients that connect meanwhile wait in the listener's queue.
        if !stopping {
            let flushed = tokio::task::spawn_blocking(vlie_library_index::flush_stub_cache).await;
            if let Err(e) = flushed {
                tracing::warn!(target: DAEMON_TARGET, "the stub cache wasn't flushed: {e}");
            }
        }
        if let Some(incoming) = pending(listener).await {
            return Some(incoming);
        }
        if let Some(Err(e)) = listening.take().map(Listeners::close) {
            tracing::warn!(target: DAEMON_TARGET, "the socket stays behind: {e}");
        }
        None
    })
    .await;
    match (listening, client) {
        (None, _) => Retired::Yes,
        (Some(listener), Ok(Some(Some((incoming, origin))))) => {
            Retired::Client(listener, Box::new(incoming), origin)
        }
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
async fn pending(listeners: &Listeners) -> Option<(PendingHandshake, Origin)> {
    let (incoming, origin) = tokio::time::timeout(PENDING_CONNECTION, listeners.accept())
        .await
        .ok()?;
    Some((incoming.ok()?, origin))
}

/// What a connection was for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Served {
    Call,
    /// It ended without a handshake, as a look for a daemon does.
    Nothing,
}

async fn answer(incoming: PendingHandshake, origin: Origin, host: Arc<DaemonHost>) -> Served {
    let _connected = host.connected();
    let trace_guard = trace::RequestTraceGuard::start();
    let request_trace = trace_guard.handle();
    request_trace.begin_phase("handshake", None, None);
    match incoming.handshake().await {
        Ok(channel) => {
            request_trace.end_phase("ok");
            call::answer(channel, origin, &host, request_trace).await;
            Served::Call
        }
        Err(vlie_ipc::Error::Closed) => {
            request_trace.end_phase("closed");
            request_trace.finish("closed", None, None);
            Served::Nothing
        }
        Err(e) => {
            request_trace.end_phase("failed");
            request_trace.finish("failed", None, None);
            tracing::warn!(target: DAEMON_TARGET, "a client was refused: {e}");
            Served::Nothing
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn failed_local_bind_closes_the_addressed_listener() {
        use std::ffi::OsStr;
        use std::os::unix::fs::PermissionsExt as _;
        let directory = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .unwrap();
        let endpoint = Endpoint::in_directory("occupied", directory.path()).unwrap();
        let occupied = endpoint.bind().unwrap();
        let path = directory.path().join("addressed.sock");
        let address = format!("unix://{}", path.display());
        let listen = Listen::new(Some(OsStr::new(&address)), None, RootPolicy::default()).unwrap();
        assert!(bind(&endpoint, Some(&listen)).await.is_err());
        assert!(!path.exists());
        assert_eq!(
            endpoint.probe().await.unwrap(),
            vlie_ipc::EndpointState::Live
        );
        let replacement = listen.bind().await.unwrap().unwrap();
        replacement.close().unwrap();
        occupied.close().unwrap();
    }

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
        let host = Arc::new(DaemonHost::of_this_process(None).unwrap());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let why = runtime.block_on(async {
            let listeners = Listeners::new(endpoint.bind().unwrap(), None);
            host.pressed.send_replace(true);
            let idle = Duration::from_secs(3600);
            let signal = None::<std::future::Ready<&'static str>>;
            accept_calls(&endpoint, listeners, idle, &host, signal).await
        });
        assert_eq!(why, "the system reports memory pressure");
    }

    /// A termination signal ends a daemon with its specific signal reason.
    #[test]
    fn a_termination_signal_records_its_reason() {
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
        let host = Arc::new(DaemonHost::of_this_process(None).unwrap());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let why = runtime.block_on(async {
            let listeners = Listeners::new(endpoint.bind().unwrap(), None);
            let idle = Duration::from_secs(3600);
            let signal = Some(std::future::ready("received SIGTERM"));
            accept_calls(&endpoint, listeners, idle, &host, signal).await
        });
        assert_eq!(why, "received SIGTERM");
    }

    /// A record names the workspace the command was pointed at.
    #[test]
    fn a_request_names_the_workspace_of_its_command() {
        use clap::Parser as _;

        for (args, request, workspace) in [
            (&["check", "--project", "a"][..], "check", "a"),
            (&["sync", "--project-dir", "a"], "sync", "a"),
            (&["run", "--root", "a", "x"], "run", "a"),
            (&["eval", "--root", "a", "1"], "eval", "a"),
            (&["def", "--root", "a", "A"], "def", "a"),
            (&["type-def", "--root", "a", "A"], "type-def", "a"),
            (&["impls", "--root", "a", "A"], "impls", "a"),
            (&["refs", "--root", "a", "A"], "refs", "a"),
            (
                &["hierarchy", "--root", "a", "A", "--type"],
                "hierarchy",
                "a",
            ),
            (&["symbols", "--root", "a", "A"], "symbols", "a"),
            (&["outline", "--root", "a", "A.java"], "outline", "a"),
            (&["hover", "--root", "a", "A"], "hover", "a"),
            (&["type-at", "--root", "a", "A"], "type-at", "a"),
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
}
