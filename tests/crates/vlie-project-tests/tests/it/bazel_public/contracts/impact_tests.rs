// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
#[cfg(unix)]
use std::fs;
use std::path::{Path, PathBuf};
use vlie_sync_bazel::BazelInfo;
#[cfg(unix)]
use vlie_sync_bazel::incremental::ImpactQuery;
use vlie_sync_bazel::incremental::{Snapshot, scope_expression};
use vlie_sync_core::SyncOptions;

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
    let query = ImpactQuery::new(&bazel, root, &options);
    let expected = vec!["//app:app".to_owned()];
    assert_eq!(query.run("//app:app").unwrap().as_ref(), Some(&expected));
    assert!(!root.join("query-path").exists());
    assert_eq!(query.run(&expression).unwrap().as_ref(), Some(&expected));
    let query_file = PathBuf::from(fs::read_to_string(root.join("query-path")).unwrap());
    assert!(!query_file.exists());
}
