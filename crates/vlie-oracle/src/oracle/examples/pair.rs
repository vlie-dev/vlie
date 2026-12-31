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
pub(crate) enum Verdict {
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
pub(crate) struct Line {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) key: String,
    pub(crate) level: Level,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fragment: Option<String>,
    pub(crate) verdict: Verdict,
    /// `agree`, `false_positive` (javac warns, Vlie errors), or
    /// `false_negative` (javac errors, Vlie warns) when a counterpart or a
    /// warning-only source-line Vlie error applies; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) level_verdict: Option<LevelVerdict>,
    pub(crate) vlie: Vec<String>,
}

/// One example's comparison.
#[derive(Debug, Serialize)]
pub(crate) struct ExampleReport {
    pub(crate) name: String,
    /// The keys the example's comments name.
    pub(crate) declared: Vec<String>,
    /// Declared keys javac didn't report, which say the comparison compiled
    /// the example otherwise than javac's test does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) not_reported: Vec<String>,
    /// A step before the comparison that javac failed, such as compiling a
    /// processor, with its output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) setup_failure: Option<String>,
    /// Attribution failures are independent of the diagnostic verdict.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) type_capture_error: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) type_capture_notes: Vec<String>,
    pub(crate) inferred_types: Vec<FileTypeComparison>,
    pub(crate) lines: Vec<Line>,
    /// Distinct non-zero source lines (`<file>:<line>`) where javac reports
    /// only warnings (no error) and Vlie reports at least one error.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) warning_only_error_lines: Vec<String>,
    /// Vlie's diagnostics on lines javac reports nothing on.
    pub(crate) vlie_only: Vec<String>,
    /// Vlie's diagnostics of files javac never parsed, because it stopped
    /// at its options, which no javac line judges (ADR-0590).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) unjudged: Vec<String>,
    /// Vlie's diagnostics whose code declares no compiler counterpart, which
    /// no javac line judges (REQ-9745).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) no_counterpart: Vec<String>,
    /// Vlie's diagnostics that name a file outside the example.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) unplaced: Vec<String>,
    /// javac's diagnostics whose key is outside the comparison
    /// (`KeyMap::outside_comparison`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) outside_comparison: Vec<String>,
}

/// Per key, how many javac diagnostics with it got each verdict.
#[derive(Debug, Default, Serialize)]
pub(crate) struct KeyTally {
    pub(crate) verdicts: BTreeMap<Verdict, usize>,
    pub(crate) examples: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Report {
    pub(crate) javac: String,
    pub(crate) examples: usize,
    pub(crate) skipped: BTreeMap<String, String>,
    pub(crate) keys: BTreeMap<String, KeyTally>,
    /// Per-diagnostic level verdicts across all compared javac diagnostics.
    pub(crate) level_agree: usize,
    /// Per-diagnostic level false positives (javac warns, Vlie errors).
    pub(crate) level_false_positive: usize,
    /// Per-diagnostic level false negatives (javac errors, Vlie warns).
    pub(crate) level_false_negative: usize,
    /// Distinct non-zero warning-only source lines carrying a Vlie error.
    pub(crate) warning_only_lines_with_vlie_error: usize,
    pub(crate) vlie_only: KeyCounts,
    /// Vlie's diagnostics of files javac never parsed, by code.
    pub(crate) unjudged: KeyCounts,
    /// Vlie's diagnostics with no compiler counterpart, by code.
    pub(crate) no_counterpart: KeyCounts,
    /// Vlie's diagnostics that name a file outside their example, by code.
    pub(crate) unplaced: KeyCounts,
    /// javac's diagnostics outside the comparison, by key.
    pub(crate) outside_comparison: KeyCounts,
    /// Each tool run that left no verdict. Its example enters no figure and
    /// no result (REQ-9701).
    pub(crate) failed_runs: Vec<FailedRun>,
    pub(crate) results: Vec<ExampleReport>,
}

/// Aggregates individual example reports into the top-level report.
pub(crate) fn tally_report(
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
pub(crate) fn pair(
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
        let has_error =
            |here: &[&ToolDiagnostic]| here.iter().any(|d| d.level == Level::Error);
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::oracle::parse::{Related, Span};

    fn example(name: &str, keys: &[&str]) -> Example {
        Example {
            name: name.into(),
            root: PathBuf::new(),
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: keys.iter().map(|k| k.to_string()).collect(),
            options: Vec::new(),
            run: Vec::new(),
        }
    }

    fn diag(
        file: &str,
        line: u32,
        column: u32,
        key: &str,
        level: Level,
        end: Option<(u32, u32)>,
    ) -> ToolDiagnostic {
        let mut d = ToolDiagnostic::new(file.into(), line, column, key.into(), level);
        d.span = end.map(|end| Span {
            end,
            reported: None,
        });
        d
    }

    /// Two javac diagnostics of one key on a line, and a Vlie diagnostic at
    /// each position: each pairs with its own.
    #[test]
    fn two_diagnostics_of_one_key_on_a_line_pair_by_position() {
        let map = KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]);
        let report = pair(
            &example("KindnameRecord", &["already.defined"]),
            &[
                diag(
                    "A.java",
                    1,
                    21,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    1,
                    10,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
            ],
            &[
                diag("A.java", 1, 21, "J05014", Level::Error, Some((1, 22))),
                diag("A.java", 1, 10, "J05014", Level::Error, Some((1, 11))),
            ],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match]);
        assert!(report.vlie_only.is_empty());
    }

