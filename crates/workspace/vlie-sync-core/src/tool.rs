// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running a build tool for a sync: a timed run that kills a hung tool, a
//! wrapper made executable before it runs, and the reading of what a failed
//! run reported.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use vlie_project_model::wrapper::BuildSystem;

use super::environment::SyncEnvironment;
use super::options::{BuildTool, SyncError};

/// How often a timed run checks whether the build tool exited. Short enough
/// that a run ends within a fraction of a second of its tool, long enough
/// that waiting on an hour-long build costs nothing measurable.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// The most lines of a build tool's report a sync error or a failed build
/// carries: enough for a build script's location and its error, few enough
/// that a stack trace doesn't bury them (REQ-1142).
pub const ERROR_LINES: usize = 20;

/// Run a build-tool request through its process port. A failed build that
/// found its JVM returns its status and output for the caller to interpret.
/// Output is drained while the process runs, and the runner terminates it
/// when the time limit is reached (REQ-1130).
///
/// # Errors
/// Returns [`SyncError::Cancelled`] on interruption, [`SyncError::Timeout`]
/// on timeout, [`SyncError::NoJvm`] when the launcher finds no JVM, and
/// [`SyncError::IoError`] for other process errors.
pub fn run_request(
    runner: &dyn vlie_core::ProcessRunner,
    request: &vlie_core::ProcessRequest,
    tool: BuildTool,
    options: &super::SyncOptions,
) -> Result<vlie_core::ProcessOutput, SyncError> {
    options.check_cancelled()?;
    let output = runner.output(request).map_err(|error| match error.kind() {
        std::io::ErrorKind::TimedOut => SyncError::Timeout {
            tool,
            after: options.timeout,
        },
        std::io::ErrorKind::Interrupted => SyncError::Cancelled,
        _ => SyncError::IoError(error),
    })?;
    if !output.success && reports_no_jvm(&output.stdout, &output.stderr) {
        return Err(SyncError::NoJvm);
    }
    Ok(output)
}

/// Timed, cancellable [`vlie_core::ProcessRunner`] adapter backed by
/// the command runner, preserving sync timeout, cancellation, output redaction,
/// and child termination for probes and helper compilations.
pub struct TimedProcessRunner<'a> {
    options: &'a super::SyncOptions,
    limit: Duration,
}

impl<'a> TimedProcessRunner<'a> {
    /// Creates a runner using `options`'s environment, timeout, cancellation,
    /// and output redactor.
    pub const fn new(options: &'a super::SyncOptions) -> Self {
        Self {
            options,
            limit: options.timeout,
        }
    }

    /// Creates a runner with an explicit time bound `limit` in place of
    /// `options.timeout`.
    pub const fn with_limit(options: &'a super::SyncOptions, limit: Duration) -> Self {
        Self { options, limit }
    }
}

impl vlie_core::ProcessRunner for TimedProcessRunner<'_> {
    fn output(
        &self,
        request: &vlie_core::ProcessRequest,
    ) -> std::io::Result<vlie_core::ProcessOutput> {
        let mut command = request.command();
        match run_within(&mut command, self.limit, self.options) {
            Ok(Some(output)) => Ok(vlie_core::ProcessOutput {
                success: output.status.success(),
                code: output.status.code(),
                stdout: output.stdout,
                stderr: output.stderr,
            }),
            Ok(None) => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "process timed out",
            )),
            Err(SyncError::Cancelled) => Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "sync cancelled",
            )),
            Err(SyncError::IoError(err)) => Err(err),
            Err(other) => Err(std::io::Error::other(other.to_string())),
        }
    }
}

