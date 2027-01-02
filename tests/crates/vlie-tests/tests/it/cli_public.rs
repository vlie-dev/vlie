// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use clap::{CommandFactory, Parser};
use proptest::prelude::*;
use std::ffi::OsString;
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
    let cli =
        Cli::try_parse_from(["vlie", "daemon", "status", "-f", "json"]).expect("the format parses");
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
        &["vlie", "type-def", "Foo", "--base", "HEAD"][..],
        &["vlie", "impls", "Foo", "--base", "HEAD"][..],
        &["vlie", "refs", "Foo", "--base", "HEAD"][..],
        &["vlie", "hierarchy", "Foo", "--type", "--base", "HEAD"][..],
        &["vlie", "symbols", "Foo", "--base", "HEAD"][..],
        &["vlie", "outline", "A.java", "--base", "HEAD"][..],
        &["vlie", "hover", "A.java:1:1", "--base", "HEAD"][..],
        &["vlie", "type-at", "A.java:1:1", "--base", "HEAD"][..],
        &["vlie", "rename", "Foo", "Bar", "--base", "HEAD"][..],
    ] {
        let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
        assert!(parse(&args[..args.len() - 2], terminal).is_ok(), "{argv:?}");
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

/// Parse and validate a complete invocation through the production entry point.
fn parse_invocation(args: &[&str]) -> Result<Invocation, i32> {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    parse(&args, TerminalState::new(false, None))
}

/// The exact value parser registered on one public CLI argument. A one-value
/// command lets generated strings reach that parser, including leading hyphens.
fn parsed_value<T: Clone + Send + Sync + 'static>(
    command: &clap::Command,
    subcommand: &str,
    flag: &str,
    input: &str,
) -> Result<T, clap::Error> {
    let parser = command
        .find_subcommand(subcommand)
        .unwrap()
        .get_arguments()
        .find(|arg| arg.get_long() == Some(flag))
        .unwrap()
        .get_value_parser()
        .clone();
    let matches = clap::Command::new("value")
        .arg(
            clap::Arg::new("value")
                .long("value")
                .required(true)
                .value_parser(parser),
        )
        .try_get_matches_from(["value", &format!("--value={input}")])?;
    Ok(matches.get_one::<T>("value").unwrap().clone())
}

/// SPC-0750, REQ-0731: `--quiet` and `--verbose` conflict even when split
/// across a subcommand boundary in either order.
#[test]
fn quiet_and_verbose_conflict_across_subcommand_boundaries() {
    const CHILD: &str = "VLIE_TEST_QUIET_CONFLICT";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cli_public::quiet_and_verbose_conflict_across_subcommand_boundaries",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert_eq!(
            stderr
                .lines()
                .filter(
                    |line| *line == "vlie: the argument '--quiet' cannot be used with '--verbose'"
                )
                .count(),
            6,
            "{stderr}"
        );
        return;
    }
    on_parser_stack(|| {
        for subcmd in ["version", "check", "sync"] {
            for argv in [["vlie", "-q", subcmd, "-v"], ["vlie", "-v", subcmd, "-q"]] {
                Cli::try_parse_from(argv).expect("cross-level flags parse");
                assert_eq!(parse_invocation(&argv).err(), Some(2), "{argv:?}");
            }
        }
        for argv in [["vlie", "-q", "version"], ["vlie", "-v", "sync"]] {
            Cli::try_parse_from(argv).expect("single flag parses");
            assert!(parse_invocation(&argv).is_ok(), "{argv:?}");
        }
    })
    .unwrap();
}

