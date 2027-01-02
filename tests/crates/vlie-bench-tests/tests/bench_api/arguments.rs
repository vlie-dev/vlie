// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The command line of `bench`: what each subcommand accepts, and the settings
//! a run rejects before it measures anything.

use clap::{Args as _, FromArgMatches as _};
use vlie_bench::bench::{BenchArgs, run};

fn parse(arguments: &[&str]) -> Result<BenchArgs, clap::Error> {
    let command = BenchArgs::augment_args(clap::Command::new("bench").no_binary_name(true));
    let matches = command.try_get_matches_from(arguments)?;
    BenchArgs::from_arg_matches(&matches)
}

#[test]
fn every_subcommand_parses_with_its_defaults() {
    for line in [
        "api-change",
        "attach",
        "check",
        "daemon",
        "delta",
        "edit",
        "parse",
        "flow",
        "format",
        "infer",
        "compare base change",
        "workspace",
        "lsp",
        "references",
        "memory --binary vlie",
        "keystroke",
        "servers",
    ] {
        let arguments: Vec<&str> = line.split(' ').collect();
        assert!(parse(&arguments).is_ok(), "{line}");
    }
}

#[test]
fn a_command_line_that_names_no_measurement_is_rejected() {
    for line in [
        "unknown",
        // `--cold` measures time, which `--checks-only` leaves out.
        "check --cold --checks-only",
        "edit --check --checks-only",
        "memory",
        "check --runs -1",
        "parse --mode both",
    ] {
        let arguments: Vec<&str> = line.split(' ').collect();
        assert!(parse(&arguments).is_err(), "{line}");
    }
    assert!(parse(&[]).is_err(), "no subcommand");
    for line in ["check --cold", "check --checks-only", "edit --check --cold"] {
        let arguments: Vec<&str> = line.split(' ').collect();
        assert!(parse(&arguments).is_ok(), "{line}");
    }
}

/// Each of these fails on its own settings, so the error names the setting and
/// no corpus, binary or repository is needed.
#[test]
fn a_run_rejects_settings_it_cannot_measure() {
    for (line, setting) in [
        ("attach --runs 0", "--runs"),
        ("attach --files 0", "--files"),
        ("attach --changes 0", "--changes"),
        ("attach --files 3 --changes 4", "--changes"),
        ("check --runs 0", "--runs"),
        ("daemon --runs 4", "at least five runs"),
        ("delta --runs 0", "--runs"),
        ("edit --runs 0", "--runs"),
        ("parse --iterations 0", "--iterations"),
        ("flow --runs 0", "--runs"),
        ("format --runs 0", "--runs"),
        ("infer --runs 0", "--runs"),
        ("workspace --files 0", "--files"),
        ("workspace --runs 0", "--runs"),
        ("references --mixed-files 2", "at least three files"),
        ("references --gate --mixed-files 3", "2000-file"),
        ("memory --binary /nonexistent/vlie", "locating vlie binary"),
    ] {
        let arguments: Vec<&str> = line.split(' ').collect();
        let error = run(parse(&arguments).unwrap()).expect_err(line);
        assert!(
            error.to_string().contains(setting),
            "{line}: {error:#} should name {setting}"
        );
    }
}
