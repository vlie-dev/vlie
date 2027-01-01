// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use clap::{Arg, ArgAction, CommandFactory, Parser, Subcommand};
use proptest::prelude::*;

use clap::Command;
use clap::error::ErrorKind;
use vlie::usage::UsageError;

#[derive(Parser)]
#[command(name = "vlie")]
struct Probe {
    #[arg(long, short = 'q', global = true)]
    quiet: bool,
    #[arg(long, global = true)]
    config: Option<String>,
    #[command(subcommand)]
    command: Option<Sub>,
}

#[derive(Subcommand)]
enum Sub {
    Sync {
        #[arg(long, value_parser = |v: &str| if v == "gradle" { Ok(v.to_owned()) } else { Err("expected 'gradle'") })]
        build_system: Option<String>,
    },
    Check {
        #[arg(long)]
        jobs: Option<usize>,
        #[arg(long, value_enum)]
        level: Option<Level>,
    },
    Bench {
        #[command(subcommand)]
        scenario: Scenario,
    },
}

#[derive(Clone, clap::ValueEnum)]
enum Level {
    Warn,
    Error,
}

#[derive(Subcommand)]
enum Scenario {
    Workspace,
}

fn render(args: &[&str]) -> UsageError {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let err = Probe::try_parse_from(&args).err().expect("a usage error");
    UsageError::from_clap(&Probe::command(), &args, &err)
}

fn assert_rendered(args: &[&str], message: &str, usage: &str) {
    let rendered = render(args);
    assert_eq!(rendered.message, message, "{args:?}");
    assert_eq!(rendered.usage, usage, "{args:?}");
}

#[test]
fn every_kind_vlie_can_hit_renders_whole() {
    assert_rendered(
        &["vlie", "--config", "check", "sync", "--bogus"],
        "unexpected argument '--bogus'",
        "usage: vlie sync [OPTIONS]",
    );
    assert_rendered(
        &["vlie", "check", "--bogus"],
        "unexpected argument '--bogus'",
        "usage: vlie check [OPTIONS]",
    );
    assert_rendered(
        &["vlie", "bogus"],
        "unrecognized subcommand 'bogus'",
        "usage: vlie [OPTIONS] [COMMAND]",
    );
    assert_rendered(
        &["vlie", "sync", "--build-system", "ant"],
        "invalid value 'ant' for '--build-system <BUILD_SYSTEM>': expected 'gradle'",
        "usage: vlie sync [OPTIONS]",
    );
    assert_rendered(
        &["vlie", "check", "--jobs", "abc"],
        "invalid value 'abc' for '--jobs <JOBS>': invalid digit found in string",
        "usage: vlie check [OPTIONS]",
    );
    assert_rendered(
        &["vlie", "check", "--level", "nope"],
        "invalid value 'nope' for '--level <LEVEL>': expected one of: warn, error",
        "usage: vlie check [OPTIONS]",
    );
    assert_rendered(
        &["vlie", "sync", "--build-system"],
        "a value is required for '--build-system <BUILD_SYSTEM>'",
        "usage: vlie sync [OPTIONS]",
    );
    assert_rendered(
        &["vlie", "bench"],
        "a subcommand is required",
        "usage: vlie bench [OPTIONS] <COMMAND>",
    );
}

#[test]
fn a_conflict_renders_from_its_context() {
    let command = Command::new("vlie")
        .arg(Arg::new("a").long("a").action(ArgAction::SetTrue))
        .arg(
            Arg::new("b")
                .long("b")
                .action(ArgAction::SetTrue)
                .conflicts_with("a"),
        );
    let args = vec!["vlie".to_owned(), "--a".to_owned(), "--b".to_owned()];
    let err = command.clone().try_get_matches_from(&args).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::ArgumentConflict);
    let rendered = UsageError::from_clap(&command, &args, &err);
    assert_eq!(rendered.message, "'--a' cannot be used with '--b'");
    assert_eq!(rendered.usage, "usage: vlie [OPTIONS]");
}

#[test]
fn vlie_own_check_gets_the_invoked_commands_usage() {
    let args: Vec<String> = ["vlie", "-q", "check", "-v"].map(str::to_owned).to_vec();
    let rendered =
        UsageError::new(&Probe::command(), &args, "--quiet conflicts with --verbose");
    assert_eq!(rendered.usage, "usage: vlie check [OPTIONS]");
    let args = ["vlie", "--config", "sync", "check"].map(str::to_owned);
    let rendered = UsageError::new(&Probe::command(), &args, "invalid option combination");
    assert_eq!(rendered.usage, "usage: vlie check [OPTIONS]");
}

