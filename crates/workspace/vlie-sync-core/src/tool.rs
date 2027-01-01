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

/// Run `command` to completion, capturing its output, and kill it once it
/// runs past `timeout` (REQ-1130).
///
/// The output is drained while the tool runs, so a tool that writes more
/// than a pipe holds never blocks on a full pipe. A killed tool fails the
/// run with [`SyncError::Timeout`]; its output is dropped, and the threads
/// draining it end when the last process holding the pipes does. A
/// launcher that found no JVM to start the tool on fails the run with
/// [`SyncError::NoJvm`] (REQ-1131): the launcher, which reads `JAVA_HOME`
/// and `PATH` its own way, is the one that knows.
///
/// # Errors
///
/// [`SyncError::Timeout`] when the tool ran past `timeout`,
/// [`SyncError::NoJvm`] when its launcher found no JVM, and
/// [`SyncError::IoError`] when it couldn't be started or waited on.
pub fn run(
    command: &mut Command,
    tool: BuildTool,
    options: &super::SyncOptions,
) -> Result<Output, SyncError> {
    let Some(output) = run_timed(command, options)? else {
        return Err(SyncError::Timeout {
            tool,
            after: options.timeout,
        });
    };
    if !output.status.success() && found_no_jvm(&output) {
        return Err(SyncError::NoJvm);
    }
    Ok(output)
}

/// Run `command` to completion as [`run`] does, or give `None` once it is
/// killed for running past the sync's timeout.
///
/// # Errors
///
/// [`SyncError::Cancelled`] when the sync is canceled and
/// [`SyncError::IoError`] when the command couldn't be started or waited on.
pub fn run_timed(
    command: &mut Command,
    options: &super::SyncOptions,
) -> Result<Option<Output>, SyncError> {
    run_within(command, options.timeout, options)
}

/// Timed, cancellable [`vlie_core::ProcessRunner`] adapter backed by
/// [`run_within`], preserving sync timeout, cancellation, output redaction,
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
        let mut command = Command::new(&request.program);
        command.args(&request.args);
        if let Some(dir) = &request.current_dir {
            command.current_dir(dir);
        }
        for (key, value) in &request.envs {
            command.env(key, value);
        }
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

