// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
#[cfg(unix)]
use std::fs;
use std::path::{Path, PathBuf};
use vlie_core::ProcessOutput;
use vlie_sync_bazel::BazelInfo;
use vlie_sync_bazel::incremental::{ImpactQuery, Snapshot, scope_expression};
use vlie_sync_core::{SyncError, SyncOptions};
use vlie_test_mocks::MockProcessRunner;

#[test]
fn incremental_bazel_scope_expression_and_external_paths() {
    assert_eq!(
        scope_expression(&["//app/...", "-//app/test/...", "lib:lib"]).as_deref(),
        Some("((\"//app/...\" except \"//app/test/...\") union \"//lib:lib\")")
    );
    assert_eq!(scope_expression(&[":root"]).as_deref(), Some("\"//:root\""));
    assert!(scope_expression(&["@external//pkg:lib"]).is_none());
    assert!(scope_expression(&["-//app/..."]).is_none());
    let options = SyncOptions::new(PathBuf::from("workspace"));
    let info = BazelInfo {
        execution_root: PathBuf::from("exec"),
        major_version: Some(8),
    };
    for path in [
        "C:/outside/BUILD",
        "/outside/defs.bzl",
        "lib/with space/BUILD",
        "lib/\"defs.bzl",
    ] {
        let old = Snapshot::new(
            Path::new("workspace"),
            &options,
            &info,
            &BTreeMap::from([(path.to_owned(), "old".to_owned())]),
        );
        let new = Snapshot::new(
            Path::new("workspace"),
            &options,
            &info,
            &BTreeMap::from([(path.to_owned(), "new".to_owned())]),
        );
        assert!(new.changed_files(&old).is_none(), "{path}");
    }
}

#[cfg(unix)]
#[test]
fn impact_query_retains_long_expression_file_until_command_exits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let bazel = root.join("bazel");
    let expression = format!("set({})", "//app:app ".repeat(1700));
    fs::write(root.join("expected"), &expression).unwrap();
    vlie_test_support::write_executable(
        &bazel,
        r#"#!/bin/sh
set -eu
test "$1" = query
case "$2" in
  --query_file=*)
    query_file=${2#--query_file=}
    cmp "$query_file" expected
    printf '%s' "$query_file" > query-path
    ;;
  //app:app) ;;
  *) exit 1 ;;
esac
printf '//app:app\n'
"#,
    )
    .unwrap();
    let options = SyncOptions::new(root.to_path_buf())
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    let runner = vlie_sync_core::tool::TimedProcessRunner::new(&options);
    let query = ImpactQuery::new(&bazel, root, &options, &runner);
    let expected = vec!["//app:app".to_owned()];
    assert_eq!(query.run("//app:app").unwrap().as_ref(), Some(&expected));
    assert!(!root.join("query-path").exists());
    assert_eq!(query.run(&expression).unwrap().as_ref(), Some(&expected));
    let query_file = PathBuf::from(fs::read_to_string(root.join("query-path")).unwrap());
    assert!(!query_file.exists());
}

#[test]
fn snapshot_only_accepts_changed_existing_builds_and_macros() {
    let root = Path::new("workspace");
    let options = SyncOptions::new(root.to_path_buf());
    let info = BazelInfo {
        execution_root: PathBuf::from("exec"),
        major_version: Some(8),
    };
    let snapshot = |entries: &[(&str, &str)]| {
        let hashes = entries
            .iter()
            .map(|(path, hash)| (path.to_string(), hash.to_string()))
            .collect();
        Snapshot::new(root, &options, &info, &hashes)
    };
    let old = snapshot(&[("a/BUILD", "1"), ("b/BUILD.bazel", "2"), ("defs.bzl", "3")]);
    let changed = snapshot(&[
        ("a/BUILD", "4"),
        ("b/BUILD.bazel", "5"),
        ("defs.bzl", "3"),
        ("new.bzl", "6"),
    ]);
    assert_eq!(
        changed.changed_files(&old),
        Some(vec!["a/BUILD", "b/BUILD.bazel", "new.bzl"])
    );
    assert_eq!(old.changed_files(&old), None);
    let removed = snapshot(&[("a/BUILD", "1"), ("b/BUILD.bazel", "2")]);
    assert_eq!(removed.changed_files(&old), None);
    for path in ["new/BUILD", "new/BUILD.bazel", "MODULE.bazel", ".bazelrc"] {
        let added = snapshot(&[
            ("a/BUILD", "1"),
            ("b/BUILD.bazel", "2"),
            ("defs.bzl", "3"),
            (path, "4"),
        ]);
        assert_eq!(added.changed_files(&old), None, "{path}");
    }
}

#[test]
fn impact_query_requests_offline_scope_and_normalizes_output() {
    let root = Path::new("workspace");
    let bazel = Path::new("bazel");
    let options = SyncOptions::new(root.to_path_buf()).offline();
    let runner = MockProcessRunner::new();
    runner.script_ok(
        bazel,
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: b" //b:lib \r\n\n//a:lib\n//b:lib\n".to_vec(),
            stderr: Vec::new(),
        },
    );
    let query = ImpactQuery::new(bazel, root, &options, &runner);
    assert_eq!(
        query.run("//...").unwrap(),
        Some(vec!["//a:lib".into(), "//b:lib".into()])
    );
    let requests = runner.recorded_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].program, bazel);
    assert_eq!(requests[0].current_dir.as_deref(), Some(root));
    assert_eq!(
        requests[0].args,
        [
            "query",
            "//...",
            "--output=label",
            "--universe_scope=//...",
            "--order_output=no",
            "--nofetch"
        ]
        .map(std::ffi::OsString::from)
    );
}

#[test]
fn impact_query_distinguishes_fallback_from_terminal_sync_errors() {
    let root = Path::new("workspace");
    let bazel = Path::new("bazel");
    let options = SyncOptions::new(root.to_path_buf());
    let runner = MockProcessRunner::new();
    let query = ImpactQuery::new(bazel, root, &options, &runner);
    let output = |success, stdout: Vec<u8>, stderr: Vec<u8>| ProcessOutput {
        success,
        code: Some(if success { 0 } else { 1 }),
        stdout,
        stderr,
    };
    runner.script_ok(bazel, output(false, b"//:partial".to_vec(), Vec::new()));
    assert_eq!(query.run("//...").unwrap(), None);
    runner.script_ok(bazel, output(true, vec![0xff], Vec::new()));
    assert_eq!(query.run("//...").unwrap(), None);
    runner.script_err(bazel, std::io::ErrorKind::NotFound, "missing launcher");
    assert_eq!(query.run("//...").unwrap(), None);
    runner.script_ok(bazel, output(true, Vec::new(), Vec::new()));
    assert_eq!(query.run("//...").unwrap(), Some(Vec::new()));
    runner.script_ok(
        bazel,
        output(
            false,
            Vec::new(),
            b"Unable to locate a Java Runtime".to_vec(),
        ),
    );
    assert!(matches!(query.run("//..."), Err(SyncError::NoJvm)));
    runner.script_err(bazel, std::io::ErrorKind::TimedOut, "timeout");
    assert!(matches!(
        query.run("//..."),
        Err(SyncError::Timeout {
            tool: vlie_sync_core::BuildTool::Bazel,
            ..
        })
    ));
    runner.script_err(bazel, std::io::ErrorKind::Interrupted, "cancelled");
    assert!(matches!(query.run("//..."), Err(SyncError::Cancelled)));
}
