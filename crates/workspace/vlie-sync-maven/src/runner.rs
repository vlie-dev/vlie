// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven launcher selection and invocation.

use std::path::{Path, PathBuf};
use vlie_core::{ProcessOutput, ProcessRequest, ProcessRunner};

use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_core::tool;

/// The Maven that runs the build at `root`: an explicitly requested daemon,
/// if installed, else its wrapper (made executable when needed, REQ-1139)
/// or the `mvn` on `PATH`.
pub fn find_maven(root: &Path, options: &SyncOptions) -> Result<PathBuf, SyncError> {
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

/// A Maven launcher and its invocation settings, bound to the sync's
/// process port. Every phase of one extraction uses the same launcher and
/// repository fallback.
pub struct MavenRunner<'a> {
    mvn: &'a Path,
    pub(crate) root: &'a Path,
    pub(crate) options: &'a SyncOptions,
    process: &'a dyn ProcessRunner,
    fallback_repository: Option<PathBuf>,
}

impl<'a> MavenRunner<'a> {
    /// Bind the launcher and process port to a build with an already
    /// selected optional repository fallback.
    pub fn new(
        mvn: &'a Path,
        root: &'a Path,
        options: &'a SyncOptions,
        process: &'a dyn ProcessRunner,
        fallback_repository: Option<PathBuf>,
    ) -> Self {
        Self {
            mvn,
            root,
            options,
            process,
            fallback_repository,
        }
    }

    /// One Maven run in batch mode, offline under `--offline` (REQ-9514),
    /// with timeout and cancellation (REQ-1130) and a progress line
    /// (REQ-9515).
    ///
    /// # Errors
    /// Propagates the process-port errors classified by `tool::run_request`.
    pub fn run(&self, args: &[String]) -> Result<ProcessOutput, SyncError> {
        let mut request = ProcessRequest::new(self.mvn).current_dir(self.root);
        request.args.extend(
            args.iter()
                .map(|arg| std::ffi::OsString::from(arg.as_str())),
        );
        // Maven 3.9 outside batch mode colors its dependency-list output.
        request.args.push("-B".into());
        // Maven Daemon defaults to parallel execution and decorated logs.
        if self.options.settings.maven.daemon == Some(true)
            && self
                .mvn
                .file_stem()
                .is_some_and(|name| name.eq_ignore_ascii_case("mvnd"))
        {
            request
                .args
                .extend(["--serial", "--raw-streams"].map(std::ffi::OsString::from));
        }
        if self.options.offline {
            request.args.push("-o".into());
        }
        if let Some(repo) = &self.fallback_repository {
            request
                .args
                .push(format!("-Dmaven.repo.local={}", repo.display()).into());
        }
        if !self.options.settings.maven.profiles.is_empty() {
            request
                .args
                .push(format!("-P{}", self.options.settings.maven.profiles.join(",")).into());
        }
        for (name, value) in &self.options.settings.maven.properties {
            request.args.push(format!("-D{name}={value}").into());
        }
        request.envs.extend(
            self.options
                .sync_environment()
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        let started = std::time::Instant::now();
        let output = tool::run_request(self.process, &request, BuildTool::Maven, self.options);
        self.options
            .report_info(&run_line(args, started.elapsed().as_secs_f64()));
        output
    }
}

/// The output of a best-effort Maven run, which the sync goes on without:
/// `None` for one that couldn't start.
///
/// # Errors
///
/// An error that `SyncError::ends_sync`, which no best-effort fallback
/// may hide.
pub fn best_effort(
    ran: Result<ProcessOutput, SyncError>,
) -> Result<Option<ProcessOutput>, SyncError> {
    match ran {
        Ok(output) => Ok(Some(output)),
        Err(e) if e.ends_sync() => Err(e),
        Err(_) => Ok(None),
    }
}

/// The line `vlie sync` writes for one Maven run: its goals and phases, the
/// words that aren't options or an option's value, and its seconds.
pub fn run_line(args: &[String], seconds: f64) -> String {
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
