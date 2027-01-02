// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::PathBuf;
    use std::process::{Command, ExitStatus, Output, Stdio};
    use std::time::Duration;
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
        let request = vlie_core::ProcessRequest::new("sh").arg("-c").arg(format!(
            "echo $$ > '{}' && mv '{}' '{}'; exec sleep 60",
            tmp.display(),
            tmp.display(),
            pid.display()
        ));
        let options = SyncOptions::new(Default::default()).timeout(Duration::from_secs(2));
        let ran = run_request(
            &TimedProcessRunner::new(&options),
            &request,
            BuildTool::Gradle,
            &options,
        );
        assert!(
            matches!(ran, Err(SyncError::Timeout { tool: BuildTool::Gradle, after })
                if after == Duration::from_secs(2)),
            "{ran:?}"
        );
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
        let request = vlie_core::ProcessRequest::new("sh").arg("-c").arg(
            "i=0; while [ $i -lt 20000 ]; do echo line$i; i=$((i+1)); done; echo err >&2; exit 3",
        );
        let options = SyncOptions::new(Default::default()).timeout(Duration::from_secs(60));
        let output = run_request(
            &TimedProcessRunner::new(&options),
            &request,
            BuildTool::Maven,
            &options,
        )
        .unwrap();
        assert_eq!(output.code, Some(3));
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
        let request = vlie_core::ProcessRequest::new("sh").arg("-c").arg(
            "echo \"ERROR: JAVA_HOME is not set and no 'java' command could be found in your \
             PATH.\" >&2; exit 1",
        );
        let options = SyncOptions::new(Default::default()).timeout(Duration::from_secs(60));
        let ran = run_request(
            &TimedProcessRunner::new(&options),
            &request,
            BuildTool::Gradle,
            &options,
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
        let running = pid_file.clone();
        std::thread::spawn(move || {
            while !running.exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            flag.store(true, Ordering::SeqCst);
        });
        let script = "echo $$ > \"$1.part\"; mv \"$1.part\" \"$1\"; exec sleep 60";
        let request = vlie_core::ProcessRequest::new("sh")
            .arg("-c")
            .arg(script)
            .arg("sh")
            .arg(&pid_file);
        let result = run_request(
            &TimedProcessRunner::new(&options),
            &request,
            BuildTool::Gradle,
            &options,
        );
        assert!(matches!(result, Err(SyncError::Cancelled)));
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .output()
            .unwrap();
        assert!(!alive.status.success(), "process {pid} still runs");
    }

    #[test]
    fn build_process_requests_map_port_failures_and_launcher_errors() {
        use std::io::ErrorKind;
        use vlie_core::{ProcessOutput, ProcessRequest};
        use vlie_test_mocks::MockProcessRunner;

        let runner = MockProcessRunner::new();
        let request = ProcessRequest::new("/mock/build").arg("model");
        let timeout = Duration::from_secs(17);
        let options = SyncOptions::new(PathBuf::new()).timeout(timeout);
        let run = || run_request(&runner, &request, BuildTool::Bazel, &options);
        for (kind, expected) in [
            (ErrorKind::TimedOut, "timeout"),
            (ErrorKind::Interrupted, "cancelled"),
            (ErrorKind::PermissionDenied, "io"),
        ] {
            runner.script_err(&request.program, kind, expected);
            let error = run().unwrap_err();
            match expected {
                "timeout" => assert!(
                    matches!(error, SyncError::Timeout { tool: BuildTool::Bazel, after } if after == timeout)
                ),
                "cancelled" => assert!(matches!(error, SyncError::Cancelled)),
                _ => assert!(matches!(error, SyncError::IoError(err) if err.kind() == kind)),
            }
        }
        let mut output = ProcessOutput {
            success: false,
            code: Some(1),
            stdout: b"ordinary output".to_vec(),
            stderr: b"JAVA_HOME is not defined correctly".to_vec(),
        };
        runner.script_ok(&request.program, output.clone());
        assert!(matches!(run(), Err(SyncError::NoJvm)));

        output.success = true;
        output.code = Some(0);
        runner.script_ok(&request.program, output.clone());
        assert_eq!(run().unwrap(), output);

        output.success = false;
        output.code = Some(3);
        output.stderr = b"build failed".to_vec();
        runner.script_ok(&request.program, output.clone());
        assert_eq!(run().unwrap(), output);
        assert_eq!(runner.recorded_requests(), vec![request; 6]);
    }
}

