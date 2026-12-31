// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The two optimization passes that a release build can have, and the switch of
//! each. Both are off unless a run of `release.yml` by hand turns them on.

use std::fmt;

use anyhow::{Result, ensure};
use clap::Args;
use clap::builder::FalseyValueParser;
use serde_json::Value;

/// The passes that are turned on. The workflows hand them on as `PGO` and
/// `BOLT`, each `true` or `false`, or empty in a run that has no such input.
#[derive(Args, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Passes {
    /// Profile-guided optimization.
    #[arg(long, env = "PGO", value_parser = FalseyValueParser::new())]
    pub(crate) pgo: bool,
    /// The layout by BOLT, on the platforms that it supports.
    #[arg(long, env = "BOLT", value_parser = FalseyValueParser::new())]
    pub(crate) bolt: bool,
}

impl Passes {
    /// The passes of a run that asks for these. A run that publishes has none,
    /// and a comparison with the plain build needs one.
    pub(super) fn of_run(self, publishes: bool, measures: bool) -> Result<Self> {
        if publishes {
            return Ok(Self::default());
        }
        ensure!(
            !measures || self.any(),
            "measure compares an optimized build with the plain one, so turn on pgo or bolt too"
        );
        Ok(self)
    }

    pub(crate) const fn any(self) -> bool {
        self.pgo || self.bolt
    }

    /// The name of each pass.
    pub(crate) fn names(self) -> Vec<&'static str> {
        [(self.pgo, "PGO"), (self.bolt, "BOLT")]
            .into_iter()
            .filter_map(|(on, name)| on.then_some(name))
            .collect()
    }

    /// Whether a step of `release-build.yml` with this `if` can run for a row
    /// of the matrix. Only the switches and the row's `bolt` are judged: any
    /// other term can hold.
    pub(super) fn allow(self, condition: &str, row: &Value) -> bool {
        condition.split("||").any(|all| {
            all.split("&&").all(|term| match term.trim() {
                "inputs.pgo" => self.pgo,
                "inputs.bolt" => self.bolt,
                "matrix.bolt" => row["bolt"] == true,
                _ => true,
            })
        })
    }
}

impl fmt::Display for Passes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.names().join(" and "))
    }
}

#[cfg(test)]
mod tests;
