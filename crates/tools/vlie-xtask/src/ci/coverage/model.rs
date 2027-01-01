// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a job measured, and how parts of one measurement merge.
//!
//! A part keeps every line, region and function that the compiler instrumented
//! and which of them ran. So parts merge without loss, as the union of both.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The instrumented things of one kind in a file, and those that ran.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Items<K: Ord> {
    pub all: BTreeSet<K>,
    pub hit: BTreeSet<K>,
}

impl<K: Ord + Copy> Items<K> {
    pub fn add(&mut self, item: K, hit: bool) {
        self.all.insert(item);
        if hit {
            self.hit.insert(item);
        }
    }

    /// Whether nothing ran that isn't instrumented.
    fn is_consistent(&self) -> bool {
        self.hit.is_subset(&self.all)
    }

    fn merge(&mut self, other: &Self) {
        self.all.extend(&other.all);
        self.hit.extend(&other.hit);
    }

    fn count(&self) -> Count {
        Count {
            covered: self.hit.len() as u64,
            total: self.all.len() as u64,
        }
    }
}

/// The coverage of one source file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCoverage {
    pub lines: Items<u32>,
    /// A region by its start line and column and its end line and column.
    pub regions: Items<[u32; 4]>,
    /// A function by the line and column of its start.
    pub functions: Items<[u32; 2]>,
}

impl FileCoverage {
    pub fn merge(&mut self, other: &Self) {
        self.lines.merge(&other.lines);
        self.regions.merge(&other.regions);
        self.functions.merge(&other.functions);
    }

    pub fn is_consistent(&self) -> bool {
        self.lines.is_consistent() && self.regions.is_consistent() && self.functions.is_consistent()
    }

    /// The same instrumented code, with nothing run.
    pub fn unreached(&self) -> Self {
        let mut copy = self.clone();
        copy.lines.hit.clear();
        copy.regions.hit.clear();
        copy.functions.hit.clear();
        copy
    }

    pub fn figures(&self) -> Figures {
        Figures {
            lines: self.lines.count(),
            regions: self.regions.count(),
            functions: self.functions.count(),
        }
    }
}

/// Files by their paths from the root of the repository.
pub type Files = BTreeMap<String, FileCoverage>;

pub fn merge_into(files: &mut Files, other: &Files) {
    for (path, coverage) in other {
        files.entry(path.clone()).or_default().merge(coverage);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub covered: u64,
    pub total: u64,
}

impl Count {
    fn add(&mut self, other: Self) {
        self.covered += other.covered;
        self.total += other.total;
    }

    /// Whether the share that is covered is less than that of `before`.
    pub fn is_lower_than(self, before: Self) -> bool {
        u128::from(self.covered) * u128::from(before.total)
            < u128::from(before.covered) * u128::from(self.total)
    }

    /// `81.2% (13/16)`, or a dash where nothing is instrumented.
    pub fn show(self) -> String {
        if self.total == 0 {
            return "–".to_owned();
        }
        let tenths = self.covered * 1000 / self.total;
        format!(
            "{}.{}% ({}/{})",
            tenths / 10,
            tenths % 10,
            self.covered,
            self.total
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Figures {
    pub lines: Count,
    pub regions: Count,
    pub functions: Count,
}

impl Figures {
    pub fn add(&mut self, other: Self) {
        self.lines.add(other.lines);
        self.regions.add(other.regions);
        self.functions.add(other.functions);
    }

    /// Whether there is a figure of every kind.
    pub fn is_measured(self) -> bool {
        self.lines.total > 0 && self.regions.total > 0 && self.functions.total > 0
    }

    pub fn is_lower_than(self, before: Self) -> bool {
        self.lines.is_lower_than(before.lines)
            || self.regions.is_lower_than(before.regions)
            || self.functions.is_lower_than(before.functions)
    }
}

/// What one run of tests or fixtures covered.
#[derive(Debug, Serialize, Deserialize)]
pub struct Part {
    pub commit: String,
    pub tree: String,
    /// The job of the plan that made the part.
    pub job: String,
    pub measured: Measured,
    /// Exact executed unit-test identities, including their binary target.
    /// An absent set is unknown, while an empty set means that no test ran.
    #[serde(default)]
    pub test_ids: Option<BTreeSet<String>>,
    /// Number of raw profiles rejected by LLVM in the entire job.
    #[serde(default)]
    pub damaged_profiles: u64,
    pub files: Files,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Measured {
    /// The unit tests of one crate, or of the share that one job runs.
    Unit {
        krate: String,
        tests: u64,
        seconds: f64,
        /// The tests run from its integration test targets.
        integration: u64,
    },
    /// A share of the gold fixtures of one kind and language.
    Gold { fixtures: u64 },
}
