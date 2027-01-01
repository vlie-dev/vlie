// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven launcher selection and invocation.

use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_core::tool;

/// The Maven that runs the build at `root`: an explicitly requested daemon,
/// if installed, else its wrapper (made executable when needed, REQ-1139)
/// or the `mvn` on `PATH`.
pub(super) fn find_maven(root: &Path, options: &SyncOptions) -> Result<PathBuf, SyncError> {
    let root = vlie_project_model::trust::strip_verbatim_prefix(&root.canonicalize()?);
    let environment = options.sync_environment();
    if let Some(daemon) = tool::find_maven_daemon(options.settings.maven.daemon, environment, &root)
    {
        return Ok(daemon);
    }
    if let Some(wrapper) = tool::find_wrapper(&root, vlie_project_model::BuildSystem::Maven)? {
        tool::ensure_executable(&wrapper)?;
        return Ok(wrapper);
    }
    tool::find_system_tool(vlie_project_model::BuildSystem::Maven, environment, &root)
        .ok_or(SyncError::NoMaven)
}

/// One Maven run of `args` at `root`, in batch mode, offline under
/// `--offline` (REQ-9514), timed and stated on standard error (REQ-9515),
/// and killed past the sync's timeout (REQ-1130). Maven 3.9 outside batch
/// mode colors the reports it writes to a file, so a dependency list's path
/// would carry a color code (BUG-0972).
///
/// # Errors
///
/// What tool::run gives.
pub(super) fn maven_run(
    command: &mut Command,
    args: &[String],
    root: &Path,
    options: &SyncOptions,
) -> Result<std::process::Output, SyncError> {
    command.args(args).arg("-B").current_dir(root);
    // The daemon defaults to parallel reactor execution and decorated logs.
    // Keep Maven's serial execution and report format for the model readers.
    if options.settings.maven.daemon == Some(true)
        && Path::new(command.get_program())
            .file_stem()
            .is_some_and(|name| name.eq_ignore_ascii_case("mvnd"))
    {
        command.args(["--serial", "--raw-streams"]);
    }
    if options.offline {
        command.arg("-o");
    }
    if let Some(repo) =
        vlie_sync_core::process::fallback_maven_local_repo(options.sync_environment(), root)
    {
        command.arg(format!("-Dmaven.repo.local={}", repo.display()));
    }
    if !options.settings.maven.profiles.is_empty() {
        command.arg(format!("-P{}", options.settings.maven.profiles.join(",")));
    }
    for (name, value) in &options.settings.maven.properties {
        command.arg(format!("-D{name}={value}"));
    }
    let started = std::time::Instant::now();
    let output = tool::run(command, BuildTool::Maven, options);
    options.report_info(&run_line(args, started.elapsed().as_secs_f64()));
    output
}

/// The output of a best-effort Maven run, which the sync goes on without:
/// `None` for one that couldn't start.
///
/// # Errors
///
/// An error that `SyncError::ends_sync`, which no best-effort fallback
/// may hide.
pub(super) fn best_effort(
    ran: Result<std::process::Output, SyncError>,
) -> Result<Option<std::process::Output>, SyncError> {
    match ran {
        Ok(output) => Ok(Some(output)),
        Err(e) if e.ends_sync() => Err(e),
        Err(_) => Ok(None),
    }
}

/// The line `vlie sync` writes for one Maven run: its goals and phases, the
/// words that aren't options or an option's value, and its seconds.
pub(super) fn run_line(args: &[String], seconds: f64) -> String {
    let mut goals = Vec::new();
    let mut value_next = false;
    for arg in args {
        if std::mem::take(&mut value_next) {
            continue;
        }
        if arg == "-pl" || arg == "-f" {
            value_next = true;
        } else if !arg.starts_with('-') {
            goals.push(arg.as_str());
        }
    }
    format!("Maven run: {}, {seconds:.1} s", goals.join(" "))
}
