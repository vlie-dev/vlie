// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::PathBuf;
    use std::process::{Command, ExitStatus, Output, Stdio};
    use std::time::{Duration, Instant};
    use vlie_sync_core::tool::*;
    use vlie_sync_core::{BuildTool, SyncError, SyncOptions};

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
            &SyncOptions::new(Default::default()).timeout(Duration::from_secs(2)),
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
            &SyncOptions::new(Default::default()).timeout(Duration::from_secs(60)),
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
            &SyncOptions::new(Default::default()).timeout(Duration::from_secs(60)),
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
        let options = SyncOptions::new(PathBuf::new()).cancellable(flag.clone());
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