/// Run a command to completion, draining output, or return `None` when it
/// is killed at the deadline. Cancellation or I/O errors end the run.
fn run_within(
    command: &mut Command,
    limit: Duration,
    options: &super::SyncOptions,
) -> Result<Option<Output>, SyncError> {
    options.check_cancelled()?;
    options.sync_environment().apply(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let status = match wait_until(&mut child, Instant::now() + limit, options) {
        Ok(Some(status)) => status,
        result => {
            child.kill().ok();
            child.wait().ok();
            return result.map(|_| None);
        }
    };
    let output = Output {
        status,
        stdout: options.redactor().redact_output(collect(stdout)),
        stderr: options.redactor().redact_output(collect(stderr)),
    };
    Ok(Some(output))
}

/// The exit status of `child` once it exits, or `None` when it is still
/// running at `deadline`.
fn wait_until(
    child: &mut Child,
    deadline: Instant,
    options: &super::SyncOptions,
) -> Result<Option<ExitStatus>, SyncError> {
    loop {
        options.check_cancelled()?;
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        let now = Instant::now();
        if now >= deadline {
            return Ok(None);
        }
        std::thread::sleep(POLL_INTERVAL.min(deadline - now));
    }
}

/// A thread reading `pipe` to its end.
fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> Option<JoinHandle<Vec<u8>>> {
    let mut pipe = pipe?;
    Some(std::thread::spawn(move || {
        let mut bytes = Vec::new();
        // A read error ends the capture; what was read is still the output.
        pipe.read_to_end(&mut bytes).ok();
        bytes
    }))
}

/// What the thread `drained` read.
fn collect(drained: Option<JoinHandle<Vec<u8>>>) -> Vec<u8> {
    drained
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default()
}

/// The wrapper script names to try, in order: the host's own script first.
/// Windows runs `mvnw.cmd` and `gradlew.bat` and can't execute the Unix shell
/// script a project ships next to them; a Unix host can't run the batch file.
pub const fn wrapper_names(
    windows_host: bool,
    unix: &'static str,
    windows: &'static str,
) -> [&'static str; 2] {
    if windows_host {
        [windows, unix]
    } else {
        [unix, windows]
    }
}

/// Filesystem observations required to resolve a build wrapper safely.
pub trait WrapperSource {
    /// Resolve a candidate when it names a regular file, following links.
    ///
    /// # Errors
    /// Returns an I/O error if a found file cannot be canonicalized.
    fn resolve_regular_file(&self, path: &Path) -> std::io::Result<Option<PathBuf>>;

    /// Whether a canonical directory crosses the root's trust boundary.
    fn has_nested_vcs_root(&self, directory: &Path, root: &Path) -> bool;
}

/// Wrapper observations using the local filesystem and workspace trust rules.
pub struct DiskWrapperSource;

impl WrapperSource for DiskWrapperSource {
    fn resolve_regular_file(&self, path: &Path) -> std::io::Result<Option<PathBuf>> {
        if path.is_file() {
            path.canonicalize()
                .map(|path| Some(vlie_project_model::trust::strip_verbatim_prefix(&path)))
        } else {
            Ok(None)
        }
    }

    fn has_nested_vcs_root(&self, directory: &Path, root: &Path) -> bool {
        vlie_project_model::trust::has_nested_vcs_root(directory, root)
    }
}

/// Locate the selected tool's wrapper, without changing its permissions.
pub fn find_wrapper(root: &Path, system: BuildSystem) -> std::io::Result<Option<PathBuf>> {
    find_wrapper_from(root, system, &DiskWrapperSource)
}

/// Locate a wrapper using the supplied filesystem observations.
///
/// # Errors
/// Returns an I/O error when a candidate cannot be resolved.
pub fn find_wrapper_from(
    root: &Path,
    system: BuildSystem,
    source: &dyn WrapperSource,
) -> std::io::Result<Option<PathBuf>> {
    let (unix, windows) = match system {
        BuildSystem::Gradle => ("gradlew", "gradlew.bat"),
        BuildSystem::Maven => ("mvnw", "mvnw.cmd"),
        BuildSystem::Bazel | BuildSystem::Unknown => return Ok(None),
    };
    for filename in wrapper_names(cfg!(windows), unix, windows) {
        if let Some(path) = source.resolve_regular_file(&root.join(filename))?
            && !source.has_nested_vcs_root(path.parent().unwrap_or(root), root)
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Locate Maven Daemon on the `PATH` of `environment`, only when the user
/// explicitly opted in.
pub fn find_maven_daemon(
    preference: Option<bool>,
    environment: &SyncEnvironment,
    root: &Path,
) -> Option<PathBuf> {
    if preference == Some(true) {
        return environment.which("mvnd", root);
    }
    None
}

/// Locate the selected tool's system launcher on the `PATH` of `environment`.
pub fn find_system_tool(
    system: BuildSystem,
    environment: &SyncEnvironment,
    root: &Path,
) -> Option<PathBuf> {
    let on_path = |name| environment.which(name, root);
    match system {
        BuildSystem::Gradle => on_path("gradle"),
        BuildSystem::Maven => on_path("mvn"),
        BuildSystem::Bazel => on_path("bazel").or_else(|| on_path("bazelisk")),
        BuildSystem::Unknown => None,
    }
}

/// Check the file type, platform suffix and the process's effective access.
pub fn launcher_ready(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let batch = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
    #[cfg(unix)]
    {
        use rustix::fs::{Access, AtFlags, CWD, accessat};
        !batch && accessat(CWD, path, Access::EXEC_OK, AtFlags::EACCESS).is_ok()
    }
    #[cfg(windows)]
    {
        batch
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    }
    #[cfg(not(any(unix, windows)))]
    !batch
}

/// Make the wrapper at `path` executable when it isn't, as a checkout that
/// lost the executable bit leaves it, and say so (REQ-1139).
///
/// Each class that may read the file may now run it: the bit is set where
/// its read bit is.
///
/// # Errors
///
/// [`SyncError::WrapperNotExecutable`] when its permissions can't be read
/// or set.
pub fn ensure_executable(path: &Path) -> Result<(), SyncError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let not_executable = |reason| SyncError::WrapperNotExecutable {
            path: path.to_path_buf(),
            reason,
        };
        let mode = std::fs::metadata(path)
            .map_err(not_executable)?
            .permissions()
            .mode();
        if mode & 0o111 != 0 {
            return Ok(());
        }
        let added = (mode & 0o444) >> 2;
        let executable = mode | if added == 0 { 0o100 } else { added };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(executable))
            .map_err(not_executable)?;
        tracing::warn!(
            wrapper = %path.display(),
            "the build wrapper was not executable; set its executable bit and retrying"
        );
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Borrowed build-tool output, shared by process-port and OS-command
/// adapters. Report interpretation observes the same bytes and success
/// status regardless of how the process ran.
#[derive(Clone, Copy)]
pub struct BuildOutput<'a> {
    status: BuildStatus,
    pub(crate) stdout: &'a [u8],
    pub(crate) stderr: &'a [u8],
}

#[derive(Clone, Copy)]
enum BuildStatus {
    Os(ExitStatus),
    Process { success: bool, code: Option<i32> },
}

impl<'a> From<&'a Output> for BuildOutput<'a> {
    fn from(output: &'a Output) -> Self {
        Self {
            status: BuildStatus::Os(output.status),
            stdout: &output.stdout,
            stderr: &output.stderr,
        }
    }
}

