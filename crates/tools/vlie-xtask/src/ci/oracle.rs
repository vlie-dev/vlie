// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci oracle-matrix`: the jobs of a compiler oracle run.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde::{Deserialize, Serialize};

use vlie_xtask_core::actions;

#[derive(Args)]
pub(crate) struct OracleMatrixArgs {
    /// The compiler tests to run.
    #[arg(long, env = "SUITE", default_value = "all")]
    suite: Suite,
    /// A part of the Kotlin tests. A run of a part is small, so it isn't sharded.
    #[arg(long, env = "SUBPATH", default_value = "")]
    subpath: String,
    /// Subject plan produced by scanning the pinned Kotlin compiler tests.
    #[arg(long)]
    subjects: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Suite {
    All,
    Javac,
    Kotlin,
    Mixed,
}

const SUITES: [(Suite, &str, &str); 3] = [
    (Suite::Javac, "javac", "javac diagnostic examples"),
    (Suite::Kotlin, "kotlin", "Kotlin diagnostics"),
    (Suite::Mixed, "mixed", "Mixed Kotlin and Java diagnostics"),
];

/// One entry of the matrix. The artifact tag stays ordinal to verify every part arrives.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shard {
    pub suite: String,
    pub shard: String,
    pub tag: String,
    pub name: String,
    pub only: String,
}

/// Sets the output `include`.
pub(crate) fn run(args: &OracleMatrixArgs) -> Result<()> {
    let subjects = args.subjects.as_deref().map(fs::read).transpose()?;
    let subjects: Vec<Shard> = subjects
        .as_deref()
        .map(serde_json::from_slice)
        .transpose()?
        .unwrap_or_default();
    let selected = matrix(args.suite, &args.subpath, &subjects)?;
    actions::output("include", &serde_json::to_string(&selected)?)
}

/// Selects named subjects from the pinned fixture inventory, or the one explicit subpath.
pub fn matrix(selected: Suite, subpath: &str, subjects: &[Shard]) -> Result<Vec<Shard>> {
    let mut result = Vec::new();
    for (suite, key, label) in SUITES {
        if selected != Suite::All && selected != suite {
            continue;
        }
        if suite == Suite::Javac || !subpath.is_empty() {
            let name = if suite == Suite::Javac {
                label.to_owned()
            } else {
                format!("{label}: {subpath}")
            };
            result.push(Shard {
                suite: key.to_owned(),
                shard: "1/1".to_owned(),
                tag: format!("{key}-1-of-1"),
                name,
                only: String::new(),
            });
        } else {
            let entries: Vec<_> = subjects.iter().filter(|entry| entry.suite == key).collect();
            ensure!(
                !entries.is_empty(),
                "the full {key} matrix requires a pinned --subjects plan"
            );
            let count = entries.len();
            for index in 1..=count {
                let tag = format!("{key}-{index}-of-{count}");
                let entry = entries
                    .iter()
                    .find(|entry| entry.tag == tag)
                    .with_context(|| format!("missing compiler subject {tag}"))?;
                ensure!(
                    entry.shard == "1/1"
                        && entry.only == format!("{tag}.json")
                        && !entry.name.is_empty(),
                    "invalid compiler subject {tag}"
                );
                result.push(Shard {
                    suite: entry.suite.clone(),
                    shard: entry.shard.clone(),
                    tag: entry.tag.clone(),
                    name: entry.name.clone(),
                    only: entry.only.clone(),
                });
            }
        }
    }
    Ok(result)
}
