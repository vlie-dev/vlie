// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public server comparison argument validation; no servers are run.

use clap::{CommandFactory, Parser};
use vlie_bench_servers::servers::ServersArgs;
use vlie_test_support as _;

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    args: ServersArgs,
}

/// A value that measures nothing, or that fails once everything has been
/// measured, is refused before anything runs.
#[test]
fn arguments_that_cannot_give_a_record_are_refused() {
    for bad in [
        ["--group", "Z"],
        ["--runs", "0"],
        ["--rounds", "0"],
        ["--positions", "0"],
        ["--milestone-timeout", "0"],
        ["--milestone-timeout", "18446744073709551615"],
        ["--label", ""],
        ["--label", "a/b"],
        ["--label", ".."],
    ] {
        assert!(
            Cli::try_parse_from(["bench", bad[0], bad[1]]).is_err(),
            "{bad:?}"
        );
    }
    let valid = ["bench", "--group", "c,D", "--label", "x-1"];
    let _args = Cli::try_parse_from(valid).unwrap().args;
    let matches = Cli::command().try_get_matches_from(valid).unwrap();
    let groups: Vec<_> = matches
        .get_many::<char>("group")
        .unwrap()
        .copied()
        .collect();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups, ['C', 'D']);
}
