// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The exit codes of every command but `vlie lsp` (`REQ-0729`) and the form
//! of a usage error (`REQ-0731`).

use std::process::Command;

fn run(args: &[&str]) -> (i32, String) {
    let output = Command::new(crate::vlie_bin())
        .args(args)
        .env("VLIE_STORE", "0")
        .output()
        .expect("vlie runs");
    (
        output.status.code().expect("vlie exits with a code"),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// A usage error prints `vlie: …` and a usage line, with no `error:` prefix,
/// and exits 2 in every command.
#[test]
fn a_usage_error_exits_2_in_every_command() {
    for args in [
        &["check", "--bogus"][..],
        &["sync", "--build-system", "ant"],
        &["fmt", "--bogus"],
        &["trust", "--bogus"],
        &["version", "--bogus"],
        &["bogus"],
        &["-q", "version", "-v"],
    ] {
        let (code, stderr) = run(args);
        assert_eq!(code, 2, "{args:?}: {stderr}");
        let mut lines = stderr.lines();
        let first = lines.next().unwrap_or_default();
        assert!(first.starts_with("vlie: "), "{args:?}: {stderr}");
        assert!(!stderr.contains("error:"), "{args:?}: {stderr}");
        assert!(
            lines.any(|line| line.starts_with("usage: vlie")),
            "{args:?}: {stderr}"
        );
    }
}

/// A panic on a spawned thread exits 2, never Rust's 101.
#[test]
fn a_panic_on_any_thread_exits_2() {
    let (code, stderr) = run(&["panic-probe"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("panic-probe"), "{stderr}");
}

#[test]
fn help_and_version_exit_0() {
    assert_eq!(run(&["--help"]).0, 0);
    assert_eq!(run(&["version"]).0, 0);
}
