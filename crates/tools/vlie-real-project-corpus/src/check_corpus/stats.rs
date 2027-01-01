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
pub(crate) struct Stats {
    pub(crate) by_code: BTreeMap<String, usize>,
    pub(crate) distinct_file_code: usize,
    pub(crate) distinct_codes: usize,
    pub(crate) top_files: Vec<(String, usize)>,
    pub(crate) parse_failure_files: usize,
    pub(crate) resolution_errors: usize,
}

impl Stats {
    pub(crate) fn of(diagnostics: &[DiagnosticRecord]) -> Self {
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
    pub(crate) fn unresolved_per_kloc(&self, lines: u64) -> f64 {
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
pub(crate) fn code_deltas(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn diag(file: &str, code: &str) -> DiagnosticRecord {
        DiagnosticRecord {
            file: file.to_string(),
            line: 1,
            code: code.to_string(),
            severity: "error".to_string(),
            column: None,
            message: None,
        }
    }

    /// The point of the distinct counts: a cascade inside one file inflates the
    /// raw count and must not inflate these.
    #[test]
    fn distinct_counts_are_insensitive_to_cascade_depth() {
        let cascade: Vec<DiagnosticRecord> = (0..100).map(|_| diag("A.java", "J06004")).collect();
        let stats = Stats::of(&cascade);
        assert_eq!(
            stats.by_code["J06004"], 100,
            "raw count still sees them all"
        );
        assert_eq!(stats.distinct_file_code, 1);
        assert_eq!(stats.distinct_codes, 1);
    }

    #[test]
    fn top_files_ranks_by_count_then_path() {
        let diagnostics = vec![
            diag("b.java", "J06004"),
            diag("a.java", "J06004"),
            diag("a.java", "J06005"),
            diag("c.java", "J06004"),
        ];
        let stats = Stats::of(&diagnostics);
        assert_eq!(stats.top_files[0], ("a.java".to_string(), 2));
        // b and c both have one; the path breaks the tie, so the order is
        // stable across runs.
        assert_eq!(stats.top_files[1].0, "b.java");
        assert_eq!(stats.top_files[2].0, "c.java");
    }

    /// Themes come from the code's own `E<Lang><MM><NN>` shape, so this is
    /// exact rather than a guess at which codes are "resolution-ish".
    #[test]
    fn health_signals_read_the_theme_digits() {
        let diagnostics = vec![
            diag("A.java", "J01001"),
            diag("A.java", "J01002"),
            diag("B.kt", "K01001"),
            diag("C.java", "J06004"),
            diag("C.java", "J06005"),
            diag("D.java", "J13008"),
        ];
        let stats = Stats::of(&diagnostics);
        assert_eq!(stats.parse_failure_files, 2, "A.java and B.kt");
        assert_eq!(stats.resolution_errors, 2);
        assert_eq!(stats.unresolved_per_kloc(2000), 1.0);
        assert_eq!(stats.unresolved_per_kloc(0), 0.0, "no lines, no rate");
    }

    #[test]
    fn code_deltas_skip_codes_that_did_not_move() {
        let current = BTreeMap::from([("J06004".into(), 100), ("J13008".into(), 3)]);
        let baseline = BTreeMap::from([("J06004".into(), 100), ("J13008".into(), 1)]);
        let moved = code_deltas(&current, &baseline);
        assert_eq!(moved, vec![("J13008".to_string(), 1, 3)]);
    }

    #[test]
    fn code_deltas_report_appearing_and_vanishing_codes() {
        let current = BTreeMap::from([("J06005".into(), 4)]);
        let baseline = BTreeMap::from([("J06004".into(), 7)]);
        let moved = code_deltas(&current, &baseline);
        // Vanished first: 7 is a larger movement than 4.
        assert_eq!(moved[0], ("J06004".to_string(), 7, 0));
        assert_eq!(moved[1], ("J06005".to_string(), 0, 4));
    }
}
