// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finding the sibling `vlied` and handing it the command.

use std::ffi::OsString;
use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::handoff::{self, Handoff};

/// The exit code of a failed run (`REQ-0729`).
const FAILED_RUN: i32 = 2;

/// Why the sibling engine can't run the command.
pub enum Broken {
    /// The client's own path is unknown, so there is nowhere to look.
    Unlocated(std::io::Error),
    /// The sibling engine does not exist.
    Missing(PathBuf),
    /// Running the sibling engine failed.
    Unrunnable(PathBuf, std::io::Error),
    /// The sibling reported a different build ID.
    Mismatched(PathBuf, String),
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let report = match self {
            Broken::Unlocated(e) => {
                handoff::broken_installation(format_args!("cannot locate the vlie executable: {e}"))
            }
            Broken::Missing(path) => handoff::broken_installation(format_args!(
                "the engine is missing at {}",
                path.display()
            )),
            Broken::Unrunnable(path, e) => handoff::broken_installation(format_args!(
                "cannot run the engine at {}: {e}",
                path.display()
            )),
            Broken::Mismatched(path, theirs) => handoff::mismatch(path, theirs, crate::BUILD_ID),
        };
        f.write_str(&report)
    }
}

/// Runs `vlied --oneshot` with `args`, the command line after the program
/// name, in this process's working directory and on its standard streams.
/// `watch` says whether the command is `check --watch`.
///
/// Returns the run's exit code. On Unix the engine replaces this process, so
/// the call returns only when it can't start.
pub fn run(args: &[OsString], watch: bool) -> i32 {
    let ran = sibling().map_err(Broken::Unlocated).and_then(|engine| {
        check_build(&engine)?;
        hand_over(&engine, args, watch)
    });
    match ran {
        Ok(code) => code,
        Err(broken) => {
            // A broken stderr must not turn the exit code into a panic.
            let _ = writeln!(std::io::stderr(), "{broken}");
            FAILED_RUN
        }
    }
}

/// The path of the `vlied` beside this executable.
///
/// # Errors
/// Returns a filesystem error if the running client cannot be located.
pub fn sibling() -> std::io::Result<PathBuf> {
    // `current_exe()` failure is an OS-environment error unreachable in unit
    // tests; the companion exercises the `Broken::Unlocated` diagnostic.
    let client = std::env::current_exe()?;
    // Linux reports the file a symlink points at and macOS the link, so
    // resolve it: the pair is installed together, a link to `vlie` may not be.
    #[cfg(unix)]
    let client = client.canonicalize()?;
    Ok(client.with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX)))
}

/// Report requested from the sibling engine.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    /// Build identity for handoff compatibility.
    BuildId,
    /// Editor protocol and capabilities without analysis.
    EditorProtocol,
}

/// Result of a completed engine inspection process.
pub struct ProbeOutput {
    /// Whether the process exited successfully.
    pub success: bool,
    /// The report the engine wrote to stdout.
    pub stdout: Vec<u8>,
    /// The process status, for a failed inspection's diagnostic.
    pub status: String,
}

/// Inspect an engine via the process boundary. Inspection never supplies
/// stdin to the engine, which belongs to the command the user requested.
pub struct EngineInspection<'a, P> {
    engine: &'a Path,
    probe: P,
}

