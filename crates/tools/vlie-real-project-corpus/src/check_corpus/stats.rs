// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statistics over one project's counted diagnostics.
//!
//! A raw count answers "did something move". These answer "what moved, where,
//! and does the result mean what it appears to mean" — which is what triage and
//! trend need and what a single number cannot give.

use std::collections::{BTreeMap, BTreeSet};

use super::DiagnosticRecord;

/// How many files to name when reporting concentration.
const TOP_FILES: usize = 5;

/// Diagnostic themes, read off the code's own `<Lang><MM><NNN>` shape.
///
/// `MM` is the theme, so a prefix test is exact rather than a heuristic: `01` is
/// syntax and `06` is resolution, for both languages.
fn theme(code: &str) -> Option<&str> {
    // `J06004` → `06`. Skip the language letter.
    code.get(1..3)
}

fn is_syntax(code: &str) -> bool {
    theme(code) == Some("01")
}

fn is_resolution(code: &str) -> bool {
    theme(code) == Some("06")
}

/// Everything derived from one project's counted diagnostics.
pub struct Stats {
    pub by_code: BTreeMap<String, usize>,
    pub distinct_file_code: usize,
    pub distinct_codes: usize,
    pub top_files: Vec<(String, usize)>,
    pub parse_failure_files: usize,
    pub resolution_errors: usize,
}

impl Stats {
    pub fn of(diagnostics: &[DiagnosticRecord]) -> Self {
        let mut by_code: BTreeMap<String, usize> = BTreeMap::new();
        let mut per_file: BTreeMap<&str, usize> = BTreeMap::new();
        let mut pairs: BTreeSet<(&str, &str)> = BTreeSet::new();
        let mut parse_failures: BTreeSet<&str> = BTreeSet::new();
        let mut resolution_errors = 0;

        for d in diagnostics {
            *by_code.entry(d.code.clone()).or_default() += 1;
            *per_file.entry(d.file.as_str()).or_default() += 1;
            pairs.insert((d.file.as_str(), d.code.as_str()));
            if is_syntax(&d.code) {
                parse_failures.insert(d.file.as_str());
            }
            if is_resolution(&d.code) {
                resolution_errors += 1;
            }
        }

        let mut top: Vec<(String, usize)> = per_file
            .into_iter()
            .map(|(f, n)| (f.to_string(), n))
            .collect();
        // Most first; ties by path so two runs name the same files in the same
        // order and a diff between reports means something.
        top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top.truncate(TOP_FILES);

        Stats {
            distinct_file_code: pairs.len(),
            distinct_codes: by_code.len(),
            by_code,
            top_files: top,
            parse_failure_files: parse_failures.len(),
            resolution_errors,
        }
    }

    /// Resolution errors per thousand lines. Zero lines reports zero rather
    /// than dividing by it.
    pub fn unresolved_per_kloc(&self, lines: u64) -> f64 {
        if lines == 0 {
            return 0.0;
        }
        self.resolution_errors as f64 * 1000.0 / lines as f64
    }
}

/// Per-code differences against a baseline, worst first.
///
/// Returns `(code, baseline, current)` for every code whose count moved,
/// including codes that appeared or vanished entirely.
pub fn code_deltas(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
) -> Vec<(String, usize, usize)> {
    let mut codes: BTreeSet<&String> = current.keys().collect();
    codes.extend(baseline.keys());

    let mut moved: Vec<(String, usize, usize)> = codes
        .into_iter()
        .filter_map(|code| {
            let now = current.get(code).copied().unwrap_or(0);
            let was = baseline.get(code).copied().unwrap_or(0);
            (now != was).then(|| (code.clone(), was, now))
        })
        .collect();
    // Largest movement first: the biggest mover is the one worth reading.
    moved.sort_by_key(|(code, was, now)| (std::cmp::Reverse(was.abs_diff(*now)), code.clone()));
    moved
}
