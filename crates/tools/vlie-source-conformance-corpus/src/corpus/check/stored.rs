// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};
use serde::Deserialize;

use super::REPORT_SCHEMA_VERSION;
use super::javac::JavacOutcome;

/// The fields of a written `corpus-report.json` that report comparison reads.
///
/// Every field is required except the nullable ones, so a file that is not a
/// corpus report (`{}`, `[]`, a renamed field) is rejected rather than read as
/// a clean report. Fields the comparison does not use are ignored.
#[derive(Debug, Deserialize)]
pub struct StoredReport {
    pub schema_version: u32,
    pub totals: StoredTotals,
    pub projects: Vec<StoredProject>,
}

#[derive(Debug, Deserialize)]
pub struct StoredTotals {
    pub read_errors: usize,
    pub panics: usize,
    pub failed_units: usize,
    pub hir_unexpected_missing: usize,
    pub hir_arena_violations: usize,
}

#[derive(Debug, Deserialize)]
pub struct StoredProject {
    pub path: String,
    pub units: Vec<StoredUnit>,
    pub unit_panics: Vec<StoredPanic>,
    pub hir_panics: Vec<StoredPanic>,
    pub hir_unexpected_missing: u32,
    pub hir_arena_violations: u32,
    pub javac: Option<StoredJavac>,
    pub skipped_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StoredJavac {
    pub outcome: JavacOutcome,
}

#[derive(Debug, Deserialize)]
pub struct StoredUnit {
    pub name: String,
    pub roundtrip_failure: Option<String>,
    pub structural_failures: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct StoredPanic {
    /// The unit name, or `<unit>/<function>` for a HIR lowering panic.
    pub unit: String,
}

impl StoredReport {
    /// Parses a report, rejecting malformed JSON, missing fields, any
    /// `schema_version` other than the one `corpus check` writes, and a report
    /// without a project, which `corpus check` never writes.
    pub fn parse(raw: &str) -> Result<Self> {
        let report: Self = serde_json::from_str(raw).context("malformed corpus report JSON")?;
        if report.schema_version != REPORT_SCHEMA_VERSION {
            anyhow::bail!(
                "unsupported corpus report schema_version {} (expected {REPORT_SCHEMA_VERSION})",
                report.schema_version
            );
        }
        if report.projects.is_empty() {
            anyhow::bail!("the report covers no project");
        }
        Ok(report)
    }
}
