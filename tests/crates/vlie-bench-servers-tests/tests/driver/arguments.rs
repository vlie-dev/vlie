// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public server comparison argument validation; no servers are run.

use std::num::NonZeroUsize;
use std::path::PathBuf;

use clap::{ArgMatches, CommandFactory, Parser};
use vlie_bench_servers::servers::ServersArgs;

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    args: ServersArgs,
}

fn matches(flags: &[&str]) -> Result<ArgMatches, clap::Error> {
    let line = std::iter::once("bench").chain(flags.iter().copied());
    Cli::command().try_get_matches_from(line)
}

/// A value that measures nothing, or that fails once everything has been
/// measured, is refused before anything runs.
#[test]
fn arguments_that_cannot_give_a_record_are_refused() {
    for bad in [
        ["--group", "Z"],
        ["--group", "R"],
        ["--group", "AB"],
        ["--group", ""],
        ["--group", "@"],
        ["--group", "1"],
        ["--group", "A,"],
        ["--runs", "0"],
        ["--runs", "-1"],
        ["--rounds", "0"],
        ["--positions", "0"],
        ["--milestone-timeout", "0"],
        ["--milestone-timeout", "10081"],
        ["--milestone-timeout", "18446744073709551615"],
        ["--label", ""],
        ["--label", "a/b"],
        ["--label", "a\\b"],
        ["--label", ".."],
        ["--label", "a..b"],
    ] {
        assert!(
            Cli::try_parse_from(["bench", bad[0], bad[1]]).is_err(),
            "{bad:?}"
        );
    }
}

#[test]
fn a_group_is_one_letter_of_the_catalog_in_either_case() {
    for letter in 'A'..='Q' {
        for text in [letter.to_string(), letter.to_ascii_lowercase().to_string()] {
            let parsed = matches(&["--group", &text]).unwrap();
            let groups: Vec<_> = parsed.get_many::<char>("group").unwrap().collect();
            assert_eq!(groups, [&letter], "{text}");
        }
    }
    let parsed = matches(&["--group", "c,D", "--group", "q"]).unwrap();
    let groups: Vec<_> = parsed.get_many::<char>("group").unwrap().copied().collect();
    assert_eq!(groups, ['C', 'D', 'Q']);
}

/// The nearest values each refusal above still takes.
#[test]
fn values_at_the_limits_are_taken() {
    for ok in [
        ["--runs", "1"],
        ["--rounds", "1"],
        ["--positions", "1"],
        ["--milestone-timeout", "1"],
        ["--milestone-timeout", "10080"],
        ["--label", "x-1"],
        ["--label", "a.b"],
        ["--label", "."],
    ] {
        assert!(matches(&[ok[0], ok[1]]).is_ok(), "{ok:?}");
    }
}

#[test]
fn an_unset_argument_takes_the_value_of_a_full_run() {
    let parsed = matches(&[]).unwrap();
    let count = |name| parsed.get_one::<NonZeroUsize>(name).unwrap().get();
    for (name, value) in [("runs", 3), ("rounds", 3), ("positions", 20)] {
        assert_eq!(count(name), value, "{name}");
    }
    assert_eq!(parsed.get_one::<String>("heap").unwrap(), "8g");
    assert_eq!(parsed.get_one::<u64>("milestone_timeout"), Some(&30));
    assert_eq!(parsed.get_one::<usize>("max_unresolved"), Some(&0));
    assert_eq!(parsed.get_one::<String>("label").unwrap(), "servers");
    assert!(!parsed.get_flag("prune"));
    assert!(parsed.get_many::<char>("group").is_none());
    assert!(parsed.get_many::<String>("server").is_none());
}

#[test]
fn servers_are_listed_by_commas_and_the_project_and_corpus_are_one_each() {
    let parsed = matches(&[
        "--server",
        "vlie,jdtls",
        "--project",
        "guava",
        "--corpus",
        "/corpus",
        "--prune",
    ])
    .unwrap();
    let servers: Vec<_> = parsed.get_many::<String>("server").unwrap().collect();
    assert_eq!(servers, ["vlie", "jdtls"]);
    assert_eq!(parsed.get_one::<String>("project").unwrap(), "guava");
    let corpus = parsed.get_one::<PathBuf>("corpus").unwrap();
    assert_eq!(corpus, &PathBuf::from("/corpus"));
    assert!(parsed.get_flag("prune"));
}