    /// javac reports a warning's location as a diagnostic of another key;
    /// Vlie's related location there answers it, and an unanswered location
    /// stays missed.
    #[test]
    fn a_related_location_answers_javacs_location_diagnostic() {
        let map = KeyMap::from_entries(
            &[
                ("possible.this.escape", &["J24011"]),
                ("possible.this.escape.location", &["J24011"]),
            ],
            &[],
            &[],
        );
        let mut ours = diag("A.java", 9, 20, "J24011", Level::Warning, Some((9, 22)));
        ours.related.push(Related {
            file: "A.java".into(),
            start: (13, 9),
            end: (13, 24),
        });
        let report = pair(
            &example("ThisEscape", &["possible.this.escape"]),
            &[
                diag(
                    "A.java",
                    9,
                    20,
                    "compiler.warn.possible.this.escape",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    13,
                    22,
                    "compiler.warn.possible.this.escape.location",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    17,
                    22,
                    "compiler.warn.possible.this.escape.location",
                    Level::Warning,
                    None,
                ),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match, Verdict::Missed]);
    }

    /// A related location never answers a second diagnostic of the key its
    /// own diagnostic answers, which needs a Vlie diagnostic of its own.
    #[test]
    fn a_related_location_does_not_answer_the_same_key() {
        let map = KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]);
        let mut ours = diag("A.java", 1, 21, "J05014", Level::Error, Some((1, 22)));
        ours.related.push(Related {
            file: "A.java".into(),
            start: (1, 10),
            end: (1, 11),
        });
        let report = pair(
            &example("KindnameRecord", &["already.defined"]),
            &[
                diag(
                    "A.java",
                    1,
                    21,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    1,
                    10,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Missed]);
    }

    /// REQ-9998: javac's diagnostic with no position pairs with Vlie's
    /// compilation-level diagnostic of a code naming its key, whatever file
    /// each names, and the Vlie one is then no Vlie-only line.
    #[test]
    fn a_position_less_javac_line_pairs_with_a_compilation_diagnostic() {
        let ex = example("UnsupportedEncoding", &["unsupported.encoding"]);
        let javac = [diag(
            "A.java",
            0,
            0,
            "compiler.err.unsupported.encoding",
            Level::Error,
            None,
        )];
        let ours = diag(".vlie/project.json", 0, 0, "J33001", Level::Error, None);
        let report = pair(&ex, &javac, &[ours], &KeyMap::from_descriptors(), true);
        assert_eq!(report.lines[0].verdict, Verdict::Match);
        assert_eq!(report.lines[0].level_verdict, Some(LevelVerdict::Agree));
        assert!(report.vlie_only.is_empty());
    }

    /// A key that says nothing of the source is compared in no mode.
    #[test]
    fn a_key_outside_the_comparison_is_no_example_line() {
        let javac = [diag(
            "",
            0,
            0,
            "compiler.warn.incubating.modules",
            Level::Warning,
            None,
        )];
        let report = pair(
            &example("IncubatingModules", &["incubating.modules"]),
            &javac,
            &[],
            &KeyMap::from_descriptors(),
            true,
        );
        assert!(report.lines.is_empty(), "{:?}", report.lines);
        assert!(report.not_reported.is_empty());
    }

    /// REQ-9745: no compiler confirms or refutes a code without a
    /// counterpart, so it is no wrong code on javac's line and no Vlie-only
    /// line.
    #[test]
    fn a_code_without_a_counterpart_changes_no_example_figure() {
        let map = KeyMap::from_entries(&[("cant.resolve", &["J06001"])], &[], &["J47001"]);
        let report = pair(
            &example("CantResolve", &["cant.resolve"]),
            &[diag(
                "A.java",
                1,
                1,
                "compiler.err.cant.resolve",
                Level::Error,
                None,
            )],
            &[
                diag("A.java", 1, 1, "J47001", Level::Warning, None),
                diag("A.java", 9, 1, "J47001", Level::Warning, None),
            ],
            &map,
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Missed);
        assert!(report.vlie_only.is_empty(), "{:?}", report.vlie_only);
    }

    /// Line 0 is no place two diagnostics share, so javac's position-less
    /// diagnostic of one key answers no Vlie diagnostic of another.
    #[test]
    fn a_position_less_diagnostic_answers_only_codes_of_its_key() {
        let javac = [diag(
            "",
            0,
            0,
            "compiler.err.unsupported.encoding",
            Level::Error,
            None,
        )];
        let unrelated = diag(".vlie/project.json", 0, 0, "J33002", Level::Error, None);
        let report = pair(
            &example("UnsupportedEncoding", &["unsupported.encoding"]),
            &javac,
            &[unrelated],
            &KeyMap::from_descriptors(),
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Missed);
        assert_eq!(report.vlie_only, ["J33002"]);
    }

    /// A code naming two javac keys, javac reporting both on a line and one
    /// Vlie diagnostic marking the first: the code answers the second too.
    #[test]
    fn a_code_naming_two_keys_answers_javacs_second_diagnostic_on_a_line() {
        let map = KeyMap::from_entries(
            &[
                ("qualified.new.of.static.class", &["J07004"]),
                ("illegal.qual.not.icls", &["J07004"]),
            ],
            &[],
            &[],
        );
        let ex = example(
            "Qualified.java",
            &["qualified.new.of.static.class", "illegal.qual.not.icls"],
        );
        let ours = diag("A.java", 1, 11, "J07004", Level::Error, Some((1, 12)));
        let report = pair(
            &ex,
            &[
                diag(
                    "A.java",
                    1,
                    11,
                    "compiler.err.qualified.new.of.static.class",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    1,
                    21,
                    "compiler.err.illegal.qual.not.icls",
                    Level::Error,
                    None,
                ),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match]);
    }

    /// Two javac diagnostics of one code on a line, and one Vlie diagnostic
    /// marking the first: the second is missed, not misplaced.
    #[test]
    fn a_second_javac_diagnostic_on_a_line_is_missed() {
        let map = KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]);
        let ex = example("Twice.java", &["already.defined"]);
        let ours = diag("A.java", 1, 21, "J05014", Level::Error, Some((1, 22)));
        let report = pair(
            &ex,
            &[
                diag(
                    "A.java",
                    1,
                    21,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    1,
                    10,
                    "compiler.err.already.defined",
                    Level::Error,
                    None,
                ),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Missed]);
    }

    #[test]
    fn a_line_pairs_by_the_key_its_codes_name() {
        let map = KeyMap::from_entries(&[("cant.resolve", &["J06001"])], &[], &[]);
        let ex = example("CantResolve.java", &["cant.resolve"]);
        let report = pair(
            &ex,
            &[
                diag(
                    "A.java",
                    1,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    2,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    3,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
                diag("A.java", 4, 1, "compiler.err.not.stmt", Level::Error, None),
            ],
            &[
                diag("A.java", 1, 1, "J06001", Level::Error, None),
                diag("A.java", 2, 1, "J01001", Level::Error, None),
                diag("A.java", 9, 1, "J01001", Level::Error, None),
            ],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(
            verdicts,
            [
                Verdict::Match,
                Verdict::WrongCode,
                Verdict::Missed,
                Verdict::NoCode
            ]
        );
        assert_eq!(report.vlie_only, ["J01001"]);
        assert!(report.not_reported.is_empty());
    }

    #[test]
    fn warning_only_line_with_matching_warning_and_vlie_error_is_false_positive() {
        let map = KeyMap::from_entries(
            &[("empty.if", &["J29001"]), ("cant.resolve", &["J06001"])],
            &[],
            &[],
        );
        let report = pair(
            &example("MixedWarningLine", &["empty.if"]),
            &[diag(
                "A.java",
                5,
                10,
                "compiler.warn.empty.if",
                Level::Warning,
                None,
            )],
            &[
                diag("A.java", 5, 10, "J29001", Level::Warning, Some((5, 12))),
                diag("A.java", 5, 15, "J06001", Level::Error, Some((5, 20))),
            ],
            &map,
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Match);
        assert_eq!(
            report.lines[0].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
        assert_eq!(report.warning_only_error_lines, ["A.java:5"]);
    }

    #[test]
    fn same_key_multiple_positions_use_exact_positional_counterpart_level() {
        let map = KeyMap::from_entries(
            &[
                ("raw.class.use", &["J09010"]),
                ("cant.resolve", &["J06001"]),
            ],
            &[],
            &[],
        );
        // Line 2 also has a javac error so it is NOT a warning-only line;
        // the two raw.class.use warnings at col 10 and col 25 must each be
        // judged by the Vlie diagnostic at their own position.
        let report = pair(
            &example("MultiPos", &["raw.class.use"]),
            &[
                diag(
                    "A.java",
                    2,
                    10,
                    "compiler.warn.raw.class.use",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    2,
                    25,
                    "compiler.warn.raw.class.use",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    2,
                    40,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
            ],
            &[
                diag("A.java", 2, 10, "J09010", Level::Error, Some((2, 14))),
                diag("A.java", 2, 25, "J09010", Level::Warning, Some((2, 29))),
                diag("A.java", 2, 40, "J06001", Level::Error, Some((2, 45))),
            ],
            &map,
            true,
        );
        let levels: Vec<Option<LevelVerdict>> =
            report.lines.iter().map(|l| l.level_verdict).collect();
        assert_eq!(
            levels,
            [
                Some(LevelVerdict::FalsePositive),
                Some(LevelVerdict::Agree),
                Some(LevelVerdict::Agree),
            ]
        );
        assert!(report.warning_only_error_lines.is_empty());
    }

    #[test]
    fn related_location_level_comes_from_actual_matched_primary_not_unrelated_diagnostic() {
        let map = KeyMap::from_entries(
            &[
                ("possible.this.escape", &["J24011"]),
                ("possible.this.escape.location", &["J24011"]),
                ("cant.resolve", &["J06001"]),
            ],
            &[],
            &[],
        );
        // Primary J24011 (Error!) marks line 9 and has a related location on
        // line 13. An unrelated J24011 (Warning) at line 1 also has a related
        // location on line 13, but does not mark any javac diagnostic at line 1,
        // so it must NOT conceal the Error level of the actual counterpart.
        let mut actual = diag("A.java", 9, 20, "J24011", Level::Error, Some((9, 22)));
        actual.related.push(Related {
            file: "A.java".into(),
            start: (13, 9),
            end: (13, 24),
        });
        let mut unrelated = diag("A.java", 1, 1, "J24011", Level::Warning, Some((1, 5)));
        unrelated.related.push(Related {
            file: "A.java".into(),
            start: (13, 9),
            end: (13, 24),
        });
        let report = pair(
            &example("RelatedLevel", &["possible.this.escape"]),
            &[
                diag(
                    "A.java",
                    9,
                    20,
                    "compiler.warn.possible.this.escape",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    13,
                    22,
                    "compiler.warn.possible.this.escape.location",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    13,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
            ],
            &[
                actual,
                unrelated,
                diag("A.java", 13, 1, "J06001", Level::Error, Some((13, 4))),
            ],
            &map,
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Match);
        assert_eq!(
            report.lines[0].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
        assert_eq!(report.lines[1].verdict, Verdict::Match);
        assert_eq!(
            report.lines[1].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
    }

    #[test]
    fn missed_warning_on_line_with_vlie_error_reports_false_positive() {
        let map = KeyMap::from_entries(&[("raw.class.use", &["J09010"])], &[], &[]);
        // Two raw.class.use warnings on line 4; only the first is answered by
        // J09010 (Error), so the second is Missed — yet because line 4 is a
        // warning-only line carrying a Vlie error, both report FalsePositive.
        let report = pair(
            &example("MissedWithError", &["raw.class.use"]),
            &[
                diag(
                    "A.java",
                    4,
                    10,
                    "compiler.warn.raw.class.use",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    4,
                    25,
                    "compiler.warn.raw.class.use",
                    Level::Warning,
                    None,
                ),
            ],
            &[diag("A.java", 4, 10, "J09010", Level::Error, Some((4, 14)))],
            &map,
            true,
        );
        assert_eq!(report.lines[0].verdict, Verdict::Match);
        assert_eq!(report.lines[1].verdict, Verdict::Missed);
        assert_eq!(
            report.lines[0].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
        assert_eq!(
            report.lines[1].level_verdict,
            Some(LevelVerdict::FalsePositive)
        );
        assert_eq!(report.warning_only_error_lines, ["A.java:4"]);
    }

    #[test]
    fn wrong_code_fallback_and_line_0_isolation_and_tally_aggregation() {
        let map = KeyMap::from_entries(
            &[
                ("empty.if", &["J29001"]),
                ("cant.resolve", &["J06001"]),
                ("no.java.lang", &["J33003"]),
                ("option.obsolete.source", &["J33005"]),
            ],
            &[],
            &[],
        );
        let r1 = pair(
            &example("Levels", &[]),
            &[
                diag(
                    "A.java",
                    1,
                    1,
                    "compiler.warn.empty.if",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    2,
                    1,
                    "compiler.warn.empty.if",
                    Level::Warning,
                    None,
                ),
                diag(
                    "A.java",
                    3,
                    1,
                    "compiler.err.cant.resolve",
                    Level::Error,
                    None,
                ),
                diag(
                    "A.java",
                    4,
                    1,
                    "compiler.err.unmapped.key",
                    Level::Error,
                    None,
                ),
                diag("", 0, 0, "compiler.err.no.java.lang", Level::Error, None),
                diag(
                    "",
                    0,
                    0,
                    "compiler.warn.option.obsolete.source",
                    Level::Warning,
                    None,
                ),
            ],
            &[
                diag("A.java", 1, 1, "J29001", Level::Warning, None),
                diag("A.java", 2, 1, "J06001", Level::Error, None),
                diag("A.java", 3, 1, "J06001", Level::Warning, None),
                diag("A.java", 4, 1, "J29001", Level::Warning, None),
                diag(".vlie/project.json", 0, 0, "J33003", Level::Error, None),
                diag(".vlie/project.json", 0, 0, "J33005", Level::Warning, None),
            ],
            &map,
            true,
        );
        let got: Vec<(Verdict, Option<LevelVerdict>)> = r1
            .lines
            .iter()
            .map(|l| (l.verdict, l.level_verdict))
            .collect();
        assert_eq!(
            got,
            [
                (Verdict::Match, Some(LevelVerdict::Agree)),
                (Verdict::WrongCode, Some(LevelVerdict::FalsePositive)),
                (Verdict::Match, Some(LevelVerdict::FalseNegative)),
                (Verdict::WrongCode, Some(LevelVerdict::FalseNegative)),
                (Verdict::Match, Some(LevelVerdict::Agree)),
                (Verdict::Match, Some(LevelVerdict::Agree)),
            ]
        );
        let agg = tally_report("25.0.5", 1, BTreeMap::new(), Vec::new(), vec![r1]);
        assert_eq!(agg.level_agree, 3);
        assert_eq!(agg.level_false_positive, 1);
        assert_eq!(agg.level_false_negative, 2);
        assert_eq!(agg.warning_only_lines_with_vlie_error, 1);
        assert_eq!(
            agg.keys["empty.if"].verdicts.get(&Verdict::WrongCode),
            Some(&1)
        );
    }
}
