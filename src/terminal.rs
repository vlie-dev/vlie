// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The one decision every command takes about terminal decoration
//! (`REQ-0736`).
//!
//! The command-line parser resolves it once from `--color`, `NO_COLOR`, and the
//! terminal state of standard output, before clap renders any help or usage
//! error, then passes the result down. No command reads the terminal state on
//! its own.

use std::ffi::OsStr;

/// The caller's `--color` request. Variants carry plain comments so that
/// `vlie --help` stays in its compact form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum ColorChoice {
    // Color when standard output is a terminal and `NO_COLOR` is unset.
    #[default]
    Auto,
    // Always color, even when output is piped.
    Always,
    // Never color.
    Never,
}

impl ColorChoice {
    /// The `--color` value among `args` (the program name first), read before
    /// clap renders anything so that help and usage errors follow the same
    /// decision as command output. The last well-formed occurrence wins, a
    /// malformed one is left for clap to report, and nothing after `--`
    /// counts.
    #[must_use]
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        use clap::ValueEnum as _;
        let mut choice = Self::Auto;
        let mut args = args.into_iter().skip(1);
        while let Some(arg) = args.next() {
            let arg = arg.as_ref().to_string_lossy().into_owned();
            let value = if arg == "--" {
                break;
            } else if arg == "--color" {
                match args.next() {
                    Some(v) if v.as_ref() == OsStr::new("--") => break,
                    Some(v) => Some(v.as_ref().to_string_lossy().into_owned()),
                    None => None,
                }
            } else {
                arg.strip_prefix("--color=").map(str::to_owned)
            };
            if let Some(parsed) = value.and_then(|v| Self::from_str(&v, false).ok()) {
                choice = parsed;
            }
        }
        choice
    }
}

/// The terminal facts a color or progress decision depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalState {
    /// Whether standard output is a terminal.
    pub stdout_tty: bool,
    /// Whether standard error is a terminal.
    pub stderr_tty: bool,
    /// Whether `NO_COLOR` is set to a non-empty value.
    pub no_color: bool,
}

impl TerminalState {
    /// Reads the state of the current process.
    #[must_use]
    pub fn detect() -> Self {
        use std::io::IsTerminal;
        Self::new(
            std::io::stdout().is_terminal(),
            std::env::var_os("NO_COLOR").as_deref(),
        )
        .with_stderr_tty(std::io::stderr().is_terminal())
    }

    /// The state for a standard output that is or isn't a terminal and the
    /// value of `NO_COLOR`, where an empty value counts as unset.
    #[must_use]
    pub fn new(stdout_tty: bool, no_color: Option<&OsStr>) -> Self {
        Self {
            stdout_tty,
            stderr_tty: false,
            no_color: no_color.is_some_and(|value| !value.is_empty()),
        }
    }

    /// Records whether standard error is a terminal.
    #[must_use]
    pub const fn with_stderr_tty(mut self, stderr_tty: bool) -> Self {
        self.stderr_tty = stderr_tty;
        self
    }

    /// Whether ANSI color may be written: `always` forces it, `never` and a
    /// non-empty `NO_COLOR` forbid it, and `auto` follows whether standard
    /// output is a terminal.
    #[must_use]
    pub fn color(self, choice: ColorChoice) -> bool {
        match choice {
            ColorChoice::Always => true,
            ColorChoice::Never => false,
            ColorChoice::Auto => self.stdout_tty && !self.no_color,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const fn state(stdout_tty: bool, no_color: bool) -> TerminalState {
        TerminalState {
            stdout_tty,
            stderr_tty: false,
            no_color,
        }
    }

    /// REQ-0736: piped output is plain unless color is forced.
    #[test]
    fn auto_colors_only_on_a_terminal() {
        assert!(state(true, false).color(ColorChoice::Auto));
        assert!(!state(false, false).color(ColorChoice::Auto));
    }

    /// REQ-0736: `NO_COLOR` acts as `--color never` under `auto`.
    #[test]
    fn no_color_disables_auto() {
        assert!(!state(true, true).color(ColorChoice::Auto));
    }

    /// REQ-0736: only a non-empty `NO_COLOR` counts.
    #[test]
    fn empty_no_color_counts_as_unset() {
        assert!(TerminalState::new(true, Some(OsStr::new("1"))).no_color);
        assert!(!TerminalState::new(true, Some(OsStr::new(""))).no_color);
        assert!(!TerminalState::new(true, None).no_color);
    }

    /// REQ-0736: an explicit request wins over the terminal state.
    #[test]
    fn explicit_choice_wins() {
        assert!(state(false, true).color(ColorChoice::Always));
        assert!(!state(true, false).color(ColorChoice::Never));
    }

    /// REQ-0736: `--color` is read from the raw arguments, in either
    /// spelling, ahead of clap.
    #[test]
    fn from_args_reads_both_spellings_and_stops_at_the_separator() {
        let parse = |args: &[&str]| ColorChoice::from_args(args);
        assert_eq!(
            parse(&["vlie", "--color", "never", "check"]),
            ColorChoice::Never
        );
        assert_eq!(
            parse(&["vlie", "check", "--color=always"]),
            ColorChoice::Always
        );
        assert_eq!(
            parse(&["vlie", "check", "--", "--color=never"]),
            ColorChoice::Auto
        );
        assert_eq!(
            parse(&["vlie", "--color", "--", "--color=always"]),
            ColorChoice::Auto
        );
        assert_eq!(parse(&["vlie", "--color", "bogus"]), ColorChoice::Auto);
        assert_eq!(parse(&["vlie", "--color"]), ColorChoice::Auto);
        assert_eq!(
            parse(&["vlie", "--color", "never", "--color=always"]),
            ColorChoice::Always
        );
    }

    proptest! {
        #[test]
        fn from_args_never_panics_and_ignores_everything_after_double_dash(
            prefix in proptest::collection::vec("(\\-\\-color(=[a-z]{0,8})?|[a-z0-9-]{0,12})", 0..10),
            suffix in proptest::collection::vec("(\\-\\-color(=always|=never|=auto)?|always|never|auto|[a-z]{0,6})", 0..8),
        ) {
            let mut base = vec!["vlie".to_owned()];
            base.extend(prefix.into_iter().filter(|arg| arg != "--"));
            let before = ColorChoice::from_args(&base);
            let mut with_tail = base;
            with_tail.push("--".to_owned());
            with_tail.extend(suffix);
            let after = ColorChoice::from_args(&with_tail);
            prop_assert_eq!(before, after);
        }
    }
}
