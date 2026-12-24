// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `vlied` binary's own surface. The commands it runs are tested through
//! `vlie`, in the root package's `tests/it`. These tests also make Cargo and
//! nextest build the binary that suite runs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn vlied_path() -> PathBuf {
    std::env::var_os("NEXTEST_BIN_EXE_vlied")
        .or_else(|| std::env::var_os("CARGO_BIN_EXE_vlied"))
        .map_or_else(|| env!("CARGO_BIN_EXE_vlied").into(), PathBuf::from)
}

fn vlied(args: &[&str]) -> Output {
    Command::new(vlied_path())
        .args(args)
        .output()
        .expect("vlied runs")
}

/// The line `vlied --build-id` prints, with nothing on stderr.
fn build_id() -> String {
    let output = vlied(&["--build-id"]);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).expect("a UTF-8 line");
    let line = stdout.strip_suffix('\n').expect("one line");
    assert!(!line.contains('\n'), "{stdout}");
    line.to_owned()
}

/// The commit of the checkout under test.
fn commit() -> String {
    if let Ok(commit) = std::env::var("VLIE_BUILD_COMMIT") {
        return commit;
    }
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .output()
        .expect("git runs");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("a UTF-8 commit")
        .trim()
        .to_owned()
}

#[test]
fn build_id_names_the_version_commit_profile_and_store_format() {
    let path = vlied_path();
    let profile = path.parent().and_then(Path::file_name).unwrap();

    let actual = build_id();
    assert_eq!(actual, vlie::BUILD_ID);
    assert_eq!(
        actual,
        format!(
            "{}+{}.{}.store{}",
            env!("CARGO_PKG_VERSION"),
            commit(),
            profile.to_string_lossy(),
            vlie_store::STORE_FORMAT_VERSION
        )
    );
}

#[test]
fn only_the_two_invocation_forms_run() {
    for args in [
        &[][..],
        &["check"],
        &["--build-id", "check"],
        &["--oneshot"],
        &["--oneshot", "--verbose"],
        &["--oneshot", "--client-build-id=x"],
    ] {
        let output = vlied(args);

        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            "usage: vlied --oneshot <command> ... | vlied --build-id\n",
            "{args:?}"
        );
    }
}

/// REQ-0768: the engine that runs checks the client's build itself.
#[test]
fn a_client_of_another_build_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join(".vlie.toml");
    let init = |client: &str| {
        Command::new(vlied_path())
            .args(["--oneshot", &format!("--client-build-id={client}"), "init"])
            .current_dir(dir.path())
            .output()
            .expect("vlied runs")
    };

    let output = init("0.0.0+other.debug.store1");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("vlie: broken installation: the engine at "),
        "{stderr}"
    );
    assert!(
        stderr.contains("vlie is build 0.0.0+other.debug.store1"),
        "{stderr}"
    );
    assert!(!config.exists(), "the command ran");

    let output = init(&build_id());
    assert!(output.status.success(), "{output:?}");
    assert!(config.exists());
}

#[test]
fn oneshot_reports_usage_errors_as_vlie() {
    let output = vlied(&["--oneshot", "check", "--bogus"]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("usage: vlie check"), "{stderr}");
}