/// Run `command` as [`run_timed`] does, for at most `limit` in place of the
/// sync's timeout.
///
/// # Errors
///
/// As [`run_timed`].
pub fn run_within(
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

/// Locate the selected tool's wrapper, without changing its permissions.
pub fn find_wrapper(root: &Path, system: BuildSystem) -> std::io::Result<Option<PathBuf>> {
    let (unix, windows) = match system {
        BuildSystem::Gradle => ("gradlew", "gradlew.bat"),
        BuildSystem::Maven => ("mvnw", "mvnw.cmd"),
        BuildSystem::Bazel | BuildSystem::Unknown => return Ok(None),
    };
    for filename in wrapper_names(cfg!(windows), unix, windows) {
        let path = root.join(filename);
        if path.exists() {
            let path = vlie_project_model::trust::strip_verbatim_prefix(&path.canonicalize()?);
            if !vlie_project_model::trust::has_nested_vcs_root(path.parent().unwrap_or(root), root)
            {
                return Ok(Some(path));
            }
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

/// The first relevant lines of what a failed `tool` run reported, at most
/// [`ERROR_LINES`] (REQ-1142).
///
/// Gradle's are its failure report's `* Where:` and `* What went wrong:`
/// blocks, up to the `* Try:` advice; Maven's are its `[ERROR]` lines, which
/// it logs to standard output, without the help links and the advice to run
/// again. A report with none of those gives its first non-empty lines.
pub fn error_lines(tool: BuildTool, output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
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
pub fn maven_failure(output: &Output) -> Option<String> {
    if !output.status.success() {
        let lines = error_lines(BuildTool::Maven, output);
        return Some(if lines.is_empty() {
            format!("Maven exited with {}", output.status)
        } else {
            lines
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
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
fn found_no_jvm(output: &Output) -> bool {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    stderr
        .lines()
        .chain(stdout.lines())
        .any(|line| NO_JVM.iter().any(|words| line.contains(words)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(stdout: &str, stderr: &str) -> Output {
        Output {
            status: ExitStatus::default(),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    /// REQ-1130: a tool that runs past its timeout is killed, and the run
    /// fails with the timeout instead of waiting for it.
    #[cfg(unix)]
    #[test]
    fn a_tool_running_past_its_timeout_is_killed() {
        let dir = tempfile::TempDir::new().unwrap();
        let pid = dir.path().join("pid");
        let tmp = dir.path().join("pid.tmp");
        let mut command = Command::new("sh");
        command.arg("-c").arg(format!(
            "echo $$ > '{}' && mv '{}' '{}'; exec sleep 60",
            tmp.display(),
            tmp.display(),
            pid.display()
        ));
        let started = Instant::now();
        let ran = run(
            &mut command,
            BuildTool::Gradle,
            &super::super::SyncOptions::new(Default::default()).timeout(Duration::from_secs(2)),
        );
        assert!(
            matches!(ran, Err(SyncError::Timeout { tool: BuildTool::Gradle, after })
                if after == Duration::from_secs(2)),
            "{ran:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(30));
        let pid = std::fs::read_to_string(&pid).unwrap();
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(!alive.success(), "the tool {} still runs", pid.trim());
    }

    /// A tool that ends in time gives its whole output, even one larger than
    /// a pipe holds.
    #[cfg(unix)]
    #[test]
    fn a_tool_ending_in_time_gives_its_whole_output() {
        let mut command = Command::new("sh");
        command.arg("-c").arg(
            "i=0; while [ $i -lt 20000 ]; do echo line$i; i=$((i+1)); done; echo err >&2; exit 3",
        );
        let output = run(
            &mut command,
            BuildTool::Maven,
            &super::super::SyncOptions::new(Default::default()).timeout(Duration::from_secs(60)),
        )
        .unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).lines().count(),
            20000
        );
        assert_eq!(String::from_utf8_lossy(&output.stderr), "err\n");
    }

    /// REQ-1139: a wrapper that isn't executable is made so, where it is
    /// readable, and one that is stays as it was.
    #[cfg(unix)]
    #[test]
    fn a_wrapper_that_is_not_executable_is_made_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::TempDir::new().unwrap();
        let wrapper = dir.path().join("gradlew");
        std::fs::write(&wrapper, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o640)).unwrap();
        ensure_executable(&wrapper).unwrap();
        let mode = std::fs::metadata(&wrapper).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750);
        ensure_executable(&wrapper).unwrap();
        let again = std::fs::metadata(&wrapper).unwrap().permissions().mode();
        assert_eq!(again & 0o777, 0o750);
    }

    /// A Windows host tries the batch wrapper before the shell
    /// script, and every other host the reverse.
    #[test]
    fn a_wrapper_lookup_puts_the_host_script_first() {
        assert_eq!(
            wrapper_names(true, "mvnw", "mvnw.cmd"),
            ["mvnw.cmd", "mvnw"]
        );
        assert_eq!(
            wrapper_names(false, "mvnw", "mvnw.cmd"),
            ["mvnw", "mvnw.cmd"]
        );
        assert_eq!(
            wrapper_names(true, "gradlew", "gradlew.bat"),
            ["gradlew.bat", "gradlew"]
        );
    }

    /// REQ-1139: a wrapper whose permissions can't be read is an error that
    /// says to set the bit by hand.
    #[cfg(unix)]
    #[test]
    fn a_wrapper_that_cannot_be_made_executable_says_so() {
        let dir = tempfile::TempDir::new().unwrap();
        let error = ensure_executable(&dir.path().join("gone")).unwrap_err();
        assert!(error.to_string().contains("chmod +x"), "{error}");
    }

    /// REQ-1142: a Gradle failure gives its `* Where:` and `* What went
    /// wrong:` blocks, not the advice after them.
    #[test]
    fn a_gradle_failure_gives_where_and_what_went_wrong() {
        let stderr = "\nFAILURE: Build failed with an exception.\n\n\
                      * Where:\nBuild file '/p/build.gradle' line: 3\n\n\
                      * What went wrong:\nA problem occurred evaluating root project 'p'.\n\
                      > Could not find method implementatoin()\n\n\
                      * Try:\n> Run with --stacktrace option to get the stack trace.\n\n\
                      BUILD FAILED in 1s\n";
        assert_eq!(
            error_lines(BuildTool::Gradle, &output("", stderr)),
            "* Where:\nBuild file '/p/build.gradle' line: 3\n* What went wrong:\n\
             A problem occurred evaluating root project 'p'.\n\
             > Could not find method implementatoin()"
        );
    }

    /// REQ-1142: a report without Gradle's blocks gives its first non-empty
    /// lines, at most [`ERROR_LINES`].
    #[test]
    fn a_report_without_blocks_gives_its_first_lines() {
        let stderr: String = (0..50).map(|i| format!("line {i}\n\n")).collect();
        let lines = error_lines(BuildTool::Gradle, &output("", &stderr));
        assert_eq!(lines.lines().count(), ERROR_LINES);
        assert!(lines.starts_with("line 0\nline 1\n"), "{lines}");
    }

    /// REQ-1142: a Maven failure gives its `[ERROR]` lines from standard
    /// output without the help links and the advice to run again.
    #[test]
    fn a_maven_failure_gives_its_error_lines() {
        let stdout = "[INFO] Scanning for projects...\n\
                      [ERROR] [ERROR] Some problems were encountered while processing the POMs:\n\
                      [ERROR] Non-parseable POM /p/pom.xml: end tag name </projet> must match \
                      start tag name <project> @ line 3, column 9 @ line 3, column 9\n\
                      [ERROR] The build could not read 1 project -> [Help 1]\n\
                      [ERROR] \n\
                      [ERROR] To see the full stack trace of the errors, re-run Maven with the \
                      -e switch.\n\
                      [ERROR] Re-run Maven using the -X switch to enable full debug logging.\n\
                      [ERROR] For more information about the errors and possible solutions, \
                      please read:\n\
                      [ERROR] [Help 1] http://cwiki.apache.org/confluence/display/MAVEN/\
                      ModelParseException\n";
        let lines = error_lines(BuildTool::Maven, &output(stdout, ""));
        assert_eq!(
            lines,
            "[ERROR] [ERROR] Some problems were encountered while processing the POMs:\n\
             [ERROR] Non-parseable POM /p/pom.xml: end tag name </projet> must match start tag \
             name <project> @ line 3, column 9 @ line 3, column 9\n\
             [ERROR] The build could not read 1 project"
        );
    }

    /// REQ-1131: every launcher's words for a missing JVM mean no JVM.
    #[test]
    fn a_launcher_without_a_jvm_means_no_jvm() {
        assert!(!found_no_jvm(&output("", "BUILD FAILED\n")));
        for message in [
            "ERROR: JAVA_HOME is not set and no 'java' command could be found in your PATH.",
            "ERROR: JAVA_HOME is set to an invalid directory: /nowhere",
            "The JAVA_HOME environment variable is not defined correctly,",
            "Error: JAVA_HOME is not defined correctly.",
            "Error: JAVA_HOME not found in your environment.",
            "java.lang.IllegalStateException: Could not get value for Environment.JAVA_HOME",
            "The operation couldn’t be completed. Unable to locate a Java Runtime.",
            "No Java runtime present, requesting install.",
        ] {
            assert!(found_no_jvm(&output("", message)), "{message}");
        }
    }

    /// REQ-1131: a launcher that exits for want of a JVM fails the run with
    /// [`SyncError::NoJvm`].
    #[cfg(unix)]
    #[test]
    fn a_run_whose_launcher_finds_no_jvm_fails_with_no_jvm() {
        let mut command = Command::new("sh");
        command.arg("-c").arg(
            "echo \"ERROR: JAVA_HOME is not set and no 'java' command could be found in your \
             PATH.\" >&2; exit 1",
        );
        let ran = run(
            &mut command,
            BuildTool::Gradle,
            &super::super::SyncOptions::new(Default::default()).timeout(Duration::from_secs(60)),
        );
        assert!(matches!(ran, Err(SyncError::NoJvm)), "{ran:?}");
    }

    /// Cancelling a sync ends the build tool it runs, not only the wait.
    #[cfg(unix)]
    #[test]
    fn a_cancelled_run_stops_the_process() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let tmp = tempfile::tempdir().unwrap();
        let pid_file = tmp.path().join("pid");
        let flag = Arc::new(AtomicBool::new(false));
        let options = crate::SyncOptions::new(PathBuf::new()).cancellable(flag.clone());
        let started = Instant::now();
        let running = pid_file.clone();
        std::thread::spawn(move || {
            while !running.exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            flag.store(true, Ordering::SeqCst);
        });
        let script = "echo $$ > \"$1.part\"; mv \"$1.part\" \"$1\"; exec sleep 60";
        let result = run(
            Command::new("sh").args(["-c", script, "sh"]).arg(&pid_file),
            BuildTool::Gradle,
            &options,
        );
        assert!(matches!(result, Err(SyncError::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(50));
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .output()
            .unwrap();
        assert!(!alive.status.success(), "process {pid} still runs");
    }
}
