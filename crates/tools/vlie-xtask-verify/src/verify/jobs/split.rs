// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A subject job's test selection and tool prerequisites.

use std::collections::{BTreeMap, BTreeSet};
use serde::Serialize;
use super::TestTool;

/// A job that runs the tests of some crates.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct CrateJob {
    pub name: String,
    /// The crates, separated by spaces.
    pub crates: String,
    pub tools: BTreeSet<TestTool>,
    /// The tools to install, by their names in `mise.toml`.
    pub mise: String,
    /// The tools to install from `tests/toolchains/sync`.
    pub sync: String,
    /// The nextest filterset that picks the job's tests. Empty picks all.
    pub filter: String,
    /// The part of the picked tests that the job runs, as `slice:1/3`. Empty
    /// runs all of them.
    pub partition: String,
    /// Exact tests by package.
    #[serde(default)]
    pub test_ids: BTreeMap<String, BTreeSet<String>>,
}

