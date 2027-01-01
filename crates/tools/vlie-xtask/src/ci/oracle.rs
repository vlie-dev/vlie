// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci oracle-matrix`: the jobs of a compiler oracle run.

use anyhow::Result;
use clap::{Args, ValueEnum};
use serde::Serialize;

use vlie_xtask_core::actions;

#[derive(Args)]
pub(crate) struct OracleMatrixArgs {
    /// The compiler tests to run.
    #[arg(long, env = "SUITE", default_value = "all")]
    suite: Suite,
    /// A part of the Kotlin tests. A run of a part is small, so it isn't
    /// sharded.
    #[arg(long, env = "SUBPATH", default_value = "")]
    subpath: String,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Suite {
    All,
    Javac,
    Kotlin,
    Mixed,
}

/// The suites, and the shards of each. The oracle runs `kotlinc` once for each
/// test, about four seconds a test, so the 7,600 Kotlin tests would take nine
/// hours in one job, and the 1,300 mixed ones an hour and a half.
const SHARDS: [(Suite, &str, u32); 3] = [
    (Suite::Javac, "javac", 1),
    (Suite::Kotlin, "kotlin", 8),
    (Suite::Mixed, "mixed", 2),
];

/// One entry of the matrix.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Shard {
    pub suite: &'static str,
    pub shard: String,
    /// The name of the shard in artifacts.
    pub tag: String,
}

/// Sets the output `include`.
pub(crate) fn run(args: &OracleMatrixArgs) -> Result<()> {
    let shards = shards(args.suite, !args.subpath.is_empty());
    actions::output("include", &serde_json::to_string(&shards)?)
}

pub fn shards(selected: Suite, partial: bool) -> Vec<Shard> {
    SHARDS
        .iter()
        .filter(|(suite, ..)| selected == Suite::All || selected == *suite)
        .flat_map(|&(_, suite, count)| {
            let count = if partial { 1 } else { count };
            (1..=count).map(move |index| Shard {
                suite,
                shard: format!("{index}/{count}"),
                tag: format!("{suite}-{index}-of-{count}"),
            })
        })
        .collect()
}

