// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pairing and report aggregation for `vlie-oracle --javac-examples`.
//!
//! Pairs each `javac` diagnostic against Vlie's diagnostics by file, line,
//! position, related locations, and mapped descriptor codes, and evaluates
//! diagnostic severity (`LevelVerdict`) using the exact positional counterpart
//! candidates alongside an independent warning-only source-line check so a
//! Vlie error on a `javac` warning-only line is never concealed by an agreeing
//! warning on the same line (`REQ-9747`).

use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashMap;
use serde::Serialize;

use super::Example;
use crate::oracle::KeyMap;
use crate::oracle::keymap::ToolCodes;
use crate::oracle::parse::{Level, ToolDiagnostic};
use crate::oracle::report::{FailedRun, FileTypeComparison, KeyCounts, LevelVerdict, count};

/// What Vlie reports on the line of one javac diagnostic.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// A Vlie diagnostic on the line has a code whose descriptor names the
    /// key, and marks javac's position.
    Match,
    /// A Vlie diagnostic on the line has a code whose descriptor names the
    /// key, but none such marks javac's position, and none of them marks
    /// another javac diagnostic of its codes there instead (ADR-0531).
    Misplaced,
    /// Vlie reports on the line, with no code that names the key.
    WrongCode,
    /// A descriptor names the key, but Vlie reports nothing on the line, or
    /// reports it there only where it answers another javac diagnostic.
    Missed,
    /// Vlie reports nothing on the line, and no descriptor names the key.
    NoCode,
}

/// One javac diagnostic and what Vlie reported on its line.
#[derive(Debug, Serialize)]
pub struct Line {
    pub file: String,
    pub line: u32,
    pub key: String,
    pub level: Level,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fragment: Option<String>,
    pub verdict: Verdict,
    /// `agree`, `false_positive` (javac warns, Vlie errors), or
    /// `false_negative` (javac errors, Vlie warns) when a counterpart or a
    /// warning-only source-line Vlie error applies; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level_verdict: Option<LevelVerdict>,
    pub vlie: Vec<String>,
}

/// One example's comparison.
#[derive(Debug, Serialize)]
pub struct ExampleReport {
    pub name: String,
    /// The keys the example's comments name.
    pub declared: Vec<String>,
    /// Declared keys javac didn't report, which say the comparison compiled
    /// the example otherwise than javac's test does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_reported: Vec<String>,
    /// A step before the comparison that javac failed, such as compiling a
    /// processor, with its output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_failure: Option<String>,
    /// Attribution failures are independent of the diagnostic verdict.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_capture_error: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub type_capture_notes: Vec<String>,
    pub inferred_types: Vec<FileTypeComparison>,
    pub lines: Vec<Line>,
    /// Distinct non-zero source lines (`<file>:<line>`) where javac reports
    /// only warnings (no error) and Vlie reports at least one error.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warning_only_error_lines: Vec<String>,
    /// Vlie's diagnostics on lines javac reports nothing on.
    pub vlie_only: Vec<String>,
    /// Vlie's diagnostics of files javac never parsed, because it stopped
    /// at its options, which no javac line judges (ADR-0590).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unjudged: Vec<String>,
    /// Vlie's diagnostics whose code declares no compiler counterpart, which
    /// no javac line judges (REQ-9745).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub no_counterpart: Vec<String>,
    /// Vlie's diagnostics that name a file outside the example.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unplaced: Vec<String>,
    /// javac's diagnostics whose key is outside the comparison
    /// (`KeyMap::outside_comparison`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outside_comparison: Vec<String>,
}

/// Per key, how many javac diagnostics with it got each verdict.
#[derive(Debug, Default, Serialize)]
pub struct KeyTally {
    pub verdicts: BTreeMap<Verdict, usize>,
    pub examples: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub javac: String,
    pub examples: usize,
    pub skipped: BTreeMap<String, String>,
    pub keys: BTreeMap<String, KeyTally>,
    /// Per-diagnostic level verdicts across all compared javac diagnostics.
    pub level_agree: usize,
    /// Per-diagnostic level false positives (javac warns, Vlie errors).
    pub level_false_positive: usize,
    /// Per-diagnostic level false negatives (javac errors, Vlie warns).
    pub level_false_negative: usize,
    /// Distinct non-zero warning-only source lines carrying a Vlie error.
    pub warning_only_lines_with_vlie_error: usize,
    pub vlie_only: KeyCounts,
    /// Vlie's diagnostics of files javac never parsed, by code.
    pub unjudged: KeyCounts,
    /// Vlie's diagnostics with no compiler counterpart, by code.
    pub no_counterpart: KeyCounts,
    /// Vlie's diagnostics that name a file outside their example, by code.
    pub unplaced: KeyCounts,
    /// javac's diagnostics outside the comparison, by key.
    pub outside_comparison: KeyCounts,
    /// Each tool run that left no verdict. Its example enters no figure and
    /// no result (REQ-9701).
    pub failed_runs: Vec<FailedRun>,
    pub results: Vec<ExampleReport>,
}

