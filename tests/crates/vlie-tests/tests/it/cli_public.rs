// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use clap::{CommandFactory, Parser};
use vlie::cli::*;
use vlie::terminal::TerminalState;
use vlie::usage::UsageError;

/// Construct Clap's complete tree on a sufficiently large test thread.
fn on_parser_stack<T: Send>(work: impl FnOnce() -> T + Send) -> std::thread::Result<T> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(4 * 1024 * 1024)
            .spawn_scoped(scope, work)
            .expect("CLI test thread")
            .join()
    })
}

#[test]
fn release_notice_skips_machine_output_and_offline_commands() {
    for args in [
        vec!["vlie", "check", "--format", "json"],
        vec!["vlie", "check", "--dump-cst", "--file", "A.java"],
        vec!["vlie", "version", "--json"],
        vec!["vlie", "mcp"],
        vec!["vlie", "lsp"],
        vec!["vlie", "sync", "--offline"],
        vec!["vlie", "check", "--log-format", "json"],
        vec!["vlie", "check", "--quiet"],
    ] {
        let cli = Cli::try_parse_from(args).unwrap();
        assert!(release_notice_root(&cli).is_none());
    }
    let cli = Cli::try_parse_from(["vlie", "doctor"]).unwrap();
    assert!(release_notice_root(&cli).is_none());
}

#[test]
fn sync_settings_flags_reject_invalid_values_and_if_stale_conflicts() {
    for (flag, value) in [
        ("--maven-profile", "a,b"),
        ("--maven-property", "bad name=value"),
        ("--gradle-property", "bad name=value"),
        ("--gradle-init-script", "../escape.gradle"),
        ("--bazel-target", "//services/*"),
        ("--bazel-target", "//services:"),
        ("--bazel-target", "--keep_going"),
    ] {
        let err = Cli::try_parse_from(["vlie", "sync", "--trust", flag, value])
            .err()
            .expect("invalid flag value must be rejected");
        if flag == "--bazel-target" {
            assert!(
                err.to_string().contains(value),
                "error must name invalid pattern {value:?}: {err}"
            );
        }
    }
    for (flag, value) in [
        ("--maven-profile", "extra"),
        ("--maven-property", "feature=enabled"),
        ("--gradle-property", "feature=enabled"),
        ("--gradle-init-script", "setup.gradle"),
        ("--bazel-target", "//services/..."),
        ("--bazel-target", "-//services/legacy/..."),
        ("--timeout-secs", "5"),
    ] {
        assert!(Cli::try_parse_from(["vlie", "sync", flag, value]).is_ok());
        assert!(Cli::try_parse_from(["vlie", "sync", "--if-stale", flag, value]).is_err());
    }
    let parsed = Cli::try_parse_from([
        "vlie",
        "sync",
        "--bazel-target",
        "//services/...",
        "--bazel-target",
        "-//services/legacy/...",
    ])
    .expect("repeatable positive and negative Bazel target patterns parse");
    assert!(matches!(
        parsed.command,
        Some(Commands::Sync { ref bazel_target, .. })
            if bazel_target == &["//services/...", "-//services/legacy/..."]
    ));
    let mut cmd = Cli::command();
    let sync_help = cmd
        .find_subcommand_mut("sync")
        .expect("sync subcommand")
        .render_long_help()
        .to_string();
    assert!(sync_help.contains("--bazel-target"), "{sync_help}");
    assert!(sync_help.contains("//services/..."), "{sync_help}");
    for flag in ["--offline", "--online", "--build"] {
        assert!(Cli::try_parse_from(["vlie", "sync", "--if-stale", flag]).is_err());
    }
    let build = Cli::try_parse_from(["vlie", "sync", "--build"]).expect("sync --build parses");
    assert!(matches!(
        build.command,
        Some(Commands::Sync { build: true, .. })
    ));
}

/// REQ-0735: a `--stdin` check at a terminal is refused, not waited on.
#[test]
fn a_stdin_check_at_a_terminal_is_a_usage_error() {
    let args = ["vlie", "check", "--stdin", "--language", "java"];
    let cli = Cli::try_parse_from(args).expect("the flags parse");
    assert!(terminal_input_error(&args, &cli, true).unwrap().is_some());
    assert!(terminal_input_error(&args, &cli, false).unwrap().is_none());
    let args = ["vlie", "check"];
    let cli = Cli::try_parse_from(args).expect("the flags parse");
    assert!(terminal_input_error(&args, &cli, true).unwrap().is_none());
}

