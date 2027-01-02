// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Native adapter contracts paired with their shared scripted substitutes.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(unix)]
#[test]
fn copy_program_arguments_and_fallback_match_the_scripted_copy_port() {
    use std::fs;
    use vlie_test_mocks::xtask_copy::{CopyRequest, ScriptedCopy};
    use vlie_xtask_core::filesystem::{CopyMode, CopyOutcome, clone_directory, copy_cow};

    const CHILD: &str = "VLIE_TEST_COPY_ADAPTER";
    if let Ok(mode) = std::env::var(CHILD) {
        let source = Path::new("source with spaces").canonicalize().unwrap();
        let destination = source.parent().unwrap().join("destination with spaces");
        let responses = if mode == "reflink" {
            vec![Ok(CopyOutcome::Success), Ok(CopyOutcome::Success)]
        } else {
            vec![
                Ok(CopyOutcome::Success),
                Ok(CopyOutcome::Failed("exit 1".into())),
                Ok(CopyOutcome::Success),
                Ok(CopyOutcome::Success),
            ]
        };
        let scripted = ScriptedCopy::new(responses);
        assert_eq!(
            copy_cow(&source, &destination).unwrap(),
            clone_directory(&scripted, &source, &destination).unwrap()
        );
        assert_eq!(
            fs::read_to_string(destination.join("file")).unwrap(),
            "content"
        );
        assert!(!destination.join("partial").exists());
        let mut arguments = Vec::new();
        for request in scripted.calls().iter() {
            if let CopyRequest::Copy(mode, source, destination) = request {
                match mode {
                    CopyMode::Reflink if cfg!(target_os = "macos") => {
                        arguments.push("-cRp".to_owned());
                    }
                    CopyMode::Reflink => {
                        arguments.extend(["--reflink=auto".to_owned(), "-Rp".to_owned()]);
                    }
                    CopyMode::Plain => arguments.push("-Rp".to_owned()),
                }
                arguments.extend([
                    source.display().to_string(),
                    destination.display().to_string(),
                ]);
            }
        }
        assert_eq!(
            fs::read_to_string("copy-arguments.txt")
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            arguments
        );
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    // A failed clone deliberately leaves output that the fallback must remove first.
    vlie_test_support::write_executable(
        scratch.path().join("cp"),
        r#"#!/bin/sh
printf '%s\n' "$@" >> copy-arguments.txt
case "$1" in
  --reflink=auto) shift 2 ;;
  -cRp) shift ;;
  -Rp)
    shift
    [ ! -e "$2" ] || exit 9
    exec /bin/cp -Rp "$1" "$2"
    ;;
  *) exit 8 ;;
esac
if [ "$VLIE_TEST_COPY_ADAPTER" = reflink ]; then
  exec /bin/cp -Rp "$1" "$2"
fi
/bin/mkdir "$2" || exit 7
printf 'partial' > "$2/partial"
exit 1
"#,
    )
    .unwrap();
    for mode in ["reflink", "fallback"] {
        let case_dir = scratch.path().join(mode);
        fs::create_dir_all(case_dir.join("source with spaces")).unwrap();
        fs::write(case_dir.join("source with spaces/file"), "content").unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "adapters::copy_program_arguments_and_fallback_match_the_scripted_copy_port",
            ])
            .env(CHILD, mode)
            .env("PATH", scratch.path())
            .current_dir(&case_dir)
            .output()
            .unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{mode}: {result:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn github_program_arguments_bodies_and_results_match_the_scripted_transport() {
    use serde_json::json;
    use std::fs;
    use vlie_test_mocks::xtask_github::ScriptedGitHub;
    use vlie_xtask_core::github::{GitHub, Response};

    const CHILD: &str = "VLIE_TEST_GH_ADAPTER";
    if std::env::var_os(CHILD).is_some() {
        let scripted = ScriptedGitHub::new([
            Ok(Response {
                success: true,
                stdout: br#"[{"items":[1]},{"items":[2]}]"#.to_vec(),
                stderr: Vec::new(),
            }),
            Ok(Response {
                success: true,
                stdout: br#"{"ok":true}"#.to_vec(),
                stderr: Vec::new(),
            }),
            Ok(Response {
                success: false,
                stdout: Vec::new(),
                stderr: b"denied (HTTP 403)\n".to_vec(),
            }),
        ]);
        let expected = GitHub::with_transport("owner/repository", &scripted);
        let native = GitHub::new("owner/repository");
        let payload = json!({"body": "some text\nwith Unicode é"});
        assert_eq!(
            native.list("artifacts", Some("items")).unwrap(),
            expected.list("artifacts", Some("items")).unwrap()
        );
        assert_eq!(
            native.patch("issues/1", &payload).unwrap(),
            expected.patch("issues/1", &payload).unwrap()
        );
        assert_eq!(
            native.delete("issues/1").unwrap_err().to_string(),
            expected.delete("issues/1").unwrap_err().to_string()
        );
        assert!(scripted.delays().is_empty());
        let mut arguments = Vec::new();
        for request in scripted.calls().iter() {
            arguments.push("api".to_owned());
            arguments.extend(request.arguments.iter().cloned());
            arguments.push(request.path.clone());
            if let Some(input) = &request.input {
                arguments.extend(["--input".to_owned(), "-".to_owned()]);
                assert_eq!(fs::read_to_string("gh-body.txt").unwrap(), *input);
            }
        }
        assert_eq!(
            fs::read_to_string("gh-arguments.txt")
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            arguments
        );
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    vlie_test_support::write_executable(
        scratch.path().join("gh"),
        r#"#!/bin/sh
printf '%s\n' "$@" >> gh-arguments.txt
[ "$1" = api ] && [ "$2" = --method ] || exit 2
case "$3" in
  GET) printf '[{"items":[1]},{"items":[2]}]' ;;
  PATCH) /bin/cat > gh-body.txt; printf '{"ok":true}' ;;
  DELETE) printf 'denied (HTTP 403)\n' >&2; exit 1 ;;
  *) exit 3 ;;
