// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlied --background`: starting the daemon in a process of its own and
//! waiting until it serves.

use std::io::{self, ErrorKind};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use vlie::handoff::Handoff;
use vlie_ipc::{Endpoint, EndpointState};

use crate::streams::report;
use vlied_transport::listen::Listen;

/// The argument that makes an engine process the daemon.
pub const SERVE_ARG: &str = "--serve";

/// How long the daemon may take to listen. It does so before it loads
/// anything, so only an overloaded machine takes longer than a moment.
const START_PATIENCE: Duration = Duration::from_secs(20);

/// How often to look whether the daemon listens yet.
const START_POLL: Duration = Duration::from_millis(5);

/// Starts the daemon unless one serves already, and returns the exit code
/// once it takes connections: `0`, or `1` with the reason on stderr.
///
/// A client holds the startup lock while it runs this, and says so by its
/// `handoff`. Without one, as when a user or a service manager runs it, this
/// takes the lock itself.
pub fn launch(handoff: &Handoff, listen: Option<&Listen>) -> i32 {
    let started = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .and_then(|runtime| runtime.block_on(start(handoff, listen)));
    match started {
        Ok(()) => 0,
        Err(e) => {
            report(format_args!("vlied: the daemon didn't start: {e}"));
            1
        }
    }
}

async fn start(handoff: &Handoff, listen: Option<&Listen>) -> io::Result<()> {
    let endpoint = vlie::daemon::endpoint()?;
    if handoff.client_build_id.is_some() {
        return start_locked(&endpoint, listen).await;
    }
    vlie::daemon::while_locked(&endpoint, START_PATIENCE, async || {
        start_locked(&endpoint, listen).await
    })
    .await?
    .unwrap_or_else(|| {
        Err(io::Error::new(
            ErrorKind::TimedOut,
            "another process is still starting it",
        ))
    })
}

async fn start_locked(endpoint: &Endpoint, listen: Option<&Listen>) -> io::Result<()> {
    if endpoint.probe().await? == EndpointState::Live {
        return match listen {
            Some(listen) if !listen.is_served_by(endpoint).await => Err(listen.taken()),
            _ => Ok(()),
        };
    }
    // The socket of a daemon that died (REQ-0771).
    endpoint.remove_stale().await?;
    endpoint.create_run_dir()?;
    let mut daemon = spawn(endpoint, listen)?;
    wait_until_live(endpoint, &mut daemon, Instant::now() + START_PATIENCE).await
}

/// Wait for a started process to listen, reporting early exit or timeout.
pub async fn wait_until_live(
    endpoint: &Endpoint,
    daemon: &mut Child,
    deadline: Instant,
) -> io::Result<()> {
    while endpoint.probe().await? != EndpointState::Live {
        let failure = if let Some(status) = daemon.try_wait()? {
            format!("it ended with {status}")
        } else if Instant::now() >= deadline {
            daemon.kill()?;
            "it didn't listen in time".to_owned()
        } else {
            tokio::time::sleep(START_POLL).await;
            continue;
        };
        return Err(io::Error::other(format!(
            "{failure}; its log is {}",
            vlie::daemon::log_path(endpoint).display()
        )));
    }
    Ok(())
}

/// Starts the process that serves, with no stream or directory of this one.
fn spawn(endpoint: &Endpoint, listen: Option<&Listen>) -> io::Result<Child> {
    // The relay must not inherit this process's streams either.
    #[cfg(windows)]
    vlie::handoff::console::withhold_streams();
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg(SERVE_ARG)
        .args(listen.map(Listen::to_args).unwrap_or_default())
        // The daemon must not keep the client's directory from being removed
        // or unmounted.
        .current_dir(endpoint.run_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(vlied_logging::log::stderr(&vlie::daemon::log_path(
            endpoint,
        ))?);
    // On Unix the process leaves the session itself, once it runs.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;

        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};

        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command.spawn()
}