#[test]
fn overlay_stdin_terminal_and_duplicate_input_are_usage_errors() {
    let args = ["vlie", "check", "--overlay", "A.java=-"];
    let cli = Cli::try_parse_from(args).unwrap();
    assert!(terminal_input_error(&args, &cli, true).unwrap().is_some());
    assert!(terminal_input_error(&args, &cli, false).unwrap().is_none());
    let args = [
        "vlie",
        "check",
        "--overlay",
        "A.java=-",
        "--overlay",
        "B.kt=-",
    ];
    let cli = Cli::try_parse_from(args).unwrap();
    assert!(terminal_input_error(&args, &cli, false).unwrap().is_some());
}

/// `-f` follows the log, and is still `--format` elsewhere.
#[test]
fn the_log_takes_f_for_follow() {
    let cli = Cli::try_parse_from(["vlie", "daemon", "logs", "-f", "--lines", "3"])
        .expect("the flags parse");
    assert!(matches!(
        cli.command,
        Some(Commands::Daemon {
            command: DaemonCommand::Logs {
                follow: true,
                lines: Some(3),
                ..
            }
        })
    ));
    let cli = Cli::try_parse_from(["vlie", "daemon", "status", "-f", "json"])
        .expect("the format parses");
    assert!(cli.format == OutputFormat::Json);
}

#[test]
fn every_visible_subcommand_and_option_has_help_text() {
    fn check(command: &clap::Command, path: &str) {
        for arg in command.get_arguments() {
            if arg.is_hide_set() || arg.get_id() == "help" || arg.get_id() == "version" {
                continue;
            }
            assert!(
                arg.get_help().is_some() || arg.get_long_help().is_some(),
                "{path}: argument `{}` has no help text",
                arg.get_id()
            );
        }
        for sub in command.get_subcommands() {
            if sub.is_hide_set() || sub.get_name() == "help" {
                continue;
            }
            let next = format!("{path} {}", sub.get_name());
            assert!(
                sub.get_about().is_some() || sub.get_long_about().is_some(),
                "{next}: subcommand has no about text"
            );
            check(sub, &next);
        }
    }
    on_parser_stack(|| {
        let root = Cli::command();
        check(&root, "vlie");
    })
    .unwrap();
}

#[test]
fn base_flag_is_rejected_on_navigation_and_rename_but_accepted_on_scripts() {
    let terminal = TerminalState::new(false, None);
    for argv in [
        &["vlie", "def", "Foo", "--base", "HEAD"][..],
        &["vlie", "rename", "Foo", "Bar", "--base", "HEAD"][..],
    ] {
        let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
        assert_eq!(parse(&args, terminal).err(), Some(2), "{argv:?}");
    }
    for argv in [
        &["vlie", "run", "script.star", "--base", "HEAD"][..],
        &["vlie", "eval", "1", "--base", "HEAD"][..],
    ] {
        let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
        assert!(parse(&args, terminal).is_ok(), "{argv:?}");
    }
}

#[test]
fn validate_enforces_global_conflicts_and_command_format_limits() {
    for argv in [
        vec![
            "vlie",
            "--no-daemon",
            "--daemon-addr",
            "tcp://127.0.0.1:9",
            "check",
        ],
        vec!["vlie", "--no-daemon", "--path-map", "/a:/b", "check"],
        vec!["vlie", "--format", "sarif", "doctor"],
        vec!["vlie", "--format", "sarif", "daemon", "status"],
        vec!["vlie", "daemon", "logs", "--format", "sarif"],
        vec!["vlie", "--format", "json", "agent", "detect"],
    ] {
        let _ = Cli::try_parse_from(&argv).expect("flags parse before validate");
        let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
        assert_eq!(
            parse(&args, TerminalState::new(false, None)).err(),
            Some(2),
            "{argv:?}"
        );
    }
}