#[test]
fn refactor_parses_kind_range_list_and_options() {
    on_parser_stack(|| {
        let args = [
            "vlie",
            "refactor",
            "extract-local-variable",
            "Foo.java:4:10-4:15",
            "--apply",
            "--option",
            "name=sum",
            "--option",
            "declare_final=false",
        ];
        let cli = Cli::try_parse_from(args).expect("refactor parses");
        assert!(parse_invocation(&args).is_ok());
        assert!(matches!(
            cli.command,
            Some(Commands::Refactor {
                list: false,
                apply: true,
                ref options,
                ref first,
                ref second,
                ..
            }) if options.len() == 2
                && options[0] == ("name".to_owned(), "sum".to_owned())
                && first == "extract-local-variable"
                && second.as_deref() == Some("Foo.java:4:10-4:15")
        ));

        let args = ["vlie", "refactor", "--list", "Foo.java:4:10-4:15"];
        Cli::try_parse_from(args).expect("refactor --list parses");
        assert!(parse_invocation(&args).is_ok());

        let args = ["vlie", "refactor", "extract-local-variable"];
        Cli::try_parse_from(args).expect("clap accepts 1 positional before validate");
        assert_eq!(parse_invocation(&args).err(), Some(2));

        let args = [
            "vlie",
            "refactor",
            "--list",
            "extract-local-variable",
            "Foo.java:4:10",
        ];
        Cli::try_parse_from(args).expect("clap accepts 2 positionals before validate");
        assert_eq!(parse_invocation(&args).err(), Some(2));

        assert!(
            Cli::try_parse_from(["vlie", "refactor", "--list", "--apply", "Foo.java:4:10"])
                .is_err()
        );
        let dirty = Cli::try_parse_from([
            "vlie",
            "refactor",
            "extract-local-variable",
            "Foo.java:4:10",
            "--apply",
            "--allow-dirty",
        ])
        .expect("refactor --apply --allow-dirty parses");
        assert!(matches!(
            dirty.command,
            Some(Commands::Refactor {
                apply: true,
                allow_dirty: true,
                ..
            })
        ));
        for rejected in [
            ["extract-local-variable", "Foo.java:4:10"],
            ["--list", "Foo.java:4:10"],
        ] {
            let args = ["vlie", "refactor", "--allow-dirty"]
                .into_iter()
                .chain(rejected);
            assert!(Cli::try_parse_from(args).is_err(), "{rejected:?}");
        }
        assert!(
            Cli::try_parse_from([
                "vlie",
                "refactor",
                "extract-local-variable",
                "Foo.java:4:10",
                "--option",
                "missing-equals",
            ])
            .is_err()
        );
    })
    .unwrap();
}

#[test]
fn value_parsers_reject_malformed_inputs() {
    let command = on_parser_stack(Cli::command).unwrap();
    let build_system = |input| parsed_value::<BuildSystem>(&command, "sync", "build-system", input);
    assert_eq!(build_system("gradle").unwrap(), BuildSystem::Gradle);
    assert_eq!(build_system("maven").unwrap(), BuildSystem::Maven);
    assert_eq!(build_system("bazel").unwrap(), BuildSystem::Bazel);
    assert!(build_system("ant").is_err());

    let overlay = |input| {
        parsed_value::<(std::path::PathBuf, std::path::PathBuf)>(
            &command, "check", "overlay", input,
        )
    };
    assert!(overlay("A.java=in.java").is_ok());
    assert!(overlay("A.kt=-").is_ok());
    assert!(overlay("A.txt=in.txt").is_err());
    assert!(overlay("=in.java").is_err());
    assert!(overlay("A.java=").is_err());
    assert!(overlay("no-equals").is_err());

    let script_arg = |input| parsed_value::<(String, String)>(&command, "run", "arg", input);
    assert_eq!(script_arg("k=v").unwrap(), ("k".to_owned(), "v".to_owned()));
    assert_eq!(script_arg("k=").unwrap(), ("k".to_owned(), String::new()));
    assert!(script_arg("=v").is_err());
    assert!(script_arg("plain").is_err());

    let refactor_option =
        |input| parsed_value::<(String, String)>(&command, "refactor", "option", input);
    assert_eq!(
        refactor_option("k=v").unwrap(),
        ("k".to_owned(), "v".to_owned())
    );
    assert!(refactor_option("=v").is_err());
    assert!(refactor_option("plain").is_err());
}

proptest! {
    #[test]
    fn value_parsers_never_panic_and_enforce_syntax_invariants(input in ".*") {
        let command = on_parser_stack(Cli::command).unwrap();
        let bs = parsed_value::<BuildSystem>(&command, "sync", "build-system", &input);
        prop_assert_eq!(
            bs.is_ok(),
            matches!(input.as_str(), "gradle" | "maven" | "bazel")
        );

        let ov = parsed_value::<(std::path::PathBuf, std::path::PathBuf)>(&command, "check", "overlay", &input);
        if let Ok((path, file)) = &ov {
            prop_assert!(!path.as_os_str().is_empty());
            prop_assert!(!file.as_os_str().is_empty());
            prop_assert!(matches!(
                path.extension().and_then(std::ffi::OsStr::to_str),
                Some("java" | "kt")
            ));
        }

        let _ = parsed_value::<String>(&command, "sync", "maven-profile", &input);
        let _ = parsed_value::<(String, String)>(&command, "sync", "maven-property", &input);
        let _ = parsed_value::<std::path::PathBuf>(&command, "sync", "gradle-init-script", &input);
        let _ = parsed_value::<String>(&command, "sync", "bazel-target", &input);

        let sa = parsed_value::<(String, String)>(&command, "run", "arg", &input);
        let ro = parsed_value::<(String, String)>(&command, "refactor", "option", &input);
        let expected_kv = input
            .split_once('=')
            .filter(|(k, _)| !k.is_empty())
            .map(|(k, v)| (k.to_owned(), v.to_owned()));
        prop_assert_eq!(sa.as_ref().ok(), expected_kv.as_ref());
        prop_assert_eq!(ro.as_ref().ok(), expected_kv.as_ref());
    }
}