#[test]
fn invoked_path_stops_at_double_dash_and_missing_required_renders() {
    let args: Vec<String> = ["vlie", "--", "check"].map(str::to_owned).to_vec();
    assert_eq!(
        UsageError::new(&Probe::command(), &args, "unexpected argument").usage,
        UsageError::new(
            &Probe::command(),
            &["vlie".to_owned()],
            "unexpected argument",
        ).usage,
    );

    let command = Command::new("vlie").arg(Arg::new("target").required(true));
    let args = vec!["vlie".to_owned()];
    let err = command.clone().try_get_matches_from(&args).unwrap_err();
    let rendered = UsageError::from_clap(&command, &args, &err);
    assert!(
        rendered.message.contains("required"),
        "{}",
        rendered.message
    );
    assert_eq!(rendered.usage, "usage: vlie <target>");
}

#[test]
fn value_count_no_equals_invalid_utf8_suggestions_and_fallback_render() {
    let pair_cmd = Command::new("vlie").arg(Arg::new("pair").long("pair").num_args(2));
    let args = vec![
        "vlie".to_owned(),
        "--pair".to_owned(),
        "only-one".to_owned(),
    ];
    let err = pair_cmd.clone().try_get_matches_from(&args).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::WrongNumberOfValues);
    let rendered = UsageError::from_clap(&pair_cmd, &args, &err);
    assert!(
        rendered
            .message
            .contains("the wrong number of values was given for"),
        "{}",
        rendered.message
    );

    let eq_cmd = Command::new("vlie").arg(Arg::new("opt").long("opt").require_equals(true));
    let args = vec!["vlie".to_owned(), "--opt".to_owned(), "val".to_owned()];
    let err = eq_cmd.clone().try_get_matches_from(&args).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::NoEquals);
    let rendered = UsageError::from_clap(&eq_cmd, &args, &err);
    assert!(
        rendered.message.contains("needs a value after '='"),
        "{}",
        rendered.message
    );

    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let raw_args = vec![
            OsString::from("vlie"),
            OsString::from("check"),
            OsString::from("--jobs"),
            OsString::from_vec(vec![0xff]),
        ];
        let err = Probe::command()
            .try_get_matches_from(&raw_args)
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidUtf8);
        let lossy: Vec<String> = raw_args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let rendered = UsageError::from_clap(&Probe::command(), &lossy, &err);
        assert_eq!(rendered.message, "an argument isn't valid UTF-8");
    }

    let fallback_err = clap::Error::raw(ErrorKind::Format, "");
    let rendered =
        UsageError::from_clap(&Probe::command(), &["vlie".to_owned()], &fallback_err);
    assert_eq!(rendered.message, "invalid command line");

    // Clap suggestions append ` (a similar one: '...')` when present.
    let sub_typo = render(&["vlie", "chekc"]);
    assert!(
        sub_typo.message.contains("(a similar one: 'check')"),
        "{}",
        sub_typo.message
    );
    let arg_typo = render(&["vlie", "check", "--job", "1"]);
    assert!(
        arg_typo.message.contains("(a similar one: '--jobs')"),
        "{}",
        arg_typo.message
    );
    let val_typo = render(&["vlie", "check", "--level", "war"]);
    assert!(
        val_typo.message.contains("(a similar one: 'warn')"),
        "{}",
        val_typo.message
    );
}

proptest! {
    #[test]
    fn usage_error_never_panics_and_keeps_usage_prefix(
        args in proptest::collection::vec("[a-zA-Z0-9_=.-]{0,16}", 0..6),
        msg in ".{0,64}",
    ) {
        let mut argv = vec!["vlie".to_owned()];
        argv.extend(args);
        let root = Probe::command();
        let own = UsageError::new(&root, &argv, msg.clone());
        prop_assert_eq!(&own.message, &msg);
        prop_assert!(own.usage.starts_with("usage: "), "{}", own.usage);
        prop_assert!(!own.usage.contains('\n'), "{}", own.usage);

        if let Err(err) = root.clone().try_get_matches_from(&argv)
            && err.use_stderr()
        {
            let rendered = UsageError::from_clap(&root, &argv, &err);
            prop_assert!(!rendered.message.is_empty());
            prop_assert!(rendered.usage.starts_with("usage: "), "{}", rendered.usage);
        }
    }
}
