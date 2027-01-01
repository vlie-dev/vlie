// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --count-severities`: how many diagnostics each severity has,
//! and the `--min-severity` floor of a report that was counted without it.

use std::fmt;

use vlie_diagnostics::{DiagnosticKind, Severity};

use crate::FileDiagnostic;

/// How many diagnostics a check found at each severity. Its `Display` is the
/// line that `vlie check` writes to stderr.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SeverityCounts {
    /// The errors.
    pub errors: usize,
    /// The warnings.
    pub warnings: usize,
    /// The diagnostics at the information level.
    pub information: usize,
    /// The hints.
    pub hints: usize,
}

impl SeverityCounts {
    /// Counts `diagnostics` by their effective severity.
    #[must_use]
    pub fn of(diagnostics: &[FileDiagnostic]) -> Self {
        let mut counts = Self::default();
        for diagnostic in diagnostics {
            *match diagnostic.severity {
                Severity::Error => &mut counts.errors,
                Severity::Warning => &mut counts.warnings,
                Severity::Information => &mut counts.information,
                Severity::Hint => &mut counts.hints,
            } += 1;
        }
        counts
    }
}

impl fmt::Display for SeverityCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Found {} error(s), {} warning(s), {} information and {} hint(s) before \
             --min-severity and --limit.",
            self.errors, self.warnings, self.information, self.hints
        )
    }
}

/// Drops what a check that ran with the floor `least` doesn't report. Besides
/// everything less severe, that is `-Werror`'s error where the floor leaves
/// out the warnings it stands for.
pub fn drop_below(diagnostics: &mut Vec<FileDiagnostic>, least: Severity) {
    diagnostics.retain(|d| {
        d.severity <= least
            && (least >= Severity::Warning
                || d.diagnostic.kind != DiagnosticKind::WarningsWithWerror)
    });
}
