// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How one sample of a server comparison ended (SPC-0831, "Outcomes").

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// The one outcome every sample ends in. Only `Passed` samples count as
/// times; every other outcome is counted in its scenario's total (REQ-3943,
/// REQ-3944, REQ-3945, REQ-3946, REQ-3952).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Outcome {
    /// The answer passed its check against javac's facts.
    Passed,
    /// The answer failed its check.
    Failed,
    /// The answer was computed for an older version of the document.
    Stale,
    /// No response arrived in time.
    Timeout,
    /// The server answered with an error.
    Error,
    /// The server exited.
    Crashed,
    /// The server advertises the request neither in `initialize` nor by
    /// registration, so nothing was sent.
    NotOffered,
    /// A whole-document request sent again with no edit since its last send.
    Cached,
    /// The project holds no position of the kind the scenario needs, so
    /// nothing was sent; the scenario still gets its row in the report.
    NoSite,
}

impl Outcome {
    pub(crate) const ALL: [Outcome; 9] = [
        Outcome::Passed,
        Outcome::Failed,
        Outcome::Stale,
        Outcome::Timeout,
        Outcome::Error,
        Outcome::Crashed,
        Outcome::NotOffered,
        Outcome::Cached,
        Outcome::NoSite,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Outcome::Passed => "passed",
            Outcome::Failed => "failed",
            Outcome::Stale => "stale",
            Outcome::Timeout => "timeout",
            Outcome::Error => "error",
            Outcome::Crashed => "crashed",
            Outcome::NotOffered => "not offered",
            Outcome::Cached => "cached",
            Outcome::NoSite => "no site",
        }
    }
}

/// How many samples of one scenario ended in each outcome.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Tally(pub BTreeMap<Outcome, u64>);

impl Tally {
    pub(crate) fn add(&mut self, outcome: Outcome) {
        *self.0.entry(outcome).or_default() += 1;
    }

    pub(crate) fn count(&self, outcome: Outcome) -> u64 {
        self.0.get(&outcome).copied().unwrap_or(0)
    }

    pub(crate) fn total(&self) -> u64 {
        self.0.values().sum()
    }
}

impl fmt::Display for Tally {
    /// `passed 95/100, failed 3, timeout 2`: the passed share first, then
    /// every other outcome that occurred.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "passed {}/{}", self.count(Outcome::Passed), self.total())?;
        for outcome in Outcome::ALL.into_iter().skip(1) {
            let count = self.count(outcome);
            if count > 0 {
                write!(f, ", {} {count}", outcome.name())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tally_reports_the_passed_share_and_every_other_outcome() {
        let mut tally = Tally::default();
        for outcome in [
            Outcome::Passed,
            Outcome::Passed,
            Outcome::Timeout,
            Outcome::NotOffered,
        ] {
            tally.add(outcome);
        }
        assert_eq!(tally.to_string(), "passed 2/4, timeout 1, not offered 1");
    }

    #[test]
    fn an_outcome_serializes_in_kebab_case() {
        assert_eq!(
            serde_json::to_string(&Outcome::NotOffered).unwrap(),
            "\"not-offered\""
        );
    }
}