impl<'a> From<&'a vlie_core::ProcessOutput> for BuildOutput<'a> {
    fn from(output: &'a vlie_core::ProcessOutput) -> Self {
        Self {
            status: BuildStatus::Process {
                success: output.success,
                code: output.code,
            },
            stdout: &output.stdout,
            stderr: &output.stderr,
        }
    }
}

impl BuildOutput<'_> {
    /// Whether the process reported success.
    pub fn success(self) -> bool {
        match self.status {
            BuildStatus::Os(status) => status.success(),
            BuildStatus::Process { success, .. } => success,
        }
    }

    /// The exit status for a tool that supplied no useful report text.
    pub fn status_description(self) -> String {
        match self.status {
            BuildStatus::Os(status) => status.to_string(),
            BuildStatus::Process {
                code: Some(code), ..
            } => format!("exit status: {code}"),
            BuildStatus::Process { code: None, .. } => "signal or unknown status".to_string(),
        }
    }
}

/// The first relevant lines of what a failed `tool` run reported, at most
/// [`ERROR_LINES`] (REQ-1142).
///
/// Gradle's are its failure report's `* Where:` and `* What went wrong:`
/// blocks, up to the `* Try:` advice; Maven's are its `[ERROR]` lines, which
/// it logs to standard output, without the help links and the advice to run
/// again. A report with none of those gives its first non-empty lines.
pub fn error_lines<'a>(tool: BuildTool, output: impl Into<BuildOutput<'a>>) -> String {
    let output = output.into();
    let stderr = String::from_utf8_lossy(output.stderr);
    let stdout = String::from_utf8_lossy(output.stdout);
    let relevant = match tool {
        BuildTool::Gradle => gradle_failure(&stderr),
        BuildTool::Maven => maven_errors(&stdout, &stderr),
        BuildTool::Bazel => bazel_errors(&stderr),
    };
    let lines = if relevant.is_empty() {
        stderr
            .lines()
            .chain(stdout.lines())
            .map(str::trim_end)
            .filter(|line| !line.trim().is_empty())
            .take(ERROR_LINES)
            .collect()
    } else {
        relevant
    };
    lines.join("\n")
}