/// Aggregates individual example reports into the top-level report.
pub fn tally_report(
    javac: &str,
    examples: usize,
    skipped: BTreeMap<String, String>,
    failed_runs: Vec<FailedRun>,
    results: Vec<ExampleReport>,
) -> Report {
    let mut report = Report {
        javac: javac.to_string(),
        examples,
        skipped,
        keys: BTreeMap::new(),
        level_agree: 0,
        level_false_positive: 0,
        level_false_negative: 0,
        warning_only_lines_with_vlie_error: 0,
        vlie_only: KeyCounts::new(),
        unjudged: KeyCounts::new(),
        no_counterpart: KeyCounts::new(),
        unplaced: KeyCounts::new(),
        outside_comparison: KeyCounts::new(),
        failed_runs,
        results: Vec::new(),
    };
    for result in results {
        for line in &result.lines {
            let tally = report.keys.entry(line.key.clone()).or_default();
            *tally.verdicts.entry(line.verdict).or_default() += 1;
            tally.examples.insert(result.name.clone());
            match line.level_verdict {
                Some(LevelVerdict::Agree) => report.level_agree += 1,
                Some(LevelVerdict::FalsePositive) => report.level_false_positive += 1,
                Some(LevelVerdict::FalseNegative) => report.level_false_negative += 1,
                None => {}
            }
        }
        report.warning_only_lines_with_vlie_error += result.warning_only_error_lines.len();
        for (total, keys) in [
            (&mut report.vlie_only, &result.vlie_only),
            (&mut report.unjudged, &result.unjudged),
            (&mut report.no_counterpart, &result.no_counterpart),
            (&mut report.unplaced, &result.unplaced),
            (&mut report.outside_comparison, &result.outside_comparison),
        ] {
            for key in keys {
                count(total, key.clone());
            }
        }
        report.results.push(result);
    }
    report
}

/// The diagnostics of one tool by the line they are on.
type ByLine<'a> = FxHashMap<(&'a str, u32), Vec<&'a ToolDiagnostic>>;

fn by_line<'a>(diagnostics: &[&'a ToolDiagnostic]) -> ByLine<'a> {
    let mut lines = ByLine::default();
    for d in diagnostics {
        lines.entry(place(&d.file, d.line)).or_default().push(d);
    }
    lines
}

/// Where a diagnostic at `line` of `file` is. Line 0 is no position but a
/// compilation as a whole, whatever file each tool names for it (REQ-9998).
fn place(file: &str, line: u32) -> (&str, u32) {
    if line == 0 { ("", 0) } else { (file, line) }
}

/// The key without javac's level prefix, as `cant.resolve`.
fn bare_key(key: &str) -> &str {
    key.strip_prefix("compiler.err.")
        .or_else(|| key.strip_prefix("compiler.warn."))
        .unwrap_or(key)
}

