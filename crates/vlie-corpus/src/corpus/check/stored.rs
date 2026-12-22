// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};
use serde::Deserialize;

// ── Stored report (read model) ────────────────────────────────────────────────

/// The fields of a written `corpus-report.json` that report comparison reads.
/// Absent fields read as zero or empty, so older schema versions load.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct StoredReport {
    pub(crate) totals: StoredTotals,
    pub(crate) projects: Vec<StoredProject>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct StoredTotals {
    pub(crate) read_errors: usize,
    pub(crate) panics: usize,
    pub(crate) failed_units: usize,
    pub(crate) hir_unexpected_missing: usize,
    pub(crate) hir_arena_violations: usize,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct StoredProject {
    pub(crate) path: String,
    pub(crate) units: Vec<StoredUnit>,
    pub(crate) unit_panics: Vec<StoredPanic>,
    pub(crate) hir_panics: Vec<StoredPanic>,
    pub(crate) hir_unexpected_missing: u32,
    pub(crate) hir_arena_violations: u32,
    pub(crate) skipped_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct StoredUnit {
    pub(crate) name: String,
    pub(crate) roundtrip_failure: Option<String>,
    pub(crate) structural_failures: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct StoredPanic {
    pub(crate) unit: String,
}

impl StoredReport {
    pub(crate) fn parse(raw: &str) -> Result<Self> {
        serde_json::from_str(raw).context("malformed corpus report JSON")
    }
}
