// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `xtask license-headers` as a contributor and the pre-commit hook run it.

use std::path::Path;
use std::process::{Command, Output};

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git runs");
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// A repository with one staged source file that has no header.
fn repository() -> tempfile::TempDir {
    let repo = tempfile::tempdir().expect("a scratch directory");
    git(repo.path(), &["init", "-q"]);
    git(repo.path(), &["config", "core.fsmonitor", "false"]);
    std::fs::write(repo.path().join("lib.rs"), "fn example() {}\n").expect("a source file");
    git(repo.path(), &["add", "lib.rs"]);
    repo
}

fn license_headers(repo: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("license-headers")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("xtask runs")
}

fn source(repo: &Path) -> String {
    std::fs::read_to_string(repo.join("lib.rs")).expect("the source file")
}

#[test]
fn apply_and_staged_report_through_output_and_exit_status() {
    let repo = repository();
    let applied = license_headers(repo.path(), &["--apply"]);
    assert_eq!(applied.status.code(), Some(0), "{applied:?}");
    assert!(source(repo.path()).contains(" Vlie Development Team\n"));

    let staged = license_headers(repo.path(), &["--staged"]);
    assert_eq!(staged.status.code(), Some(1), "{staged:?}");
    let report = String::from_utf8(staged.stdout).unwrap();
    assert!(
        report.contains("lib.rs: missing SPDX-FileCopyrightText"),
        "{report}"
    );

    git(repo.path(), &["add", "lib.rs"]);
    let staged = license_headers(repo.path(), &["--staged"]);
    assert_eq!(staged.status.code(), Some(0), "{staged:?}");
}

#[test]
fn a_copyright_notice_must_be_one_line_of_apply() {
    let repo = repository();
    let original = source(repo.path());
    let mut rejected: Vec<Vec<String>> = ["", "  \t", "2026 A\n", "2026 A\r"]
        .iter()
        .map(|notice| vec!["--apply".into(), "--copyright".into(), (*notice).into()])
        .collect();
    for separator in [
        '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ] {
        rejected.push(vec![
            "--apply".into(),
            "--copyright".into(),
            format!("2026 A{separator}2026 B"),
        ]);
    }
    rejected.push(vec!["--copyright".into(), "2026 A".into()]);
    for args in rejected {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = license_headers(repo.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert_eq!(source(repo.path()), original, "{args:?}");
    }

    // A trailing separator ends the one line, and is trimmed away.
    let accepted = license_headers(repo.path(), &["--apply", "--copyright", " 2026 A\u{2028}"]);
    assert_eq!(accepted.status.code(), Some(0), "{accepted:?}");
    assert!(source(repo.path()).starts_with("// SPDX-FileCopyrightText: 2026 A\n"));
}
