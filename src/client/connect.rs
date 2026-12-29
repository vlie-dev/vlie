// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Connecting to the user's daemon, and starting it when none answers.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use vlie::daemon;
use vlie::handoff::Handoff;
use vlie_ipc::{Channel, Endpoint};

/// How long a client waits for another one to finish starting the daemon.
/// Longer than a start takes on a loaded machine, and short enough that a
/// stopped holder doesn't hang every later command.
const LOCK_PATIENCE: Duration = Duration::from_secs(30);

/// Why no daemon can take the call: it can't be reached or started, for this
/// reason.
pub(super) struct Unavailable(pub(super) String);

impl From<std::io::Error> for Unavailable {
    fn from(e: std::io::Error) -> Self {
        Unavailable(e.to_string())
    }
}

impl From<vlie_ipc::Error> for Unavailable {
    fn from(e: vlie_ipc::Error) -> Self {
        Unavailable(e.to_string())
    }
}

/// A channel to the daemon of this user and build, started from `engine` when
/// none runs. Clients that start together start one (`REQ-0761`).
pub(super) async fn connect(engine: &Path) -> Result<Channel, Unavailable> {
    let endpoint = daemon::endpoint()?;
    connect_with_patience(&endpoint, engine, LOCK_PATIENCE).await
}

async fn connect_with_patience(
    endpoint: &Endpoint,
    engine: &Path,
    patience: Duration,
) -> Result<Channel, Unavailable> {
    if let Some(channel) = running(endpoint).await? {
        return Ok(channel);
    }
    daemon::while_locked(endpoint, patience, async || {
        // Another client may have started one while this one waited.
        match running(endpoint).await? {
            Some(channel) => Ok(channel),
            None => start(endpoint, engine).await,
        }
    })
    .await?
    .unwrap_or_else(|| Err(Unavailable("another vlie is still starting it".to_owned())))
}

/// A channel to the daemon that serves `endpoint`, if one does.
pub(super) async fn running(endpoint: &Endpoint) -> Result<Option<Channel>, vlie_ipc::Error> {
    match endpoint.connect().await {
        Ok(channel) => Ok(Some(channel)),
        Err(e) if e.is_unserved() => Ok(None),
        Err(e) => Err(e),
    }
}

/// Starts the daemon, under the startup lock, and connects to it. The engine
/// clears away the socket of a daemon that died and returns once the new one
/// listens.
async fn start(endpoint: &Endpoint, engine: &Path) -> Result<Channel, Unavailable> {
    // The caller checked that the engine is of this build, and one put in its
    // place since refuses to start a daemon that would listen elsewhere
    // (REQ-0768).
    let handoff = Handoff {
        client_build_id: Some(vlie::BUILD_ID.to_owned()),
        ..Handoff::default()
    };
    // A daemon that inherited this process's standard streams would keep a
    // pipe to them open long after the command ended.
    #[cfg(windows)]
    vlie::handoff::console::withhold_streams();
    let launched = tokio::process::Command::new(engine)
        .arg("--background")
        .args(handoff.to_args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await?;
    if !launched.success() {
        return Err(Unavailable(format!(
            "it didn't start; its log is {}",
            daemon::log_path(endpoint).display()
        )));
    }
    Ok(endpoint.connect().await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connect_reports_when_another_client_holds_the_startup_lock() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(
            dir.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let endpoint = Endpoint::in_directory("connect-lock", dir.path()).unwrap();
        let result = daemon::while_locked(&endpoint, Duration::ZERO, async || {
            connect_with_patience(
                &endpoint,
                Path::new("no-such-vlied"),
                Duration::from_millis(20),
            )
            .await
        })
        .await
        .unwrap()
        .expect("outer lock acquired");
        let Err(Unavailable(reason)) = result else {
            panic!("connect must report unavailability while startup lock is held");
        };
        assert_eq!(reason, "another vlie is still starting it");
    }
}
