// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A daemon of a benchmark's own, which no other client reaches and which ends
//! with the measurement.

use std::cell::Cell;
use std::io::Write as _;
use std::io::{Read as _, Seek as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use tempfile::TempDir;

/// How long the daemon may take to accept that it has to stop.
const STOP_LIMIT: Duration = Duration::from_secs(10);

/// The run directory of a daemon that the first command starts.
///
/// [`IsolatedDaemon::stop`] ends it after a measurement, so its memory doesn't
/// disturb the next one. Dropping it does the same on an error path, where a
/// failure to stop is a warning.
pub struct IsolatedDaemon {
    binary: PathBuf,
    directory: TempDir,
    /// Whether a command was made that may have started the daemon.
    used: Cell<bool>,
}

impl IsolatedDaemon {
    /// Private daemon runtime directory used by each command.
    pub fn directory(&self) -> &Path {
        self.directory.path()
    }

    /// A run directory for the daemon `binary` starts.
    pub fn new(binary: &Path) -> Result<Self> {
        Ok(Self {
            binary: binary.to_path_buf(),
            directory: run_directory()?,
            used: Cell::new(false),
        })
    }

    /// A command of the binary that talks to this daemon, with none of the
    /// settings of the caller's environment that would change what it measures.
    pub fn command(&self) -> Command {
        self.used.set(true);
        self.isolated()
    }

    fn isolated(&self) -> Command {
        let mut command = Command::new(&self.binary);
        for inherited in [
            "VLIE_NO_DAEMON",
            "VLIE_DAEMON_ADDRESS",
            "VLIE_DAEMON_ADDR",
            "VLIE_DAEMON_IDLE_SECS",
            "VLIE_DAEMON_LOG_LEVEL",
            "VLIE_DAEMON_MAX_MEMORY_MB",
            "VLIE_DAEMON_PRESSURE_FILE",
            "VLIE_DAEMON_TOKEN",
            "VLIE_DAEMON_TOKEN_FILE",
            "VLIE_PATH_MAP",
            "VLIE_PHASES",
            "VLIE_MEMORY",
            "VLIE_ALLOC_STATS",
            "VLIE_TIMINGS",
        ] {
            command.env_remove(inherited);
        }
        command
            .env("VLIE_DAEMON_DIR", self.directory())
            .env("VLIE_DAEMON_ENABLED", "true")
            .env("VLIE_DAEMON_IDLE_TIMEOUT_SECS", "600")
            .env("VLIE_STORE", "0");
        command
    }

    /// Stop the daemon after a measurement. A daemon that doesn't stop would
    /// run beside whatever is measured next, so that is an error.
    pub fn stop(self) -> Result<()> {
        self.stop_within(STOP_LIMIT)
    }

    /// Stop the daemon if a command may have started it, waiting at most
    /// `limit`. Only the first call does anything.
    pub fn stop_within(&self, limit: Duration) -> Result<()> {
        if !self.used.replace(false) {
            return Ok(());
        }
        // A file, so that a command which says a lot never waits for a reader.
        let mut errors = tempfile::tempfile()?;
        let mut child = self
            .isolated()
            .args(["daemon", "stop"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors.try_clone()?)
            .spawn()
            .with_context(|| format!("running {}", self.binary.display()))?;
        let deadline = Instant::now() + limit;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("the benchmark's daemon didn't stop within {limit:?}");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut said = Vec::new();
        errors.rewind()?;
        errors.read_to_end(&mut said)?;
        ensure!(
            status.success(),
            "stopping the benchmark's daemon failed with {status}: {}",
            String::from_utf8_lossy(&said).trim()
        );
        Ok(())
    }
}

impl Drop for IsolatedDaemon {
    fn drop(&mut self) {
        // The run directory goes next, so this has to wait for the daemon to
        // be reached, but never longer than the limit. A daemon this doesn't
        // stop ends at its idle timeout.
        if let Err(error) = self.stop_within(STOP_LIMIT) {
            writeln!(std::io::stderr(), "Warning: {error:#}").expect("failed printing to stderr");
        }
    }
}

/// The Unix transport limits socket path length and validates every ancestor.
/// Use the same short, private runtime directory as the daemon integration tests.
fn run_directory() -> Result<TempDir> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        Ok(tempfile::Builder::new()
            .prefix("vlie-bench")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(Path::new("/tmp").canonicalize()?)?)
    }
    #[cfg(windows)]
    {
        Ok(tempfile::tempdir()?)
    }
}
