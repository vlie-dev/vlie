// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The operating system's adapter of the process port. Its child is this test
//! executable itself, so the tests need no other program.

use vlie_test_support as _;

use std::path::{Path, PathBuf};

use vlie_core::{OsProcessRunner, ProcessOutput, ProcessRequest, ProcessRunner, user_cache_dir};

/// Names the file, relative to its working directory, in which the child puts
/// its cache directory.
const ANSWER: &str = "VLIE_CORE_TEST_ANSWER";

/// Run `test` of this executable in `dir` with `envs`.
fn run(test: &str, dir: &Path, envs: &[(&str, &str)]) -> ProcessOutput {
    let request = ProcessRequest::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg(test)
        .arg("--nocapture")
        .current_dir(dir);
    let request = envs
        .iter()
        .fold(request, |request, &(key, value)| request.env(key, value));
    OsProcessRunner.output(&request).unwrap()
}

/// The child: a test that does nothing until the parent asks for an answer.
#[test]
fn the_child_writes_its_cache_directory() {
    if let Some(answer) = std::env::var_os(ANSWER) {
        std::fs::write(answer, user_cache_dir().as_os_str().as_encoded_bytes()).unwrap();
    }
}

/// The child: a test that fails when the parent asks it to.
#[test]
fn the_child_fails_on_request() {
    assert!(std::env::var_os("VLIE_CORE_TEST_FAILURE").is_none());
}

fn cache_directory_with(envs: &[(&str, &str)]) -> PathBuf {
    let dir = tempfile::tempdir().unwrap();
    let mut all = vec![(ANSWER, "answer")];
    all.extend(envs);
    let output = run("the_child_writes_its_cache_directory", dir.path(), &all);
    assert!(output.success, "{output:?}");
    assert_eq!(output.code, Some(0));
    vlie_core::path_from_bytes(&std::fs::read(dir.path().join("answer")).unwrap())
}

/// The child finds its answer's file in the given directory and its cache in
/// the given variable.
#[test]
fn a_child_gets_the_directory_and_the_environment_of_its_request() {
    let cache = std::env::temp_dir().join("requested");
    assert_eq!(
        cache_directory_with(&[("XDG_CACHE_HOME", cache.to_str().unwrap())]),
        cache.join("vlie")
    );
}

/// A process without a home directory caches in the temporary directory, and
/// never in the directory it runs in.
#[test]
fn a_process_without_a_home_caches_in_the_temporary_directory() {
    assert_eq!(
        cache_directory_with(&[
            ("XDG_CACHE_HOME", ""),
            ("HOME", ""),
            ("LOCALAPPDATA", ""),
            ("USERPROFILE", "relative"),
        ]),
        std::env::temp_dir().join("vlie")
    );
}

#[test]
fn a_failing_child_gives_its_code_and_what_it_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(
        "the_child_fails_on_request",
        dir.path(),
        &[("VLIE_CORE_TEST_FAILURE", "1")],
    );
    assert!(!output.success);
    // The exit code of the test harness when a test fails.
    assert_eq!(output.code, Some(101));
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    assert!(text(&output.stdout).contains("1 failed"), "{output:?}");
    assert!(text(&output.stderr).contains("panicked at"), "{output:?}");
}

#[test]
fn a_program_that_is_not_there_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let error = OsProcessRunner
        .output(&ProcessRequest::new(dir.path().join("absent")))
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

/// A request keeps its parts in the order they were given.
#[test]
fn a_request_holds_what_its_builder_was_given() {
    let request = ProcessRequest::new("tool")
        .arg("-b")
        .arg("-a")
        .env("B", "1")
        .env("A", "2")
        .env("REMOVED", "4")
        .env_remove("REMOVED")
        .env_remove("RESTORED")
        .env("RESTORED", "3")
        .current_dir("/first")
        .current_dir("/last");
    assert_eq!(
        request,
        ProcessRequest {
            program: "tool".into(),
            args: vec!["-b".into(), "-a".into()],
            current_dir: Some("/last".into()),
            envs: vec![
                ("B".into(), "1".into()),
                ("A".into(), "2".into()),
                ("RESTORED".into(), "3".into()),
            ],
            removed_envs: vec!["REMOVED".into()],
        }
    );
    let command = request.command();
    assert!(
        command
            .get_envs()
            .any(|(key, value)| { key == "REMOVED" && value.is_none() })
    );
    assert!(
        command
            .get_envs()
            .any(|(key, value)| { key == "RESTORED" && value == Some(std::ffi::OsStr::new("3")) })
    );
    assert_eq!(
        ProcessRequest::new("tool"),
        ProcessRequest {
            program: "tool".into(),
            ..ProcessRequest::default()
        }
    );
}