/// Pairs javac's diagnostics with Vlie's by file, line, position, and level.
///
/// A javac key outside the comparison and a Vlie code with no compiler
/// counterpart are listed apart and pair with nothing (REQ-9745).
pub fn pair(
    example: &Example,
    compiler: &[ToolDiagnostic],
    ours: &[ToolDiagnostic],
    key_map: &KeyMap,
    judged_files: bool,
) -> ExampleReport {
    let reported: BTreeSet<&str> = compiler.iter().map(|d| bare_key(&d.key)).collect();
    let (compiler, outside): (Vec<&ToolDiagnostic>, Vec<&ToolDiagnostic>) = compiler
        .iter()
        .partition(|d| KeyMap::outside_comparison(&d.key).is_none());
    let (no_counterpart, ours): (Vec<&ToolDiagnostic>, Vec<&ToolDiagnostic>) =
        ours.iter().partition(|o| key_map.is_vlie_only(&o.key));
    let pairing = Pairing {
        compiler_lines: by_line(&compiler),
        our_lines: by_line(&ours),
        compiler,
        ours,
        key_map,
    };
    let warning_only_with_error = pairing.warning_lines_with_an_error();

    let mut lines = Vec::new();
    for d in &pairing.compiler {
        let (verdict, candidates) = pairing.judge(d);
        let level_verdict = classify_line_level(d, verdict, &candidates, &warning_only_with_error);
        let mut vlie: Vec<String> = pairing.ours_beside(d).map(|o| o.key.clone()).collect();
        vlie.sort();
        vlie.dedup();
        lines.push(Line {
            file: d.file.clone(),
            line: d.line,
            key: bare_key(&d.key).to_string(),
            level: d.level,
            fragment: d.fragment.clone(),
            verdict,
            level_verdict,
            vlie,
        });
    }

    let (unjudged, vlie_only): (Vec<&ToolDiagnostic>, Vec<&ToolDiagnostic>) = pairing
        .ours
        .iter()
        .filter(|o| !pairing.answers_a_line(o))
        .partition(|o| !judged_files && !o.file.is_empty() && o.line != 0);
    let keys = |diagnostics: &[&ToolDiagnostic]| -> Vec<String> {
        diagnostics.iter().map(|d| d.key.clone()).collect()
    };

    ExampleReport {
        name: example.name.clone(),
        declared: example.keys.iter().cloned().collect(),
        not_reported: example
            .keys
            .iter()
            .filter(|key| !reported.contains(key.as_str()))
            .cloned()
            .collect(),
        setup_failure: None,
        type_capture_error: None,
        type_capture_notes: Vec::new(),
        inferred_types: Vec::new(),
        lines,
        warning_only_error_lines: warning_only_with_error
            .iter()
            .map(|(file, line)| format!("{file}:{line}"))
            .collect(),
        vlie_only: keys(&vlie_only),
        unjudged: keys(&unjudged),
        no_counterpart: keys(&no_counterpart),
        unplaced: Vec::new(),
        outside_comparison: keys(&outside),
    }
}

/// The diagnostics of one example that the comparison judges.
struct Pairing<'a> {
    compiler: Vec<&'a ToolDiagnostic>,
    ours: Vec<&'a ToolDiagnostic>,
    compiler_lines: ByLine<'a>,
    our_lines: ByLine<'a>,
    key_map: &'a KeyMap,
}

impl<'a> Pairing<'a> {
    /// Whether a descriptor names the key of javac's diagnostic `c` for `code`.
    fn claims(&self, c: &ToolDiagnostic, code: &str) -> bool {
        self.key_map
            .codes_of(c)
            .is_some_and(|codes| codes.iter().any(|k| k == code))
    }

