// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finding the sibling `vlied` and handing it the command.

use std::ffi::OsString;
use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use vlie::handoff::{self, Handoff};

/// The exit code of a failed run (`REQ-0729`).
const FAILED_RUN: i32 = 2;

/// Why the sibling engine can't run the command.
pub(crate) enum Broken {
    /// The client's own path is unknown, so there is nowhere to look.
    Unlocated(std::io::Error),
    Missing(PathBuf),
    Unrunnable(PathBuf, std::io::Error),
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
            Broken::Mismatched(path, theirs) => handoff::mismatch(path, theirs, vlie::BUILD_ID),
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
pub(crate) fn run(args: &[OsString], watch: bool) -> i32 {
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
pub(crate) fn sibling() -> std::io::Result<PathBuf> {
    // `current_exe()` failure is an OS-environment error unreachable in unit
    // tests; `Broken::Unlocated` formatting is tested directly below.
    let client = std::env::current_exe()?;
    // Linux reports the file a symlink points at and macOS the link, so
    // resolve it: the pair is installed together, a link to `vlie` may not be.
    #[cfg(unix)]
    let client = client.canonicalize()?;
    Ok(client.with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX)))
}

/// Checks that `engine` runs and reports this build's `build_id`
/// (`REQ-0768`).
pub(crate) fn check_build(engine: &Path) -> Result<(), Broken> {
    // Standard input stays closed to the probe: it belongs to the command.
    let probe = Command::new(engine)
        .arg("--build-id")
        .stdin(Stdio::null())
        .output();
    let probe = match probe {
        Ok(probe) => probe,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Broken::Missing(engine.to_owned()));
        }
        Err(e) => return Err(Broken::Unrunnable(engine.to_owned(), e)),
    };
    let theirs = String::from_utf8_lossy(&probe.stdout).trim().to_owned();
    if probe.status.success() && theirs == vlie::BUILD_ID {
        Ok(())
    } else if theirs.is_empty() {
        let e = std::io::Error::other(format!("it reported no build ({})", probe.status));
        Err(Broken::Unrunnable(engine.to_owned(), e))
    } else {
        Err(Broken::Mismatched(engine.to_owned(), theirs))
    }
}

/// The engine run: `--oneshot`, the handoff and the user's command line.
fn command(engine: &Path, mut handoff: Handoff, args: &[OsString]) -> Command {
    handoff.client_build_id = Some(vlie::BUILD_ID.to_owned());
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
    use vlie::handoff::console;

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
pub(crate) fn editor_protocol() -> Option<serde_json::Value> {
    let engine = sibling().ok()?;
    let output = Command::new(engine)
        .arg("--editor-protocol")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut payload: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    if payload["build_id"] != vlie::BUILD_ID {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_display_formats_every_variant_with_installation_guidance() {
        let unlocated = Broken::Unlocated(std::io::Error::other("exe vanished")).to_string();
        assert!(
            unlocated.contains("cannot locate the vlie executable"),
            "{unlocated}"
        );
        assert!(unlocated.contains("exe vanished"), "{unlocated}");

        let missing = Broken::Missing(PathBuf::from("/opt/vlied")).to_string();
        assert!(
            missing.contains("the engine is missing at /opt/vlied"),
            "{missing}"
        );

        let unrunnable = Broken::Unrunnable(
            PathBuf::from("/opt/vlied"),
            std::io::Error::other("permission denied"),
        )
        .to_string();
        assert!(
            unrunnable.contains("cannot run the engine at /opt/vlied"),
            "{unrunnable}"
        );
        assert!(unrunnable.contains("permission denied"), "{unrunnable}");

        let mismatched =
            Broken::Mismatched(PathBuf::from("/opt/vlied"), "0.0.0+other".to_owned()).to_string();
        assert!(mismatched.contains("/opt/vlied"), "{mismatched}");
        assert!(mismatched.contains("0.0.0+other"), "{mismatched}");
        assert!(mismatched.contains(vlie::BUILD_ID), "{mismatched}");
    }

    #[cfg(unix)]
    #[test]
    fn check_build_reports_missing_unrunnable_empty_mismatched_and_matching_engines() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let absent = dir.path().join("no-such-vlied");
        assert!(matches!(check_build(&absent), Err(Broken::Missing(_))));

        // Executing a directory fails with permission/access error -> Unrunnable.
        assert!(matches!(
            check_build(dir.path()),
            Err(Broken::Unrunnable(_, _))
        ));

        let write_script = |name: &str, body: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };

        let empty = write_script("empty-vlied", "#!/bin/sh\nexit 1\n");
        let err = check_build(&empty).expect_err("empty output must fail");
        assert!(err.to_string().contains("it reported no build"), "{err}");

        let wrong = write_script("wrong-vlied", "#!/bin/sh\necho '0.0.0+wrong'\n");
        assert!(matches!(
            check_build(&wrong),
            Err(Broken::Mismatched(_, ref theirs)) if theirs == "0.0.0+wrong"
        ));

        let good = write_script(
            "good-vlied",
            &format!("#!/bin/sh\nprintf '%s\\n' '{}'\n", vlie::BUILD_ID),
        );
        assert!(check_build(&good).is_ok());
    }
}
