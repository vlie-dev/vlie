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
    let mut path = Vec::new();
    let mut command = root;
    for arg in args.iter().skip(1) {
        if arg == "--" {
            break;
        }
        if arg.starts_with('-') {
            continue;
        }
        if let Some(sub) = command.find_subcommand(arg) {
            path.push(sub.get_name().to_owned());
            command = sub;
        }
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
            (Some(value), None) => format!("invalid value '{value}' for {}", quoted(&arg)),
            (None, _) => format!("a value is required for {}", quoted(&arg)),
        },
        ErrorKind::ValueValidation => {
            let reason = std::error::Error::source(err).map(ToString::to_string);
            match (value, reason) {
                (Some(value), Some(reason)) => {
                    format!("invalid value '{value}' for {}: {reason}", quoted(&arg))
                }
                (Some(value), None) => format!("invalid value '{value}' for {}", quoted(&arg)),
                (None, _) => format!("a value is required for {}", quoted(&arg)),
            }
        }
        ErrorKind::ArgumentConflict => match text(err, ContextKind::PriorArg) {
            Some(prior) => format!("{} cannot be used with '{prior}'", quoted(&arg)),
            None => format!("{} conflicts with another argument", quoted(&arg)),
        },
        ErrorKind::MissingRequiredArgument => match arg {
            Some(args) => format!("the following required arguments weren't provided: {args}"),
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

    use super::*;

    #[derive(Parser)]
    #[command(name = "vlie")]
    struct Probe {
        #[arg(long, short = 'q', global = true)]
        quiet: bool,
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
}
