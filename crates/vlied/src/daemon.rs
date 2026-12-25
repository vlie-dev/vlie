// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background daemon (`SPC-0755`): one process per user and build that
//! runs the calls of every `vlie` client, and exits once no client has been
//! connected for a while.

mod call;
mod check;
mod host;
mod launch;
mod pipes;
mod session;
mod worker;

use std::ffi::OsStr;
use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinSet;
use tokio::time::Instant;
use vlie_ipc::{Endpoint, Incoming, Listener};
use vlie_lsp::logging::DAEMON_TARGET;
use vlie_project::user_config::UserConfig;

use self::host::DaemonHost;
pub(crate) use self::launch::{SERVE_ARG, launch};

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

/// The threads that carry the clients' streams. Commands run in processes and
/// sessions on threads of their own, so two are plenty.
const TRANSPORT_THREADS: usize = 2;

/// Serves this user's clients until none has been connected for the idle
/// time, and returns the process's exit code. [`launch`] starts the process
/// this runs in. `log_notice` is what its log had to say about the
/// environment's filter.
pub(crate) fn serve(log_notice: Option<String>) -> i32 {
    detach();
    match serve_until_idle(log_notice) {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!(target: DAEMON_TARGET, "the daemon can't serve: {e}");
            1
        }
    }
}

fn serve_until_idle(log_notice: Option<String>) -> std::io::Result<()> {
    let endpoint = vlie::daemon::endpoint()?;
    let (idle, warning) = idle_time(
        std::env::var_os(IDLE_VAR).as_deref(),
        vlie_project::user_config::load(),
    );
    if let Some(warning) = warning {
        tracing::warn!(target: DAEMON_TARGET, "{warning}");
    }
    let host = Arc::new(DaemonHost::of_this_process(log_notice));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(TRANSPORT_THREADS)
        .thread_name("vlied")
        .enable_all()
        .build()?;
    let served = runtime.block_on(async {
        let listener = endpoint.bind()?;
        tracing::info!(
            target: DAEMON_TARGET,
            process = std::process::id(),
            build = crate::BUILD_ID,
            idle_secs = idle.as_secs(),
            "started"
        );
        accept_calls(&endpoint, listener, idle, &host).await;
        tracing::info!(target: DAEMON_TARGET, "stopped, as no client is connected");
        Ok(())
    });
    // A read of a stream nothing writes to anymore must not hold up the exit.
    runtime.shutdown_background();
    served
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

/// The idle time the environment `variable` or else the user configuration
/// sets, with what to report about a value that sets none.
fn idle_time(
    variable: Option<&OsStr>,
    config: Result<UserConfig, vlie_project::ConfigError>,
) -> (Duration, Option<String>) {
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
    match config {
        Ok(config) => {
            let idle = config.daemon.idle_timeout_secs;
            (idle.map_or(DEFAULT_IDLE, Duration::from_secs), warning)
        }
        Err(e) => (
            DEFAULT_IDLE,
            Some(format!("ignoring the user configuration: {e}")),
        ),
    }
}

/// Serves every client that connects, until none has been for `idle`.
async fn accept_calls(
    endpoint: &Endpoint,
    listener: Listener,
    idle: Duration,
    host: &Arc<DaemonHost>,
) {
    let mut listener = listener;
    let mut clients = JoinSet::new();
    let mut idle_since = Instant::now();
    let mut retry = Duration::ZERO;
    loop {
        let left = idle.saturating_sub(idle_since.elapsed()).max(retry);
        tokio::select! {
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
            () = tokio::time::sleep(left), if clients.is_empty() => {
                match retire(endpoint, listener).await {
                    Retired::Yes => return,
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
async fn retire(endpoint: &Endpoint, listener: Listener) -> Retired {
    let mut listening = Some(listener);
    let client = vlie::daemon::while_locked(endpoint, Duration::ZERO, async || {
        let listener = listening.as_ref()?;
        if let Some(incoming) = pending(listener).await {
            return Some(incoming);
        }
        // The next process starts from the stubs this one parsed (REQ-3114).
        // Clients that connect meanwhile wait in the listener's queue.
        let flushed = tokio::task::spawn_blocking(vlie_stubs::flush_stub_cache).await;
        if let Err(e) = flushed {
            tracing::warn!(target: DAEMON_TARGET, "the stub cache wasn't flushed: {e}");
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

    /// The environment outranks the user configuration, and a value that is
    /// no number is reported rather than taken for zero.
    #[test]
    fn the_idle_time_comes_from_the_environment_then_the_user_configuration() {
        let set = |secs| {
            let mut config = UserConfig::default();
            config.daemon.idle_timeout_secs = secs;
            config
        };
        for (variable, config, secs, warned) in [
            (None, None, 600, false),
            (None, Some(30), 30, false),
            (Some("5"), Some(30), 5, false),
            (Some("0"), None, 0, false),
            (Some(""), Some(30), 30, false),
            (Some("ten"), Some(30), 30, true),
            (Some("-1"), None, 600, true),
        ] {
            let (idle, warning) = idle_time(variable.map(OsStr::new), Ok(set(config)));
            let case = format!("{variable:?} over {config:?}");
            assert_eq!(idle, Duration::from_secs(secs), "{case}");
            assert_eq!(warning.is_some(), warned, "{case}: {warning:?}");
        }
    }
}