#[test]
fn every_long_option_has_consistent_shape_across_commands() {
    use std::collections::BTreeMap;

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Shape {
        takes_values: bool,
        possible_values: Vec<String>,
    }

    // Deliberate cross-command option differences, each with its reason:
    // - `diff`: boolean flag in `vlie fmt` (print diff to stdout) vs
    //   `--diff <FILE>` in `vlie run` (write transform preview to a file).
    // - `fix`: boolean flag in `vlie check` (apply safe fixes to fixpoint)
    //   vs `--fix <ID>` in `vlie fix` (select one fix by stable identifier).
    // - `scope`: `workspace | deps | source-root` in `vlie symbols` vs
    //   `user | project` in `vlie agent {setup,update,status,uninstall}`.
    // - `language`: `java | kotlin` ValueEnum in `vlie check` vs free-form
    //   language string validated at runtime in `vlie fmt`.
    const DOCUMENTED_EXCEPTIONS: &[&str] = &["diff", "fix", "scope", "language"];

    fn collect(
        command: &clap::Command,
        path: &str,
        seen: &mut BTreeMap<String, Vec<(String, Shape)>>,
    ) {
        for arg in command.get_arguments() {
            if arg.is_hide_set()
                || arg.get_id() == "help"
                || arg.get_id() == "version"
                || (arg.is_global_set() && path != "vlie")
            {
                continue;
            }
            let Some(long) = arg.get_long() else {
                continue;
            };
            let possible_values = arg
                .get_possible_values()
                .into_iter()
                .filter(|v| !v.is_hide_set())
                .map(|v| v.get_name().to_owned())
                .collect();
            let shape = Shape {
                takes_values: arg.get_action().takes_values(),
                possible_values,
            };
            seen.entry(long.to_owned())
                .or_default()
                .push((path.to_owned(), shape));
        }
        for sub in command.get_subcommands() {
            if sub.is_hide_set() || sub.get_name() == "help" {
                continue;
            }
            let next = format!("{path} {}", sub.get_name());
            collect(sub, &next, seen);
        }
    }

    on_parser_stack(|| {
        let root = Cli::command();
        let mut seen = BTreeMap::new();
        collect(&root, "vlie", &mut seen);

        let mut differing = Vec::new();
        for (option, entries) in &seen {
            let first = &entries[0].1;
            if entries.iter().any(|(_, shape)| shape != first) {
                differing.push(option.as_str());
                assert!(
                    DOCUMENTED_EXCEPTIONS.contains(&option.as_str()),
                    "long option `--{option}` has inconsistent shapes across commands: {entries:?}"
                );
            }
        }
        for expected in DOCUMENTED_EXCEPTIONS {
            assert!(
                differing.contains(expected),
                "stale exception `{expected}` in DOCUMENTED_EXCEPTIONS; shapes now match"
            );
        }
    })
    .unwrap();
}

#[test]
fn help_and_usage_do_not_depend_on_terminal_width() {
    on_parser_stack(|| {
        let mut root = Cli::command();
        let top_help = root.render_help().to_string();
        assert!(
            top_help.len() <= 1200,
            "vlie --help must stay <= 1200 chars (got {})",
            top_help.len()
        );
        for line in top_help.lines() {
            assert!(
                line.chars().count() <= 80,
                "top-level help line exceeds 80 columns: {line:?}"
            );
        }

        // `clap` is built without `wrap_help` (SPC-0750), so help text is
        // deterministic and leaves wrapping to the terminal emulator.
        for sub in ["check", "sync", "init"] {
            let narrow = Cli::command()
                .term_width(40)
                .find_subcommand_mut(sub)
                .expect("subcommand")
                .render_help()
                .to_string();
            let wide = Cli::command()
                .term_width(120)
                .find_subcommand_mut(sub)
                .expect("subcommand")
                .render_help()
                .to_string();
            assert_eq!(narrow, wide, "help for `{sub}` must not hard-wrap by width");
        }
        let init_help = Cli::command()
            .find_subcommand_mut("init")
            .expect("init subcommand")
            .render_help()
            .to_string();
        assert!(init_help.contains("bazel"), "{init_help}");

        let long_message = "x".repeat(120);
        let args = vec!["vlie".to_owned(), "check".to_owned()];
        let rendered = UsageError::new(&Cli::command(), &args, long_message.clone());
        assert_eq!(rendered.message, long_message);
        assert!(!rendered.usage.contains('\n'), "{}", rendered.usage);
    })
    .unwrap();
}
