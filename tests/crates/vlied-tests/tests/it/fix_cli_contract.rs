// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::PathBuf;
use vlied::fix_cli::*;

fn base_args(project_dir: PathBuf) -> FixCliArgs {
    FixCliArgs {
        target: Some("A.java".into()),
        fix: Some("fix.id".into()),
        apply: false,
        allow_dirty: false,
        restore: None,
        discard: None,
        project_dir,
        config: None,
        quiet: true,
        inject_stop: false,
    }
}

#[test]
fn run_returns_exit_2_for_usage_and_non_directory_errors() {
    let _cache = crate::engine_test_cache();
    let dir = tempfile::tempdir().unwrap();
    let argv = [OsString::from("vlie"), OsString::from("fix")];

    // Missing target.
    let mut args = base_args(dir.path().to_path_buf());
    args.target = None;
    assert_eq!(run(&argv, args), 2);

    // Missing --fix.
    let mut args = base_args(dir.path().to_path_buf());
    args.fix = None;
    assert_eq!(run(&argv, args), 2);

    // Malformed target (1-indexed line cannot be zero).
    let mut args = base_args(dir.path().to_path_buf());
    args.target = Some("A.java:0:1".into());
    assert_eq!(run(&argv, args), 2);

    // Non-directory project_dir.
    let missing = dir.path().join("no-such-dir");
    let args = base_args(missing);
    assert_eq!(run(&argv, args), 2);
}
