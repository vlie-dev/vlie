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
