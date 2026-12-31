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
pub(crate) struct StoredReport {
    pub(crate) schema_version: u32,
    pub(crate) totals: StoredTotals,
    pub(crate) projects: Vec<StoredProject>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StoredTotals {
    pub(crate) read_errors: usize,
    pub(crate) panics: usize,
    pub(crate) failed_units: usize,
    pub(crate) hir_unexpected_missing: usize,
    pub(crate) hir_arena_violations: usize,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StoredProject {
    pub(crate) path: String,
    pub(crate) units: Vec<StoredUnit>,
    pub(crate) unit_panics: Vec<StoredPanic>,
    pub(crate) hir_panics: Vec<StoredPanic>,
    pub(crate) hir_unexpected_missing: u32,
    pub(crate) hir_arena_violations: u32,
    pub(crate) javac: Option<StoredJavac>,
    pub(crate) skipped_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StoredJavac {
    pub(crate) outcome: JavacOutcome,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StoredUnit {
    pub(crate) name: String,
    pub(crate) roundtrip_failure: Option<String>,
    pub(crate) structural_failures: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StoredPanic {
    /// The unit name, or `<unit>/<function>` for a HIR lowering panic.
    pub(crate) unit: String,
}

impl StoredReport {
    /// Parses a report, rejecting malformed JSON, missing fields, any
    /// `schema_version` other than the one `corpus check` writes, and a report
    /// without a project, which `corpus check` never writes.
    pub(crate) fn parse(raw: &str) -> Result<Self> {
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

#[cfg(test)]
mod tests {
    use super::super::report::{CorpusReport, ProjectReport, ReportTotals, UnitReport};
    use super::*;

    #[test]
    fn rejects_input_that_is_not_a_report() {
        for raw in ["{}", "[]", "null", r#"{"schema_version":4,"foo":1}"#] {
            assert!(StoredReport::parse(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn rejects_an_unsupported_schema_version() {
        let raw = r#"{"schema_version":99,"totals":{"read_errors":0,"panics":0,"failed_units":0,"hir_unexpected_missing":0,"hir_arena_violations":0},"projects":[]}"#;
        let err = StoredReport::parse(raw).unwrap_err().to_string();
        assert!(err.contains("schema_version 99"), "{err}");
    }

    #[test]
    fn rejects_a_report_that_covers_no_project() {
        let raw = r#"{"schema_version":4,"totals":{"read_errors":0,"panics":0,"failed_units":0,"hir_unexpected_missing":0,"hir_arena_violations":0},"projects":[]}"#;
        let err = StoredReport::parse(raw).unwrap_err().to_string();
        assert!(err.contains("no project"), "{err}");
    }

    #[test]
    fn loads_a_report_written_by_the_writer() {
        let report = CorpusReport {
            schema_version: REPORT_SCHEMA_VERSION,
            totals: ReportTotals {
                failed_units: 1,
                ..ReportTotals::default()
            },
            projects: vec![ProjectReport {
                path: "java/P.java".to_string(),
                language: "java",
                units: vec![UnitReport {
                    name: "u".to_string(),
                    language: "java",
                    diagnostics: Vec::new(),
                    diagnostics_suppressed: 0,
                    first_parse_error: None,
                    parse_errors_allowlisted: false,
                    error_nodes: 0,
                    roundtrip_failure: Some("lossy".to_string()),
                    structural_failures: Vec::new(),
                    skipped_reason: None,
                }],
                unit_panics: Vec::new(),
                hir_panics: Vec::new(),
                hir_functions: 0,
                hir_unexpected_missing: 0,
                hir_arena_violations: 0,
                javac: None,
                skipped_reason: None,
            }],
        };
        let json = serde_json::to_string_pretty(&report).unwrap();
        let stored = StoredReport::parse(&json).unwrap();
        assert_eq!(stored.totals.failed_units, 1);
        assert_eq!(
            stored.projects[0].units[0].roundtrip_failure.as_deref(),
            Some("lossy")
        );
    }
}