    /// Vlie's diagnostics on the line of javac's diagnostic `d`.
    fn ours_beside<'s>(
        &'s self,
        d: &'s ToolDiagnostic,
    ) -> impl Iterator<Item = &'a ToolDiagnostic> + 's {
        let here = self.our_lines.get(&place(&d.file, d.line));
        here.into_iter().flatten().copied()
    }

    /// javac's other diagnostics on the line of its diagnostic `d`.
    fn compiler_beside<'d>(
        &'d self,
        d: &'d ToolDiagnostic,
    ) -> impl Iterator<Item = &'a ToolDiagnostic> + 'd {
        let here = self.compiler_lines.get(&place(&d.file, d.line));
        here.into_iter()
            .flatten()
            .copied()
            .filter(move |c| !std::ptr::eq(*c, d))
    }

    /// Every distinct source line where javac reports at least one warning and
    /// no error, yet Vlie reports an error, whatever else pairs there.
    fn warning_lines_with_an_error(&self) -> BTreeSet<(&'a str, u32)> {
        let has_error = |here: &[&ToolDiagnostic]| here.iter().any(|d| d.level == Level::Error);
        self.compiler_lines
            .iter()
            .filter(|(at, here)| at.1 != 0 && !has_error(here))
            .filter(|(at, _)| self.our_lines.get(at).is_some_and(|ours| has_error(ours)))
            .map(|(at, _)| *at)
            .collect()
    }

    /// What Vlie reports for javac's diagnostic `d`, and the Vlie diagnostics
    /// that decide it.
    fn judge(&self, d: &ToolDiagnostic) -> (Verdict, Vec<&'a ToolDiagnostic>) {
        let Some(codes) = self.key_map.codes_of(d) else {
            let here: Vec<_> = self.ours_beside(d).collect();
            return if d.line == 0 || here.is_empty() {
                (Verdict::NoCode, Vec::new())
            } else {
                (Verdict::WrongCode, here)
            };
        };
        if d.line == 0 {
            // A diagnostic of the compilation as a whole is answered by its
            // code, wherever Vlie places it.
            let matched: Vec<_> = self
                .ours
                .iter()
                .copied()
                .filter(|o| codes.contains(&o.key))
                .collect();
            return if matched.is_empty() {
                (Verdict::Missed, matched)
            } else {
                (Verdict::Match, matched)
            };
        }
        let mapped: Vec<_> = self
            .ours_beside(d)
            .filter(|o| codes.contains(&o.key))
            .collect();
        let marks = |o: &ToolDiagnostic, c: &ToolDiagnostic| {
            o.marks((c.line, c.column)) && self.claims(c, &o.key)
        };

        let at_position: Vec<_> = mapped
            .iter()
            .copied()
            .filter(|o| o.marks((d.line, d.column)))
            .collect();
        if !at_position.is_empty() {
            return (Verdict::Match, at_position);
        }
        // A code whose descriptor names two javac keys answers javac's
        // diagnostic of the other key on the line, where javac follows one
        // error with a second that a Vlie diagnostic doesn't repeat, such as
        // `illegal.qual.not.icls` after `qualified.new.of.static.class`.
        let following: Vec<_> = mapped
            .iter()
            .copied()
            .filter(|o| {
                self.compiler_beside(d)
                    .any(|c| c.key != d.key && marks(o, c))
            })
            .collect();
        if !following.is_empty() {
            return (Verdict::Match, following);
        }
        // A related location answers a distinct location key when its primary
        // diagnostic answers another key at its own position.
        let related: Vec<_> = self
            .ours
            .iter()
            .copied()
            .filter(|o| codes.contains(&o.key))
            .filter(|o| {
                o.related
                    .iter()
                    .any(|r| r.marks(&d.file, (d.line, d.column)))
            })
            .filter(|o| {
                self.compiler
                    .iter()
                    .any(|c| c.key != d.key && c.file == o.file && marks(o, c))
            })
            .collect();
        if !related.is_empty() {
            return (Verdict::Match, related);
        }
        // A diagnostic of a matching code that marks another javac diagnostic
        // of its codes on the line answers that one, so this one is missed,
        // not misplaced: javac reported two there and Vlie one.
        let misplaced: Vec<_> = mapped
            .iter()
            .copied()
            .filter(|o| !self.compiler_beside(d).any(|c| marks(o, c)))
            .collect();
        if !misplaced.is_empty() {
            return (Verdict::Misplaced, misplaced);
        }
        let here: Vec<_> = self.ours_beside(d).collect();
        if mapped.is_empty() && !here.is_empty() {
            (Verdict::WrongCode, here)
        } else {
            (Verdict::Missed, Vec::new())
        }
    }

    /// Whether javac reports on the line of Vlie's diagnostic `o`, or reports
    /// a key of its code for the compilation as a whole.
    fn answers_a_line(&self, o: &ToolDiagnostic) -> bool {
        let whole = self.compiler_lines.get(&("", 0)).into_iter().flatten();
        (o.line != 0 && self.compiler_lines.contains_key(&(o.file.as_str(), o.line)))
            || whole.copied().any(|c| self.claims(c, &o.key))
    }
}

/// Evaluates the severity verdict for one javac diagnostic using its exact
/// positional counterpart candidates and the independent warning-only
/// source-line check (`REQ-9747`).
///
/// - On a non-zero warning-only source line where Vlie reports any error,
///   every javac warning on that line is `FalsePositive` regardless of
///   whether a matching warning is also present or the key was missed.
/// - For `Match` / `Misplaced` (including line-0 matches and related
///   locations), compares `d.level` against the exact counterpart candidates
///   returned by pairing, preferring an agreeing level only when no
///   warning-only line error applies.
/// - For `WrongCode` on a non-zero line, compares `d.level` against the
///   highest Vlie severity on that line.
/// - For `Missed` / `NoCode` outside a warning-only error line, returns
///   `None`.
fn classify_line_level(
    d: &ToolDiagnostic,
    verdict: Verdict,
    candidates: &[&ToolDiagnostic],
    warning_only_with_error: &BTreeSet<(&str, u32)>,
) -> Option<LevelVerdict> {
    if d.line != 0
        && d.level == Level::Warning
        && warning_only_with_error.contains(&(d.file.as_str(), d.line))
    {
        return Some(LevelVerdict::FalsePositive);
    }
    if candidates.is_empty() {
        return None;
    }
    let highest_vlie = if candidates.iter().any(|o| o.level == Level::Error) {
        Level::Error
    } else {
        Level::Warning
    };
    let vlie_level = match verdict {
        Verdict::WrongCode => highest_vlie,
        Verdict::Match | Verdict::Misplaced => {
            if candidates.iter().any(|o| o.level == d.level) {
                d.level
            } else {
                highest_vlie
            }
        }
        Verdict::Missed | Verdict::NoCode => return None,
    };
    Some(LevelVerdict::compare(d.level, vlie_level))
}