#[test]
fn report_parsers_accept_process_port_output_without_losing_status_or_streams() {
    use std::process::{ExitStatus, Output};
    use vlie_core::ProcessOutput;
    use vlie_sync_core::BuildTool;
    use vlie_sync_core::tool::{BuildOutput, error_lines, found_no_jvm, maven_failure};

    for (tool, stdout, stderr, expected) in [
        (
            BuildTool::Maven,
            "[ERROR] broken -> [Help 1]\n",
            "",
            "[ERROR] broken",
        ),
        (
            BuildTool::Gradle,
            "",
            "* What went wrong:\nfailed task\n* Try:\nretry",
            "* What went wrong:\nfailed task",
        ),
        (
            BuildTool::Bazel,
            "",
            "INFO: compiling\nFATAL: could not build\n",
            "FATAL: could not build",
        ),
    ] {
        let output = Output {
            status: ExitStatus::default(),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        };
        let port = ProcessOutput {
            success: true,
            code: Some(0),
            stdout: output.stdout.clone(),
            stderr: output.stderr.clone(),
        };
        assert_eq!(error_lines(tool, &output), expected);
        assert_eq!(error_lines(tool, &port), expected);
        assert_eq!(maven_failure(&port), maven_failure(&output));
        assert_eq!(found_no_jvm(&port), found_no_jvm(&output));
    }
    let mut silent = ProcessOutput {
        success: false,
        code: Some(13),
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    assert!(!BuildOutput::from(&silent).success());
    assert_eq!(
        BuildOutput::from(&silent).status_description(),
        "exit status: 13"
    );
    assert_eq!(
        maven_failure(&silent).as_deref(),
        Some("Maven exited with exit status: 13")
    );
    silent.code = None;
    assert_eq!(
        maven_failure(&silent).as_deref(),
        Some("Maven exited with signal or unknown status")
    );
    silent.stdout = b"Unable to locate a Java Runtime".to_vec();
    assert!(found_no_jvm(&silent));
    silent.success = true;
    silent.code = Some(0);
    assert_eq!(maven_failure(&silent), None);
}

/// The same command request goes through the timed adapter's configured
/// process environment, preserving explicit overrides and removals.
#[cfg(unix)]
#[test]
fn timed_process_adapter_preserves_request_environment_edits() {
    use std::path::PathBuf;
    use vlie_core::{ProcessRequest, ProcessRunner};
    use vlie_sync_core::{SyncOptions, tool::TimedProcessRunner};

    let options = SyncOptions::new(PathBuf::new()).with_environment(
        [
            ("KEEP", "old"),
            ("REMOVE", "inherited"),
            ("UNCHANGED", "base"),
        ]
        .into_iter()
        .collect(),
    );
    let request = ProcessRequest::new("/bin/sh")
        .arg("-c")
        .arg("printf '%s|%s|%s' \"$KEEP\" \"${REMOVE-unset}\" \"$UNCHANGED\"")
        .env("KEEP", "new")
        .env_remove("REMOVE");
    let output = TimedProcessRunner::new(&options).output(&request).unwrap();
    assert!(output.success);
    assert_eq!(output.stdout, b"new|unset|base");
}

#[test]
fn find_wrapper_rejects_directory_candidates_before_trying_regular_files() {
    use vlie_project_model::BuildSystem;
    use vlie_sync_core::tool::{find_wrapper, find_wrapper_from, wrapper_names};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let temp = tempfile::tempdir().unwrap();
    let root =
        vlie_project_model::trust::strip_verbatim_prefix(&temp.path().canonicalize().unwrap());
    let mut memory = MemoryWorkspaceSource::new(root.clone());
    for (system, unix, windows) in [
        (BuildSystem::Gradle, "gradlew", "gradlew.bat"),
        (BuildSystem::Maven, "mvnw", "mvnw.cmd"),
    ] {
        let [preferred, alternate] = wrapper_names(cfg!(windows), unix, windows);
        let directory = root.join(preferred);
        let fallback = root.join(alternate);
        std::fs::create_dir(&directory).unwrap();
        memory.directory(directory.clone());
        assert_eq!(
            find_wrapper_from(&root, system, &memory).unwrap(),
            None,
            "{preferred}"
        );
        assert_eq!(find_wrapper(&root, system).unwrap(), None, "{preferred}");
        std::fs::write(&fallback, "").unwrap();
        memory.file(fallback.clone(), "");
        let expected =
            vlie_project_model::trust::strip_verbatim_prefix(&fallback.canonicalize().unwrap());
        assert_eq!(
            find_wrapper_from(&root, system, &memory).unwrap(),
            Some(expected.clone())
        );
        assert_eq!(find_wrapper(&root, system).unwrap(), Some(expected));
        std::fs::remove_dir(&directory).unwrap();
        std::fs::remove_file(&fallback).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn find_wrapper_rejects_links_to_directories_and_socket_candidates() {
    use std::os::unix::{fs::symlink, net::UnixListener};
    use vlie_project_model::BuildSystem;
    use vlie_sync_core::tool::find_wrapper;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let directory = root.join("directory");
    std::fs::create_dir(&directory).unwrap();
    let preferred = root.join("gradlew");
    symlink(directory, &preferred).unwrap();
    let socket = root.join("gradlew.bat");
    let _listener = UnixListener::bind(&socket).unwrap();
    assert_eq!(find_wrapper(root, BuildSystem::Gradle).unwrap(), None);
    std::fs::remove_file(&preferred).unwrap();
    let target = root.join("actual-wrapper");
    std::fs::write(&target, "").unwrap();
    symlink(&target, &preferred).unwrap();
    assert_eq!(
        find_wrapper(root, BuildSystem::Gradle).unwrap(),
        Some(target.canonicalize().unwrap())
    );
}

#[test]
fn find_wrapper_from_preserves_order_identity_and_nested_trust() {
    use std::path::Path;
    use vlie_project_model::BuildSystem;
    use vlie_sync_core::tool::{find_wrapper_from, wrapper_names};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let root = Path::new("/workspace");
    let mut source = MemoryWorkspaceSource::new(root);
    let [preferred, alternate] = wrapper_names(cfg!(windows), "gradlew", "gradlew.bat");
    source.directory(root.join(preferred));
    source.file(root.join(alternate), "");
    assert_eq!(
        find_wrapper_from(root, BuildSystem::Gradle, &source).unwrap(),
        Some(root.join(alternate))
    );
    let linked = root.join("tools/gradle");
    source.file(linked.clone(), "");
    source.link(root.join(preferred), linked.clone());
    assert_eq!(
        find_wrapper_from(root, BuildSystem::Gradle, &source).unwrap(),
        Some(linked)
    );
    source.directory(root.join("tools/.git"));
    assert_eq!(
        find_wrapper_from(root, BuildSystem::Gradle, &source).unwrap(),
        Some(root.join(alternate))
    );
    assert_eq!(
        find_wrapper_from(root, BuildSystem::Maven, &source).unwrap(),
        None
    );
    assert_eq!(
        find_wrapper_from(root, BuildSystem::Bazel, &source).unwrap(),
        None
    );
}