/// The `* Where:` and `* What went wrong:` blocks of Gradle's failure
/// report, without blank lines.
fn gradle_failure(stderr: &str) -> Vec<&str> {
    let mut lines = stderr.lines().map(str::trim_end);
    let Some(first) = lines
        .by_ref()
        .find(|line| line.starts_with("* Where:") || line.starts_with("* What went wrong:"))
    else {
        return Vec::new();
    };
    std::iter::once(first)
        .chain(lines.take_while(|line| {
            !line.starts_with("* Try:")
                && !line.starts_with("* Exception is:")
                && !line.starts_with("BUILD FAILED")
        }))
        .filter(|line| !line.trim().is_empty())
        .take(ERROR_LINES)
        .collect()
}

/// Maven's `-fn` can turn a failed reactor's exit status into success
/// without suppressing its error report.
pub fn maven_failure<'a>(output: impl Into<BuildOutput<'a>>) -> Option<String> {
    let output = output.into();
    if !output.success() {
        let lines = error_lines(BuildTool::Maven, output);
        return Some(if lines.is_empty() {
            format!("Maven exited with {}", output.status_description())
        } else {
            lines
        });
    }
    let stdout = String::from_utf8_lossy(output.stdout);
    let stderr = String::from_utf8_lossy(output.stderr);
    let errors = maven_errors(&stdout, &stderr);
    (!errors.is_empty()).then(|| errors.join("\n"))
}

/// Maven's `[ERROR]` lines, without the help links and the advice to run
/// again, each with its `-> [Help 1]` link cut.
fn maven_errors<'a>(stdout: &'a str, stderr: &'a str) -> Vec<&'a str> {
    const BOILERPLATE: [&str; 7] = [
        "Re-run Maven using",
        "To see the full stack trace",
        "For more information about the errors",
        "[Help ",
        "After correcting the problems",
        "mvn <args>",
        "mvn <goals>",
    ];
    stdout
        .lines()
        .chain(stderr.lines())
        .map(str::trim_end)
        .filter(|line| line.starts_with("[ERROR]"))
        .map(|line| line.split(" -> [Help ").next().unwrap_or(line))
        .filter(|line| {
            let message = line.trim_start_matches("[ERROR]").trim();
            !message.is_empty() && !BOILERPLATE.iter().any(|b| message.starts_with(b))
        })
        .take(ERROR_LINES)
        .collect()
}

/// Bazel's `ERROR:` lines from standard error.
fn bazel_errors(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .map(str::trim_end)
        .filter(|line| line.starts_with("ERROR:") || line.starts_with("FATAL:"))
        .take(ERROR_LINES)
        .collect()
}

/// The words of a launcher that found no JVM to start the build tool on:
/// the Gradle wrapper, `gradle`, the Maven wrapper, `mvn`, `mvnd`,
/// and macOS's `/usr/bin/java` stub (REQ-1131).
const NO_JVM: [&str; 8] = [
    "JAVA_HOME is not set and no 'java' command could be found",
    "JAVA_HOME is set to an invalid directory",
    "JAVA_HOME environment variable is not defined correctly",
    "JAVA_HOME is not defined correctly",
    "JAVA_HOME not found in your environment",
    "Could not get value for Environment.JAVA_HOME",
    "Unable to locate a Java Runtime",
    "No Java runtime present",
];

/// Whether the launcher that ran in `output` found no JVM to start the
/// build tool on.
/// Whether the launcher output reports that its JVM is unavailable.
pub fn found_no_jvm<'a>(output: impl Into<BuildOutput<'a>>) -> bool {
    let output = output.into();
    reports_no_jvm(output.stdout, output.stderr)
}

fn reports_no_jvm(stdout: &[u8], stderr: &[u8]) -> bool {
    let stderr = String::from_utf8_lossy(stderr);
    let stdout = String::from_utf8_lossy(stdout);
    stderr
        .lines()
        .chain(stdout.lines())
        .any(|line| NO_JVM.iter().any(|words| line.contains(words)))
}