impl<'a, P> EngineInspection<'a, P>
where
    P: Fn(&Path, Probe) -> std::io::Result<ProbeOutput>,
{
    /// Use the given process adapter to inspect the named engine.
    pub fn new(engine: &'a Path, probe: P) -> Self {
        Self { engine, probe }
    }

    /// Check that the engine runs and reports this build's identity.
    ///
    /// # Errors
    /// Returns a typed installation failure if the engine cannot run or is
    /// from a different build.
    pub fn check_build(&self) -> Result<(), Broken> {
        let probe = match (self.probe)(self.engine, Probe::BuildId) {
            Ok(probe) => probe,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Broken::Missing(self.engine.to_owned()));
            }
            Err(e) => return Err(Broken::Unrunnable(self.engine.to_owned(), e)),
        };
        let theirs = String::from_utf8_lossy(&probe.stdout);
        let theirs = theirs.trim();
        if theirs.is_empty() {
            let e = std::io::Error::other(format!("it reported no build ({})", probe.status));
            return Err(Broken::Unrunnable(self.engine.to_owned(), e));
        }
        if !probe.success {
            let e = std::io::Error::other(format!("its build probe failed ({})", probe.status));
            return Err(Broken::Unrunnable(self.engine.to_owned(), e));
        }
        if theirs == crate::BUILD_ID {
            Ok(())
        } else {
            Err(Broken::Mismatched(
                self.engine.to_owned(),
                theirs.to_owned(),
            ))
        }
    }

    /// Read and validate the editor protocol without starting analysis.
    pub fn editor_protocol(&self) -> Option<serde_json::Value> {
        let output = (self.probe)(self.engine, Probe::EditorProtocol).ok()?;
        if !output.success {
            return None;
        }
        let mut payload: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
        if payload["build_id"] != crate::BUILD_ID {
            return None;
        }
        let features = payload.as_object_mut()?.remove("editor_features")?;
        let version = u32::try_from(features["protocol"].as_u64()?).ok()?;
        if version == 0 || payload["editor_protocol"] != version {
            return None;
        }
        for key in [
            "requests",
            "serverRequests",
            "notifications",
            "commands",
            "settings",
            "initializationOptions",
            "uriSchemes",
        ] {
            let names = features.get(key)?.as_array()?;
            if names
                .iter()
                .any(|name| name.as_str().is_none_or(str::is_empty))
            {
                return None;
            }
        }
        Some(features)
    }
}

fn inspect(engine: &Path, probe: Probe) -> std::io::Result<ProbeOutput> {
    let mut command = Command::new(engine);
    command.stdin(Stdio::null());
    match probe {
        Probe::BuildId => {
            command.arg("--build-id");
        }
        Probe::EditorProtocol => {
            command.arg("--editor-protocol").stderr(Stdio::null());
        }
    }
    let output = command.output()?;
    Ok(ProbeOutput {
        success: output.status.success(),
        stdout: output.stdout,
        status: output.status.to_string(),
    })
}

/// Checks that `engine` runs and reports this build's `build_id`
/// (`REQ-0768`).
///
/// # Errors
/// Returns a typed installation failure if the engine cannot run or is from
/// a different build.
pub fn check_build(engine: &Path) -> Result<(), Broken> {
    EngineInspection::new(engine, inspect).check_build()
}

/// The engine run: `--oneshot`, the handoff and the user's command line.
fn command(engine: &Path, mut handoff: Handoff, args: &[OsString]) -> Command {
    handoff.client_build_id = Some(crate::BUILD_ID.to_owned());
    let mut command = Command::new(engine);
    command.arg("--oneshot").args(handoff.to_args()).args(args);
    command
}

/// Replaces this process with the engine, which so keeps the process ID,
/// standard streams, signals and exit status.
#[cfg(unix)]
fn hand_over(engine: &Path, args: &[OsString], _watch: bool) -> Result<i32, Broken> {
    use std::os::unix::process::CommandExt as _;
    let e = command(engine, Handoff::default(), args).exec();
    Err(Broken::Unrunnable(engine.to_owned(), e))
}

/// Spawns the engine, waits for it and returns its exit code.
///
/// The console sends Ctrl+C and Ctrl+Break to every process attached to it.
/// The client records them, so that it outlives the engine and reports its
/// exit code, and passes them on for an engine that was still starting
/// (`REQ-8265`). A watch ended by one exits `0`, even when the interrupt
/// reached the engine before it could catch it.
#[cfg(windows)]
fn hand_over(engine: &Path, args: &[OsString], watch: bool) -> Result<i32, Broken> {
    use crate::handoff::console;

    let unrunnable = |e| Broken::Unrunnable(engine.to_owned(), e);
    let handoff = console::claim_interrupts().map_err(unrunnable)?;
    let code = if console::client_interrupted() {
        console::INTERRUPTED_EXIT
    } else {
        let status = command(engine, handoff, args)
            .status()
            .map_err(unrunnable)?;
        status.code().unwrap_or(FAILED_RUN)
    };
    Ok(if watch && code == console::INTERRUPTED_EXIT {
        0
    } else {
        code
    })
}

/// Query the sibling's editor protocol without starting its analysis runtime.
pub fn editor_protocol() -> Option<serde_json::Value> {
    EngineInspection::new(&sibling().ok()?, inspect).editor_protocol()
}