esac
"#,
    )
    .unwrap();
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "adapters::github_program_arguments_bodies_and_results_match_the_scripted_transport",
        ])
        .env(CHILD, "1")
        .env("PATH", scratch.path())
        .current_dir(scratch.path())
        .output()
        .unwrap();
    assert!(
        result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "{result:?}"
    );
}

#[test]
fn advisory_locks_and_scripted_guards_share_opening_and_lifetime_contracts() {
    use vlie_test_mocks::xtask_locks::ScriptedLocks;
    use vlie_xtask_core::locks::{LockAccess, LockError, LockMode, LockPort, LockState, OsLocks};

    fn exercise<L: LockPort>(locks: &L, path: &Path) {
        assert!(matches!(
            locks
                .acquire(path, LockAccess::Existing, LockMode::Try)
                .unwrap(),
            LockState::Missing
        ));
        let LockState::Held(first) = locks
            .acquire(path, LockAccess::Create, LockMode::Try)
            .unwrap()
        else {
            panic!("expected a held lock")
        };
        assert!(matches!(
            locks
                .acquire(path, LockAccess::Existing, LockMode::Try)
                .unwrap(),
            LockState::Busy
        ));
        assert!(
            matches!(locks.acquire(path, LockAccess::New, LockMode::Try), Err(LockError::Open(error)) if error.kind() == io::ErrorKind::AlreadyExists)
        );
        drop(first);
        let LockState::Held(second) = locks
            .acquire(path, LockAccess::Existing, LockMode::Wait)
            .unwrap()
        else {
            panic!("expected a held lock")
        };
        drop(second);
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("lease.lock");
    exercise(&OsLocks, &path);
    assert!(path.is_file());
    let scripted = ScriptedLocks::new([
        Ok(LockState::Missing),
        Ok(LockState::Held(1)),
        Ok(LockState::Busy),
        Err(LockError::Open(io::ErrorKind::AlreadyExists.into())),
        Ok(LockState::Held(2)),
    ]);
    exercise(&scripted, &path);
    assert_eq!(&*scripted.released(), [1, 2]);
}

#[test]
fn scripted_and_native_child_deadlines_return_completed_status_and_reap_timeouts() {
    use std::io::Read as _;
    use std::time::{Duration, Instant};
    use vlie_test_mocks::xtask_wait::{ScriptedWait, WaitEvent};
    use vlie_xtask_core::process::{wait, wait_until};

    const CHILD: &str = "VLIE_TEST_CHILD_DEADLINE";
    if let Ok(mode) = std::env::var(CHILD) {
        if mode == "blocked" {
            io::stdin().read_to_end(&mut Vec::new()).unwrap();
        }
        return;
    }
    let spawn = |mode: &str| {
        Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "adapters::scripted_and_native_child_deadlines_return_completed_status_and_reap_timeouts"])
        .env(CHILD, mode).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
    };
    let mut completed = spawn("complete");
    let status = completed.wait().unwrap();
    assert!(status.success());
    let mut scripted = ScriptedWait::new([Ok(Some(status))], []);
    assert_eq!(
        wait_until(&mut completed, Instant::now()).unwrap(),
        wait(&mut scripted).unwrap()
    );
    assert_eq!(scripted.events(), [WaitEvent::Poll]);
    let mut running = spawn("blocked");
    let mut scripted = ScriptedWait::<i32>::new([Ok(None)], [Some(Duration::ZERO)]);
    assert_eq!(
        wait_until(&mut running, Instant::now())
            .unwrap_err()
            .to_string(),
        wait(&mut scripted).unwrap_err().to_string()
    );
    assert_eq!(scripted.events().last(), Some(&WaitEvent::Terminate));
    assert!(!running.try_wait().unwrap().unwrap().success());
}

#[test]
fn github_pipe_drains_output_while_writing_the_request() {
    use std::io::{Read as _, Write as _};
    use vlie_xtask_core::github::pipe;

    const CHILD: &str = "VLIE_TEST_GH_PIPE_CHILD";
    let body = "p".repeat(256 * 1024);
    if std::env::var_os(CHILD).is_some() {
        io::stdout().write_all(&vec![b'x'; 256 * 1024]).unwrap();
        io::stdout().flush().unwrap();
        io::stderr().write_all(&vec![b'y'; 256 * 1024]).unwrap();
        io::stderr().flush().unwrap();
        let mut received = String::new();
        io::stdin().read_to_string(&mut received).unwrap();
        assert_eq!(received, body);
        return;
    }
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "adapters::github_pipe_drains_output_while_writing_the_request",
        ])
        .env(CHILD, "1");
    let output = pipe(command, Some(&body)).unwrap();
    assert!(output.status.success());
    assert_eq!(
        output.stdout.iter().filter(|byte| **byte == b'x').count(),
        256 * 1024
    );
    assert_eq!(output.stderr, vec![b'y'; 256 * 1024]);
}
