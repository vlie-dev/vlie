// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The form of a usage error (`REQ-0731`): `vlie: <what was wrong>` and the
//! one-line usage of the command that was invoked, on standard error, with no
//! diagnostic code and no `error:` prefix. The message is built from the kind
//! of the `clap` error and its structured context, never from `clap`'s own
//! formatted text.

use clap::Command;
use clap::error::{ContextKind, ContextValue, ErrorKind};

/// A usage error ready to print.
#[derive(Debug, PartialEq, Eq)]
pub struct UsageError {
    /// What was wrong, without the `vlie: ` prefix.
    pub message: String,
    /// The usage line of the invoked command, starting with `usage: `.
    pub usage: String,
}

impl UsageError {
    /// A usage error found by Vlie's own checks for the command `args` invoke.
    pub fn new(root: &Command, args: &[String], message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            usage: usage_line(root, &invoked_path(root, args)),
        }
    }

    /// The usage error `err` reports for the command `args` invoke.
    pub fn from_clap(root: &Command, args: &[String], err: &clap::Error) -> Self {
        Self::new(root, args, message(err))
    }

    /// Prints the error as `vlie: <what was wrong>` and the usage line on
    /// stderr, and returns the exit code of a failed run, `2` (`REQ-0731`).
    #[must_use]
    pub fn report(&self) -> i32 {
        use std::io::Write as _;
        let mut stderr = std::io::stderr().lock();
        // A broken stderr leaves nothing to report the failure to, and must
        // not turn exit code 2 into a panic (REQ-3227).
        let _ = writeln!(stderr, "vlie: {}\n{}", self.message, self.usage);
        2
    }
}

/// The subcommand names `args` descend through, outermost first.
fn invoked_path(root: &Command, args: &[String]) -> Vec<String> {
    // Let the same parser that recognizes the command distinguish option
    // values from subcommands. Partial matches retain the command reached
    // before a malformed argument, for which we still need the usage line.
    let Ok(matches) = root.clone().ignore_errors(true).try_get_matches_from(args) else {
        return Vec::new();
    };
    let mut path = Vec::new();
    let mut current = &matches;
    while let Some((name, subcommand)) = current.subcommand() {
        path.push(name.to_owned());
        current = subcommand;
    }
    path
}

/// The one-line usage of the command at `path` below `root`.
fn usage_line(root: &Command, path: &[String]) -> String {
    let mut root = root.clone();
    root.build();
    let mut command = &mut root;
    for name in path {
        if command.find_subcommand(name).is_none() {
            break;
        }
        command = command
            .find_subcommand_mut(name)
            .expect("invariant: the subcommand was just found");
    }
    let usage = command.render_usage().to_string();
    let first = usage.lines().next().unwrap_or_default().trim();
    format!("usage: {}", first.strip_prefix("Usage: ").unwrap_or(first))
}

fn text(err: &clap::Error, kind: ContextKind) -> Option<String> {
    match err.get(kind)? {
        ContextValue::String(value) => Some(value.clone()),
        ContextValue::Strings(values) => Some(values.join(", ")),
        ContextValue::StyledStr(value) => Some(value.to_string()),
        _ => None,
    }
}

/// What `err` says went wrong, by its kind.
fn message(err: &clap::Error) -> String {
    let arg = text(err, ContextKind::InvalidArg);
    let value = text(err, ContextKind::InvalidValue).filter(|value| !value.is_empty());
    let quoted = |arg: &Option<String>| {
        arg.as_deref()
            .map_or_else(|| "an argument".to_owned(), |arg| format!("'{arg}'"))
    };
    let mut message = match err.kind() {
        ErrorKind::UnknownArgument => format!("unexpected argument {}", quoted(&arg)),
        ErrorKind::InvalidSubcommand => format!(
            "unrecognized subcommand {}",
            quoted(&text(err, ContextKind::InvalidSubcommand))
        ),
        ErrorKind::InvalidValue => match (value, text(err, ContextKind::ValidValue)) {
            (Some(value), Some(valid)) => format!(
                "invalid value '{value}' for {}: expected one of: {valid}",
                quoted(&arg)
            ),
            // Defensive fallback: clap attaches ValidValue for enum errors and
            // InvalidValue for non-empty values; keep clean phrasing if absent.
            (Some(value), None) => format!("invalid value '{value}' for {}", quoted(&arg)),
            (None, _) => format!("a value is required for {}", quoted(&arg)),
        },
        ErrorKind::ValueValidation => {
            let reason = std::error::Error::source(err).map(ToString::to_string);
            match (value, reason) {
                (Some(value), Some(reason)) => {
                    format!("invalid value '{value}' for {}: {reason}", quoted(&arg))
                }
                // Defensive fallback when a custom parser returns an error
                // without an error source or empty invalid value.
                (Some(value), None) => format!("invalid value '{value}' for {}", quoted(&arg)),
                (None, _) => format!("a value is required for {}", quoted(&arg)),
            }
        }
        ErrorKind::ArgumentConflict => match text(err, ContextKind::PriorArg) {
            Some(prior) => format!("{} cannot be used with '{prior}'", quoted(&arg)),
            // Defensive fallback when clap emits a conflict without PriorArg.
            None => format!("{} conflicts with another argument", quoted(&arg)),
        },
        ErrorKind::MissingRequiredArgument => match arg {
            Some(args) => format!("the following required arguments weren't provided: {args}"),
            // Defensive fallback when clap omits the missing-arg context.
            None => "a required argument wasn't provided".to_owned(),
        },
        ErrorKind::MissingSubcommand | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            "a subcommand is required".to_owned()
        }
        ErrorKind::WrongNumberOfValues | ErrorKind::TooFewValues | ErrorKind::TooManyValues => {
            format!("the wrong number of values was given for {}", quoted(&arg))
        }
        ErrorKind::NoEquals => format!("{} needs a value after '='", quoted(&arg)),
        ErrorKind::InvalidUtf8 => "an argument isn't valid UTF-8".to_owned(),
        other => other
            .as_str()
            .map_or_else(|| "invalid command line".to_owned(), str::to_lowercase),
    };
    if let Some(suggestion) = text(err, ContextKind::SuggestedArg)
        .or_else(|| text(err, ContextKind::SuggestedSubcommand))
        .or_else(|| text(err, ContextKind::SuggestedValue))
    {
        message.push_str(&format!(" (a similar one: '{suggestion}')"));
    }
    message
}

#[cfg(test)]
mod tests {
    use clap::{Arg, ArgAction, CommandFactory, Parser, Subcommand};
    use proptest::prelude::*;

    use super::*;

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
        assert!(invoked_path(&Probe::command(), &args).is_empty());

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
}
