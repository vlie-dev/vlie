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

use serde::Serialize;

use super::Example;
use crate::oracle::KeyMap;
use crate::oracle::keymap::ToolCodes;
use crate::oracle::parse::{Level, ToolDiagnostic};
use crate::oracle::report::{FileTypeComparison, LevelVerdict};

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
    pub(crate) vlie_only: BTreeMap<String, usize>,
    /// Vlie's diagnostics of files javac never parsed, by code.
    pub(crate) unjudged: BTreeMap<String, usize>,
    pub(crate) results: Vec<ExampleReport>,
}

/// Aggregates individual example reports into the top-level report.
pub(crate) fn tally_report(
    javac: &str,
    examples: usize,
    skipped: BTreeMap<String, String>,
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
        vlie_only: BTreeMap::new(),
        unjudged: BTreeMap::new(),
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
        for code in &result.vlie_only {
            *report.vlie_only.entry(code.clone()).or_default() += 1;
        }
        for code in &result.unjudged {
            *report.unjudged.entry(code.clone()).or_default() += 1;
        }
        report.results.push(result);
    }
    report
}

/// Pairs javac's diagnostics with Vlie's by file, line, position, and level.
pub(crate) fn pair(
    example: &Example,
    compiler: &[ToolDiagnostic],
    ours: &[ToolDiagnostic],
    key_map: &KeyMap,
    judged_files: bool,
) -> ExampleReport {
    // Line 0 is no position: javac's diagnostic of a compilation as a whole,
    // which pairs with Vlie's of the module whatever file each names
    // (REQ-9998).
    let same_place =
        |o: &ToolDiagnostic, file: &str, line: u32| o.line == line && (line == 0 || o.file == file);
    let at = |file: &str, line: u32| -> Vec<String> {
        let mut codes: Vec<String> = ours
            .iter()
            .filter(|d| same_place(d, file, line))
            .map(|d| d.key.clone())
            .collect();
        codes.sort();
        codes.dedup();
        codes
    };

    // Independent warning-only source-line check: every distinct non-zero
    // (file, line) where javac reports at least one warning and zero errors,
    // yet Vlie reports at least one error.
    let mut compiler_error_lines: BTreeSet<(&str, u32)> = BTreeSet::new();
    let mut compiler_warning_lines: BTreeSet<(&str, u32)> = BTreeSet::new();
    for c in compiler {
        if c.line == 0 {
            continue;
        }
        match c.level {
            Level::Error => {
                compiler_error_lines.insert((c.file.as_str(), c.line));
            }
            Level::Warning => {
                compiler_warning_lines.insert((c.file.as_str(), c.line));
            }
        }
    }
    let warning_only_with_error: BTreeSet<(&str, u32)> = compiler_warning_lines
        .difference(&compiler_error_lines)
        .copied()
        .filter(|&(file, line)| {
            ours.iter()
                .any(|o| o.line == line && o.file == file && o.level == Level::Error)
        })
        .collect();

    let mut lines = Vec::new();
    let mut reported = BTreeSet::new();
    for d in compiler {
        let bare = d
            .key
            .strip_prefix("compiler.err.")
            .or_else(|| d.key.strip_prefix("compiler.warn."))
            .unwrap_or(&d.key)
            .to_string();
        reported.insert(bare.clone());
        let vlie = at(&d.file, d.line);
        let codes = key_map.codes_of(d);

        // A diagnostic of a matching code that marks another javac
        // diagnostic of its codes on the line answers that one, so this one
        // is missed, not misplaced: javac reported two there and Vlie one.
        let answers_another = |o: &ToolDiagnostic| {
            compiler.iter().any(|c| {
                !std::ptr::eq(c, d)
                    && c.file == d.file
                    && c.line == d.line
                    && o.marks((c.line, c.column))
                    && key_map
                        .codes_of(c)
                        .is_some_and(|other| other.contains(&o.key))
            })
        };

        let (verdict, candidates): (Verdict, Vec<&ToolDiagnostic>) = match codes {
            Some(codes) if d.line == 0 => {
                let matched: Vec<&ToolDiagnostic> =
                    ours.iter().filter(|o| codes.contains(&o.key)).collect();
                if !matched.is_empty() {
                    (Verdict::Match, matched)
                } else {
                    (Verdict::Missed, Vec::new())
                }
            }
            Some(codes) => {
                let mark_matches: Vec<&ToolDiagnostic> = ours
                    .iter()
                    .filter(|o| {
                        o.file == d.file
                            && o.line == d.line
                            && codes.contains(&o.key)
                            && o.marks((d.line, d.column))
                    })
                    .collect();
                if !mark_matches.is_empty() {
                    (Verdict::Match, mark_matches)
                } else {
                    // A code whose descriptor names two javac keys answers
                    // javac's diagnostic of the other key on the line, where
                    // javac follows one error with a second that a Vlie
                    // diagnostic doesn't repeat, such as `illegal.qual.not.icls`
                    // after `qualified.new.of.static.class`.
                    let follow_matches: Vec<&ToolDiagnostic> = ours
                        .iter()
                        .filter(|o| {
                            o.file == d.file
                                && o.line == d.line
                                && codes.contains(&o.key)
                                && compiler.iter().any(|c| {
                                    !std::ptr::eq(c, d)
                                        && c.file == d.file
                                        && c.line == d.line
                                        && c.key != d.key
                                        && o.marks((c.line, c.column))
                                        && key_map
                                            .codes_of(c)
                                            .is_some_and(|other| other.contains(&o.key))
                                })
                        })
                        .collect();
                    if !follow_matches.is_empty() {
                        (Verdict::Match, follow_matches)
                    } else {
                        // A related location answers a distinct location key
                        // when its primary diagnostic answers another key at
                        // its own position.
                        let related_matches: Vec<&ToolDiagnostic> = ours
                            .iter()
                            .filter(|o| {
                                codes.contains(&o.key)
                                    && o.related
                                        .iter()
                                        .any(|r| r.marks(&d.file, (d.line, d.column)))
                                    && compiler.iter().any(|c| {
                                        c.key != d.key
                                            && c.file == o.file
                                            && o.marks((c.line, c.column))
                                            && key_map
                                                .codes_of(c)
                                                .is_some_and(|other| other.contains(&o.key))
                                    })
                            })
                            .collect();
                        if !related_matches.is_empty() {
                            (Verdict::Match, related_matches)
                        } else {
                            let misplaced_matches: Vec<&ToolDiagnostic> = ours
                                .iter()
                                .filter(|o| {
                                    o.file == d.file
                                        && o.line == d.line
                                        && codes.contains(&o.key)
                                        && !answers_another(o)
                                })
                                .collect();
                            if !misplaced_matches.is_empty() {
                                (Verdict::Misplaced, misplaced_matches)
                            } else if vlie.iter().any(|c| codes.contains(c)) {
                                (Verdict::Missed, Vec::new())
                            } else if !vlie.is_empty() {
                                let wrong_code: Vec<&ToolDiagnostic> = ours
                                    .iter()
                                    .filter(|o| o.file == d.file && o.line == d.line)
                                    .collect();
                                (Verdict::WrongCode, wrong_code)
                            } else {
                                (Verdict::Missed, Vec::new())
                            }
                        }
                    }
                }
            }
            None => {
                if !vlie.is_empty() && d.line != 0 {
                    let wrong_code: Vec<&ToolDiagnostic> = ours
                        .iter()
                        .filter(|o| o.file == d.file && o.line == d.line)
                        .collect();
                    (Verdict::WrongCode, wrong_code)
                } else {
                    (Verdict::NoCode, Vec::new())
                }
            }
        };

        let level_verdict = classify_line_level(d, verdict, &candidates, &warning_only_with_error);
        lines.push(Line {
            file: d.file.clone(),
            line: d.line,
            key: bare,
            level: d.level,
            fragment: d.fragment.clone(),
            verdict,
            level_verdict,
            vlie,
        });
    }

    let warning_only_error_lines: Vec<String> = warning_only_with_error
        .into_iter()
        .map(|(file, line)| format!("{file}:{line}"))
        .collect();

    let (unjudged, vlie_only): (Vec<&ToolDiagnostic>, Vec<&ToolDiagnostic>) = ours
        .iter()
        .filter(|o| {
            !compiler.iter().any(|c| {
                same_place(o, &c.file, c.line)
                    || (c.line == 0
                        && key_map
                            .codes_of(c)
                            .is_some_and(|codes| codes.contains(&o.key)))
            })
        })
        .partition(|o| !judged_files && !o.file.is_empty() && o.line != 0);

    ExampleReport {
        name: example.name.clone(),
        declared: example.keys.iter().cloned().collect(),
        not_reported: example.keys.difference(&reported).cloned().collect(),
        setup_failure: None,
        type_capture_error: None,
        type_capture_notes: Vec::new(),
        inferred_types: Vec::new(),
        lines,
        warning_only_error_lines,
        vlie_only: vlie_only.iter().map(|o| o.key.clone()).collect(),
        unjudged: unjudged.iter().map(|o| o.key.clone()).collect(),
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
        let agg = tally_report("25.0.5", 1, BTreeMap::new(), vec![r1]);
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
