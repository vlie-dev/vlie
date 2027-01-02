// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Launch the engine's background release check with only terminal stderr.

use std::io::{self, IsTerminal as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Start the detached worker after the command has completed.
pub fn launch_terminal_worker(root: &Path, config: Option<&Path>) {
    launch_worker(
        WorkerLaunch {
            root,
            config,
            terminal: io::stderr().is_terminal(),
            enabled: vlie_release_check::environment_enabled(),
        },
        || {
            let executable = std::env::current_exe()?;
            Ok(executable.canonicalize().unwrap_or(executable))
        },
        |mut command| {
            #[cfg(windows)]
            crate::handoff::console::withhold_streams();
            command.spawn().map(|_| ())
        },
    );
}

/// The foreground command's eligibility and workspace for a release check.
#[derive(Copy, Clone)]
pub struct WorkerLaunch<'a> {
    /// Workspace of the command that completed.
    pub root: &'a Path,
    /// Explicit configuration, when the caller supplied one.
    pub config: Option<&'a Path>,
    /// Whether stderr is a terminal that can display the notice.
    pub terminal: bool,
    /// Whether release checking is enabled in the environment.
    pub enabled: bool,
}

/// Launch a release check only for an enabled terminal, using the supplied
/// executable locator and process adapter. A missing executable or failed
/// launch is silent because the foreground command has already completed.
pub fn launch_worker(
    launch: WorkerLaunch<'_>,
    locate: impl FnOnce() -> io::Result<PathBuf>,
    spawn: impl FnOnce(Command) -> io::Result<()>,
) {
    if !launch.terminal || !launch.enabled {
        return;
    }
    let Ok(executable) = locate() else {
        return;
    };
    let engine = executable.with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX));
    let mut command = Command::new(engine);
    command
        .arg(vlie_release_check::WORKER_ARG)
        .arg(launch.root)
        .args(launch.config)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    let _ = spawn(command);
}
