// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The startup log is filtered consistently for each command (REQ-8874).

#[test]
fn every_command_uses_the_environment_and_verbose_filter() {
    let root = tempfile::tempdir().unwrap();
    let cases: &[&[&str]] = &[
        &["check", "--no-sync"],
        &["sync"],
        &["bench", "query", ".", "symbols"],
        &["fmt", "--stdin", "--language", "java"],
        &["lsp"],
        &["lsp", "--settings-schema"],
        &["version"],
    ];
    for args in cases {
        let run = |filter: Option<&str>, rust_log: &str, verbose: bool| {
            let mut command = crate::vlie_command();
            command
                .current_dir(root.path())
                .env("XDG_CONFIG_HOME", root.path().join("config"))
                .args(*args)
                .env_remove("VLIE_LOG")
                .env("RUST_LOG", rust_log)
                .env_remove("VLIE_STACK_SIZE")
                .env_remove("VLIE_PHASES");
            if let Some(filter) = filter {
                command.env("VLIE_LOG", filter);
            }
            if verbose {
                command.arg("-v");
            }
            command.output().unwrap()
        };
        for (filter, rust_log, verbose, info, invalid) in [
            (Some("warn"), "info", false, false, false),
            (Some("info"), "off", false, true, false),
            (None, "info", false, true, false),
            (Some("["), "info", false, false, true),
            (Some("["), "off", true, true, true),
            (Some("warn"), "off", true, true, false),
            (Some("warn,vlied=off,vlie=off"), "info", true, false, false),
        ] {
            let output = run(filter, rust_log, verbose);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let startup = stderr
                .lines()
                .find(|line| line.contains("INFO") && line.ends_with("running command"));
            assert_eq!(startup.is_some(), info, "{args:?}: {stderr}");
            if args[0] == "lsp"
                && let Some(line) = startup
            {
                assert!(line.contains("INFO vlied:"), "{line}");
                let timestamp = line.split_whitespace().next().unwrap();
                assert!(
                    timestamp.contains('T') && timestamp.ends_with('Z'),
                    "{line}"
                );
            }
            assert_eq!(
                stderr.matches("Ignoring the log filter").count(),
                usize::from(invalid),
                "{args:?}: {stderr}"
            );
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(!stdout.contains("running command"), "{args:?}: {stdout}");
            assert!(
                !stdout.contains("Ignoring the log filter"),
                "{args:?}: {stdout}"
            );
            assert!(!stderr.contains('\u{1b}'), "{args:?}: {stderr}");
        }
    }
}

#[test]
fn invalid_stack_size_is_logged_once() {
    let output = crate::vlie_command()
        .args(["fmt", "--stdin", "--language", "java"])
        .env("VLIE_LOG", "off")
        .env("VLIE_STACK_SIZE", "invalid")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.matches("VLIE_STACK_SIZE=invalid").count(),
        1,
        "{stderr}"
    );
    assert!(stderr.contains("WARN"), "{stderr}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("VLIE_STACK_SIZE"));
}

/// Verbosity is local to a call, even when the daemon has a shared subscriber.
#[test]
fn verbose_calls_keep_the_daemon_filter_for_other_clients() {
    let home = crate::daemon::Home::new();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.java"), "class A {}\n").unwrap();
    let check = |verbose: bool| {
        let mut command = home.vlie();
        command
            .args(["check", "--no-sync", "--format", "json"])
            .arg(root.path())
            .env_remove("VLIE_PHASES");
        if verbose {
            command.arg("-v");
        }
        let output = command.output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert_eq!(stderr.contains("INFO running command"), verbose, "{stderr}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            assert!(
                serde_json::from_str::<serde_json::Value>(line).is_ok(),
                "{line}"
            );
        }
    };
    check(false);
    check(true);
    check(false);
    assert_eq!(
        home.log()
            .matches("this process runs a command call")
            .count(),
        2,
        "{}",
        home.log()
    );
    assert_eq!(home.answered(), 3, "{}", home.log());
}
