// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use proptest::prelude::*;

use std::ffi::OsStr;
use vlie::terminal::{ColorChoice, TerminalState};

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
