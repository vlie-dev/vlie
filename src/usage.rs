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
        let _ = write!(stderr, "{self}");
        2
    }
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(formatter, "vlie: {}\n{}", self.message, self.usage)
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
