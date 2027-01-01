// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pairs compiler diagnostics with Vlie diagnostics and builds the oracle
//! report.
//!
//! Each figure in the report names the property it measures (REQ-9700):
//! `acceptance` per file, `position` per line, and `code` and `level` per
//! paired line. Vlie diagnostics whose descriptor declares no compiler
//! counterpart are listed apart and enter no figure, because no compiler can
//! confirm or refute them (REQ-9745).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result};
use rustc_hash::FxHashMap;
use serde::Serialize;
use vlie_fixtures::inferred_types::{TypeComparison, TypeRecord, compare_types};

use super::keymap::{KeyMap, ToolCodes};
use super::parse::{Level, ToolDiagnostic};

/// How many diagnostics have each key.
pub(crate) type KeyCounts = BTreeMap<String, usize>;

/// Counts one more diagnostic of `key`.
pub(crate) fn count(counts: &mut KeyCounts, key: String) {
    *counts.entry(key).or_default() += 1;
}

/// Stream the complete report, including both sets of inferred type records,
/// to `path`, whose directory it creates.
pub(super) fn write_json_report(path: &Path, report: &impl Serialize) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let file =
        std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
    let mut output = BufWriter::new(file);
    serde_json::to_writer_pretty(&mut output, report)
        .with_context(|| format!("writing {}", path.display()))?;
    output
        .flush()
        .with_context(|| format!("writing {}", path.display()))
}

/// What both tools say about one file. A file is accepted when the tool
/// reports no error in it; warnings don't decide acceptance.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FileVerdict {
    pub(crate) file: String,
    pub(crate) compiler_accepts: bool,
    pub(crate) vlie_accepts: bool,
    /// `agree`, `false_positive` or `false_negative`.
    pub(crate) acceptance: &'static str,
}

/// One diagnostic as the report lists it on a line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub(crate) struct Reported {
    /// The compiler key or the Vlie code.
    pub(crate) key: String,
    pub(crate) level: Level,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fragment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<String>,
}

/// The level verdict of one diagnostic or paired line (`REQ-9747`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LevelVerdict {
    Agree,
    /// Compiler warns and Vlie reports an error.
    FalsePositive,
    /// Compiler reports an error and Vlie reports only a warning.
    FalseNegative,
}

impl LevelVerdict {
    pub(crate) fn compare(compiler: Level, vlie: Level) -> Self {
        match (compiler, vlie) {
            (Level::Warning, Level::Error) => Self::FalsePositive,
            (Level::Error, Level::Warning) => Self::FalseNegative,
            _ => Self::Agree,
        }
    }
}

/// The diagnostics both tools report on one line.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LineVerdict {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) compiler: Vec<Reported>,
    pub(crate) vlie: Vec<Reported>,
    /// `paired`, `compiler_only` or `vlie_only`.
    pub(crate) position: &'static str,
    /// `match`, `differ` or `unmapped` for a paired line; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) code: Option<&'static str>,
    /// For a paired line, `agree` when the levels agree, `false_positive`
    /// when the compiler warns and Vlie reports an error, and
    /// `false_negative` when the compiler reports an error and Vlie warns
    /// (REQ-9747). On a warning-only compiler line, any Vlie error produces
    /// `false_positive` regardless of whether a matching warning is also
    /// present; otherwise comparison uses a matching pair when the line has
    /// one (preferring agreeing levels) and each side's highest level when
    /// none matches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) level: Option<LevelVerdict>,
    /// Every Vlie code the line's compiler keys map to, so a key with several
    /// codes shows all of them when the descriptors can't tell them apart.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) candidates: Vec<String>,
}

/// One Vlie diagnostic whose descriptor declares no compiler counterpart.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub(crate) struct VlieOnlyDiagnostic {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) code: String,
    pub(crate) level: Level,
}

/// Counts per property, each labeled with what it measures.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Summary {
    /// Files the compiler accepts. Errors Vlie reports on them form the
    /// false-positive measure, because code that compiles can't show a
    /// missed error (REQ-9705).
    pub(crate) files_compiler_accepts: usize,
    pub(crate) acceptance_agree: usize,
    pub(crate) acceptance_false_positive: usize,
    pub(crate) acceptance_false_negative: usize,
    pub(crate) position_paired: usize,
    pub(crate) position_compiler_only: usize,
    pub(crate) position_vlie_only: usize,
    pub(crate) code_match: usize,
    pub(crate) code_differ: usize,
    pub(crate) code_unmapped: usize,
    pub(crate) level_agree: usize,
    /// Paired lines where the compiler warns and Vlie reports an error.
    pub(crate) level_false_positive: usize,
    /// Paired lines where the compiler reports an error and Vlie warns.
    pub(crate) level_false_negative: usize,
}

/// One tool run that left no verdict: the compiler crashed or exited with an
/// error and no source diagnostic, or Vlie exited abnormally. Its bundle
/// enters no figure (REQ-9701).
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FailedRun {
    /// The test, example, file or module the run covered.
    pub(crate) bundle: String,
    /// `javac`, `kotlinc` or `vlie`.
    pub(crate) tool: &'static str,
    pub(crate) reason: String,
}

/// The diagnostics no line of the comparison holds, by the tool that gave
/// them: each names no compared file, so nothing can pair with it.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Unplaced {
    pub(crate) compiler: KeyCounts,
    pub(crate) vlie: KeyCounts,
}

/// The whole report for one oracle run.
#[derive(Debug, Serialize)]
pub(crate) struct Report {
    /// The compiler versions that produced the verdicts (REQ-9704).
    pub(crate) versions: BTreeMap<String, String>,
    pub(crate) summary: Summary,
    pub(crate) files: Vec<FileVerdict>,
    pub(crate) lines: Vec<LineVerdict>,
    /// Per-file structural type comparisons, including unpaired entries.
    pub(crate) inferred_types: Vec<FileTypeComparison>,
    /// Compiler keys no descriptor names, with how many times each appeared,
    /// so the next counterpart to record is the most frequent one.
    pub(crate) unmapped_keys: KeyCounts,
    /// The compiler diagnostics whose key is outside the comparison for a
    /// recorded reason (`KeyMap::outside_comparison`), which enter no figure.
    pub(crate) outside_comparison: KeyCounts,
    /// The diagnostics that name no compared file, which enter no figure.
    pub(crate) unplaced: Unplaced,
    /// Vlie diagnostics with no compiler counterpart, outside every figure.
    pub(crate) vlie_only: Vec<VlieOnlyDiagnostic>,
    /// Every tool run that left no valid verdict. The figures above count
    /// only the comparisons both tools completed.
    pub(crate) failed_runs: Vec<FailedRun>,
    /// Kotlin compiler tests neither tool ran because the dependencies they
    /// need are unavailable, outside every figure.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) invalid_comparisons: Vec<String>,
    /// How many of the inputs no tool ran on, by the reason.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) skipped: BTreeMap<&'static str, usize>,
}

/// Compares the diagnostics of both tools over the given files.
///
/// `files` lists every analyzed file, so a file with no diagnostic on either
/// side still gets an acceptance verdict. Diagnostics carry the same file
/// names as `files`.
pub(crate) fn compare(
    files: &[String],
    compiler: &[ToolDiagnostic],
    vlie: &[ToolDiagnostic],
    key_map: &KeyMap,
    versions: BTreeMap<String, String>,
) -> Report {
    let (vlie_only, vlie): (Vec<&ToolDiagnostic>, Vec<&ToolDiagnostic>) =
        vlie.iter().partition(|d| key_map.is_vlie_only(&d.key));
    let (compiler, outside): (Vec<&ToolDiagnostic>, Vec<&ToolDiagnostic>) = compiler
        .iter()
        .partition(|d| KeyMap::outside_comparison(&d.key).is_none());
    let mut outside_comparison = KeyCounts::new();
    for diagnostic in outside {
        count(&mut outside_comparison, diagnostic.key.clone());
    }
    let located = related_answers(&compiler, &vlie, key_map);

    let mut lines: BTreeMap<(&str, u32), OnLine> = BTreeMap::new();
    for diagnostic in &compiler {
        let here = lines
            .entry((&diagnostic.file, diagnostic.line))
            .or_default();
        push_reported(&mut here.compiler, diagnostic);
    }
    for diagnostic in vlie.iter().copied().chain(&located) {
        let here = lines
            .entry((&diagnostic.file, diagnostic.line))
            .or_default();
        push_reported(&mut here.vlie, diagnostic);
    }
    let compiler_rejects = files_with_errors(&compiler);
    let vlie_rejects = files_with_errors(&vlie);

    let mut summary = Summary::default();
    let mut file_verdicts = Vec::new();
    for file in files {
        let compiler_accepts = !compiler_rejects.contains(file.as_str());
        let vlie_accepts = !vlie_rejects.contains(file.as_str());
        let acceptance = match (compiler_accepts, vlie_accepts) {
            (true, false) => "false_positive",
            (false, true) => "false_negative",
            _ => "agree",
        };
        match acceptance {
            "false_positive" => summary.acceptance_false_positive += 1,
            "false_negative" => summary.acceptance_false_negative += 1,
            _ => summary.acceptance_agree += 1,
        }
        if compiler_accepts {
            summary.files_compiler_accepts += 1;
        }
        file_verdicts.push(FileVerdict {
            file: file.clone(),
            compiler_accepts,
            vlie_accepts,
            acceptance,
        });
    }

    let mut unmapped_keys = KeyCounts::new();
    for diagnostic in &compiler {
        if key_map.codes_of(diagnostic).is_none() {
            count(&mut unmapped_keys, diagnostic.key.clone());
        }
    }

    let mut line_verdicts = Vec::new();
    for ((file, line), here) in lines {
        let mut verdict = LineVerdict {
            file: file.to_string(),
            line,
            compiler: here.compiler,
            vlie: here.vlie,
            position: "vlie_only",
            code: None,
            level: None,
            candidates: Vec::new(),
        };
        match (verdict.compiler.is_empty(), verdict.vlie.is_empty()) {
            (false, false) => {
                let codes = classify_codes(&verdict.compiler, &verdict.vlie, key_map);
                verdict.position = "paired";
                verdict.code = Some(codes.verdict);
                verdict.level = Some(LevelVerdict::compare(codes.levels.0, codes.levels.1));
                verdict.candidates = codes.candidates;
            }
            (false, true) => verdict.position = "compiler_only",
            _ => {}
        }
        match verdict.position {
            "paired" => summary.position_paired += 1,
            "compiler_only" => summary.position_compiler_only += 1,
            _ => summary.position_vlie_only += 1,
        }
        match verdict.code {
            Some("match") => summary.code_match += 1,
            Some("differ") => summary.code_differ += 1,
            Some(_) => summary.code_unmapped += 1,
            None => {}
        }
        match verdict.level {
            Some(LevelVerdict::Agree) => summary.level_agree += 1,
            Some(LevelVerdict::FalsePositive) => summary.level_false_positive += 1,
            Some(LevelVerdict::FalseNegative) => summary.level_false_negative += 1,
            None => {}
        }
        line_verdicts.push(verdict);
    }

    let mut vlie_only: Vec<VlieOnlyDiagnostic> = vlie_only
        .into_iter()
        .map(|d| VlieOnlyDiagnostic {
            file: d.file.clone(),
            line: d.line,
            code: d.key.clone(),
            level: d.level,
        })
        .collect();
    vlie_only.sort();
    vlie_only.dedup();

    Report {
        versions,
        summary,
        files: file_verdicts,
        lines: line_verdicts,
        inferred_types: Vec::new(),
        unmapped_keys,
        outside_comparison,
        unplaced: Unplaced::default(),
        vlie_only,
        failed_runs: Vec::new(),
        invalid_comparisons: Vec::new(),
        skipped: BTreeMap::new(),
    }
}

/// Prints the figures of `report`, and what they leave out.
pub(super) fn print_summary(report: &Report) {
    let s = &report.summary;
    print_failed_runs(&report.failed_runs);
    println!(
        "acceptance: {} agree, {} false positive, {} false negative ({} file(s) the compiler accepts form the false-positive measure)",
        s.acceptance_agree,
        s.acceptance_false_positive,
        s.acceptance_false_negative,
        s.files_compiler_accepts
    );
    println!(
        "position: {} paired, {} compiler only, {} Vlie only",
        s.position_paired, s.position_compiler_only, s.position_vlie_only
    );
    println!(
        "code: {} match, {} differ, {} unmapped ({} distinct compiler key(s) no descriptor names)",
        s.code_match,
        s.code_differ,
        s.code_unmapped,
        report.unmapped_keys.len()
    );
    println!(
        "level: {} agree, {} false positive (compiler warns, Vlie errs), {} false negative (compiler errs, Vlie warns)",
        s.level_agree, s.level_false_positive, s.level_false_negative
    );
    println!(
        "vlie-only: {} diagnostic(s) with no compiler counterpart, outside every figure",
        report.vlie_only.len()
    );
    println!(
        "outside every figure: {}",
        left_out(&report.unplaced, &report.outside_comparison)
    );
}

/// Names every run that left no verdict.
pub(super) fn print_failed_runs(failed_runs: &[FailedRun]) {
    println!(
        "failed runs: {} run(s) left out of every figure for lacking a valid tool verdict",
        failed_runs.len()
    );
    for run in failed_runs {
        println!("  {} ({}): {}", run.bundle, run.tool, run.reason);
    }
}

/// How many diagnostics the figures leave out, by why.
pub(super) fn left_out(unplaced: &Unplaced, outside_comparison: &KeyCounts) -> String {
    let total = |counts: &KeyCounts| counts.values().sum::<usize>();
    format!(
        "{} compiler and {} Vlie diagnostic(s) naming no compared file, {} with a key outside the comparison",
        total(&unplaced.compiler),
        total(&unplaced.vlie),
        total(outside_comparison)
    )
}

/// The result of comparing source-attributed types within one file.
#[derive(Debug, Serialize)]
pub(crate) struct FileTypeComparison {
    pub(crate) file: String,
    pub(crate) differing: usize,
    #[serde(flatten)]
    pub(crate) comparison: TypeComparison,
    /// Full observations retained in the nightly artifact, including equal types.
    pub(crate) compiler_records: Vec<TypeRecord>,
    pub(crate) vlie_records: Vec<TypeRecord>,
}

/// Record type counts and exact differences independently of diagnostics.
/// Even a file with no type records on either side gets a comparison row.
pub(crate) fn compare_file_types(
    files: &[String],
    compiler: Vec<TypeRecord>,
    vlie: Vec<TypeRecord>,
) -> Vec<FileTypeComparison> {
    let by_file = |records: Vec<TypeRecord>| {
        let mut grouped: FxHashMap<String, Vec<TypeRecord>> = FxHashMap::default();
        for record in records {
            match grouped.get_mut(&record.range.file) {
                Some(of_file) => of_file.push(record),
                None => {
                    grouped.insert(record.range.file.clone(), vec![record]);
                }
            }
        }
        grouped
    };
    let mut compiler = by_file(compiler);
    let mut vlie = by_file(vlie);
    files
        .iter()
        .map(|file| {
            let mut compiler_records = compiler.remove(file).unwrap_or_default();
            let mut vlie_records = vlie.remove(file).unwrap_or_default();
            compiler_records.sort();
            compiler_records.dedup();
            vlie_records.sort();
            vlie_records.dedup();
            let comparison = compare_types(&compiler_records, &vlie_records);
            FileTypeComparison {
                file: file.clone(),
                differing: comparison.differences.len(),
                comparison,
                compiler_records,
                vlie_records,
            }
        })
        .collect()
}

fn files_with_errors<'a>(diagnostics: &[&'a ToolDiagnostic]) -> BTreeSet<&'a str> {
    diagnostics
        .iter()
        .filter(|d| d.level == Level::Error)
        .map(|d| d.file.as_str())
        .collect()
}

/// The Vlie diagnostics' related locations that answer a javac diagnostic,
/// each as a diagnostic of its Vlie code on javac's line. javac reports some
/// locations a warning follows as diagnostics of their own key, such as
/// `possible.this.escape.location` after `possible.this.escape`, where Vlie
/// gives one diagnostic related locations. A related location answers such a
/// diagnostic when it spans javac's line, its Vlie code claims javac's key,
/// and javac reports another key the code claims on the Vlie diagnostic's own
/// line. The comparison judges by line, as it pairs every other diagnostic,
/// because javac counts a tab as up to eight columns where Vlie counts one,
/// so a position in a tab-indented file never matches by column (SPC-0815).
fn related_answers(
    compiler: &[&ToolDiagnostic],
    vlie: &[&ToolDiagnostic],
    key_map: &KeyMap,
) -> Vec<ToolDiagnostic> {
    let claims = |c: &ToolDiagnostic, code: &str| {
        key_map
            .codes_of(c)
            .is_some_and(|codes| codes.iter().any(|k| k == code))
    };
    let related: Vec<&&ToolDiagnostic> = vlie.iter().filter(|o| !o.related.is_empty()).collect();
    if related.is_empty() {
        return Vec::new();
    }
    let mut of_file: FxHashMap<&str, Vec<&ToolDiagnostic>> = FxHashMap::default();
    for c in compiler {
        of_file.entry(&c.file).or_default().push(c);
    }
    let in_file = |file: &str| of_file.get(file).into_iter().flatten().copied();
    let mut answers = Vec::new();
    for o in related {
        let own: Vec<&ToolDiagnostic> = in_file(&o.file)
            .filter(|c| c.line == o.line && claims(c, &o.key))
            .collect();
        let mut files: Vec<&str> = o.related.iter().map(|r| r.file.as_str()).collect();
        files.sort_unstable();
        files.dedup();
        for c in files.into_iter().flat_map(in_file) {
            let answered = claims(c, &o.key)
                && o.related
                    .iter()
                    .any(|r| r.file == c.file && (r.start.0..=r.end.0).contains(&c.line))
                && own.iter().any(|p| p.key != c.key);
            if answered {
                answers.push(ToolDiagnostic::new(
                    c.file.clone(),
                    c.line,
                    c.column,
                    o.key.clone(),
                    o.level,
                ));
            }
        }
    }
    answers
}

/// The distinct diagnostics each side reports on one line.
#[derive(Default)]
struct OnLine {
    compiler: Vec<Reported>,
    vlie: Vec<Reported>,
}

fn push_reported(here: &mut Vec<Reported>, diagnostic: &ToolDiagnostic) {
    let reported = Reported {
        key: diagnostic.key.clone(),
        level: diagnostic.level,
        fragment: diagnostic.fragment.clone(),
        kind: diagnostic.kind.clone(),
    };
    if !here.contains(&reported) {
        here.push(reported);
    }
}

/// The code verdict of one paired line.
struct CodeVerdict {
    /// `match`, `differ` or `unmapped`.
    verdict: &'static str,
    /// The compiler and Vlie levels to compare.
    levels: (Level, Level),
    candidates: Vec<String>,
}

/// A paired line matches when any compiler key maps to a code Vlie reported
/// there, differs when every key is mapped and none does, and is unmapped
/// otherwise.
///
/// The levels compared are those of a matching pair, preferring one whose
/// levels agree, and otherwise the highest level on each side, so a line where
/// the compiler only warns and Vlie reports an error is a level false positive
/// whether or not the codes match.
fn classify_codes(compiler: &[Reported], vlie: &[Reported], key_map: &KeyMap) -> CodeVerdict {
    let mut any_unmapped = false;
    let mut candidates: Vec<String> = Vec::new();
    let mut matched: Option<(Level, Level)> = None;
    for diagnostic in compiler {
        let Some(codes) = key_map.codes_narrowed(
            &diagnostic.key,
            diagnostic.fragment.as_deref(),
            diagnostic.kind.as_deref(),
        ) else {
            any_unmapped = true;
            continue;
        };
        for code in codes {
            if !candidates.contains(code) {
                candidates.push(code.clone());
            }
            for reported in vlie.iter().filter(|r| &r.key == code) {
                let pair = (diagnostic.level, reported.level);
                if matched.is_none_or(|(c, v)| c != v && pair.0 == pair.1) {
                    matched = Some(pair);
                }
            }
        }
    }
    candidates.sort();
    let verdict = if matched.is_some() {
        "match"
    } else if any_unmapped {
        "unmapped"
    } else {
        "differ"
    };
    let compiler_highest = highest(compiler);
    let vlie_highest = highest(vlie);
    let levels = if compiler_highest == Level::Warning && vlie_highest == Level::Error {
        (Level::Warning, Level::Error)
    } else {
        matched.unwrap_or((compiler_highest, vlie_highest))
    };
    CodeVerdict {
        verdict,
        levels,
        candidates,
    }
}

/// The highest level among a line's diagnostics; an error outranks a warning.
fn highest(reported: &[Reported]) -> Level {
    if reported.iter().any(|r| r.level == Level::Error) {
        Level::Error
    } else {
        Level::Warning
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oracle_type_comparison_counts_equal_differing_and_unpaired_ranges() {
        use vlie_fixtures::inferred_types::{
            SemanticShape, SemanticType, TypeNullability, TypePosition, TypeRole, TypeSourceRange,
        };
        let record = |file: &str, column, name: &str| TypeRecord {
            range: TypeSourceRange {
                file: file.into(),
                start: TypePosition { line: 1, column },
                end: TypePosition {
                    line: 1,
                    column: column + 1,
                },
            },
            role: TypeRole::Expression,
            ty: SemanticType {
                shape: SemanticShape::Primitive { name: name.into() },
                nullability: TypeNullability::NotNull,
            },
        };
        let compiler = [
            record("A.java", 1, "int"),
            record("A.java", 2, "long"),
            record("A.java", 3, "int"),
        ];
        let vlie = [
            record("A.java", 1, "int"),
            record("A.java", 2, "int"),
            record("B.java", 1, "int"),
        ];
        let names = files(&["A.java", "B.java", "C.java"]);
        let report = compare_file_types(&names, compiler.into(), vlie.into());
        assert_eq!(
            (
                report[0].comparison.compared,
                report[0].comparison.equal,
                report[0].differing
            ),
            (3, 1, 2)
        );
        assert_eq!((report[1].comparison.compared, report[1].differing), (1, 1));
        assert_eq!(report[2].comparison.compared, 0);
        assert!(report[0].comparison.differences[1].vlie.is_empty());
        assert!(report[1].comparison.differences[0].compiler.is_empty());
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json[0]["differing"], 2);
        assert_eq!(json[0]["compiler_records"].as_array().unwrap().len(), 3);
        assert_eq!(json[0]["vlie_records"].as_array().unwrap().len(), 2);
    }

    fn error(file: &str, line: u32, key: &str) -> ToolDiagnostic {
        ToolDiagnostic::new(file.to_string(), line, 1, key.to_string(), Level::Error)
    }

    fn warning(file: &str, line: u32, key: &str) -> ToolDiagnostic {
        ToolDiagnostic::new(file.to_string(), line, 1, key.to_string(), Level::Warning)
    }

    fn key_map() -> KeyMap {
        KeyMap::from_entries(
            &[
                ("prob.found.req", &["J08001"]),
                ("already.defined", &["J05001"]),
                ("override.unchecked.thrown", &["J13006"]),
                ("redundant.cast", &["J46010"]),
                ("possible.this.escape", &["J24011"]),
                ("possible.this.escape.location", &["J24011"]),
            ],
            &[("UNRESOLVED_REFERENCE", &["K06004"])],
            &["J47001"],
        )
    }

    fn files(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// REQ-3771: a Vlie diagnostic's related location answers javac's
    /// diagnostic of another key the code claims there, as
    /// `possible.this.escape.location` follows `possible.this.escape`, and
    /// answers nothing where javac reports no such diagnostic.
    #[test]
    fn a_related_location_answers_javacs_location_line() {
        // javac counts a tab as up to eight columns, so the location's
        // column lies past Vlie's range on a tab-indented line.
        let mut location = warning("A.java", 7, "compiler.warn.possible.this.escape.location");
        location.column = 25;
        let compiler = [
            warning("A.java", 3, "compiler.warn.possible.this.escape"),
            location,
            warning("A.java", 9, "compiler.warn.possible.this.escape.location"),
        ];
        let mut escape = warning("A.java", 3, "J24011");
        escape.related = vec![super::super::parse::Related {
            file: "A.java".into(),
            start: (7, 1),
            end: (7, 10),
        }];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &[escape],
            &key_map(),
            BTreeMap::new(),
        );
        assert_eq!(report.summary.position_paired, 2);
        assert_eq!(report.summary.code_match, 2);
        assert_eq!(report.summary.position_compiler_only, 1);
        assert_eq!(report.lines[2].line, 9);
        assert_eq!(report.lines[2].position, "compiler_only");
    }

    #[test]
    fn a_line_only_the_compiler_reports_is_a_compiler_only_line() {
        let compiler = [
            error("A.java", 2, "compiler.err.prob.found.req"),
            error("A.java", 2, "compiler.err.cant.resolve.location.args"),
            error("A.java", 5, "compiler.err.cant.resolve.location.args"),
        ];
        let vlie = [error("A.java", 2, "J08001")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.summary.position_paired, 1);
        assert_eq!(report.summary.position_compiler_only, 1);
        assert_eq!(report.summary.code_match, 1);
        assert_eq!(report.summary.level_agree, 1);
        assert_eq!(report.lines[1].position, "compiler_only");
        assert_eq!(report.files[0].acceptance, "agree");
        assert_eq!(
            report
                .unmapped_keys
                .get("compiler.err.cant.resolve.location.args"),
            Some(&2)
        );
    }

    #[test]
    fn an_unmapped_key_is_never_counted_as_a_match_or_a_mismatch() {
        let compiler = [error(
            "A.java",
            3,
            "compiler.err.cant.resolve.location.args",
        )];
        let vlie = [error("A.java", 3, "J06005")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("unmapped"));
        assert_eq!(report.summary.code_match, 0);
        assert_eq!(report.summary.code_differ, 0);
    }

    #[test]
    fn a_key_outside_the_comparison_enters_no_figure() {
        let compiler = [error("A.java", 0, "compiler.warn.incubating.modules")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &[],
            &key_map(),
            BTreeMap::new(),
        );

        assert!(report.lines.is_empty());
        assert!(report.unmapped_keys.is_empty());
    }

    /// A key left out is named and counted, so the figures say what they
    /// don't cover.
    #[test]
    fn a_key_outside_the_comparison_is_counted() {
        let compiler = [error("A.java", 0, "compiler.warn.incubating.modules")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &[],
            &key_map(),
            BTreeMap::new(),
        );

        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(
            json["outside_comparison"],
            serde_json::json!({"compiler.warn.incubating.modules": 1})
        );
    }

    #[test]
    fn a_mapped_key_with_another_vlie_code_differs_and_lists_its_candidates() {
        let compiler = [error("A.java", 4, "compiler.err.already.defined")];
        let vlie = [error("A.java", 4, "J08001")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("differ"));
        assert_eq!(report.lines[0].candidates, vec!["J05001".to_string()]);
    }

    #[test]
    fn a_key_with_several_codes_matches_any_of_them_and_lists_them_all() {
        let map = KeyMap::from_entries(&[("prob.found.req", &["J20004", "J08001"])], &[], &[]);
        let mut compiler = error("A.java", 2, "compiler.err.prob.found.req");
        compiler.fragment = Some("compiler.misc.inconvertible.types".to_string());
        let vlie = [error("A.java", 2, "J20004")];
        let report = compare(
            &files(&["A.java"]),
            &[compiler],
            &vlie,
            &map,
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(
            report.lines[0].candidates,
            vec!["J08001".to_string(), "J20004".to_string()]
        );
        assert_eq!(
            report.lines[0].compiler[0].fragment.as_deref(),
            Some("compiler.misc.inconvertible.types")
        );
    }

    #[test]
    fn a_compiler_warning_paired_with_a_vlie_error_is_a_level_false_positive() {
        // javac on its `OverrideUncheckedThrown` example: the override is a
        // warning.
        let compiler = [warning(
            "A.java",
            7,
            "compiler.warn.override.unchecked.thrown",
        )];
        let vlie = [error("A.java", 7, "J13006")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(report.lines[0].level, Some(LevelVerdict::FalsePositive));
        assert_eq!(report.summary.level_false_positive, 1);
        assert_eq!(report.summary.level_agree, 0);
        // The compiler only warned, so it accepts the file Vlie rejects.
        assert!(report.files[0].compiler_accepts);
        assert_eq!(report.files[0].acceptance, "false_positive");
    }

    #[test]
    fn a_warning_only_line_with_a_matching_warning_and_a_vlie_error_is_a_level_false_positive() {
        let compiler = [warning("A.java", 3, "compiler.warn.redundant.cast")];
        let vlie = [warning("A.java", 3, "J46010"), error("A.java", 3, "J08001")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(report.lines[0].level, Some(LevelVerdict::FalsePositive));
        assert_eq!(report.summary.level_false_positive, 1);
        assert_eq!(report.summary.level_agree, 0);
        assert!(report.files[0].compiler_accepts);
        assert_eq!(report.files[0].acceptance, "false_positive");
    }

    #[test]
    fn a_compiler_error_paired_with_a_vlie_warning_is_a_level_false_negative() {
        let compiler = [error("A.java", 3, "compiler.err.prob.found.req")];
        let vlie = [warning("A.java", 3, "J08001")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].level, Some(LevelVerdict::FalseNegative));
        assert_eq!(report.summary.level_false_negative, 1);
        assert_eq!(report.files[0].acceptance, "false_negative");
    }

    #[test]
    fn warnings_on_both_sides_agree_and_leave_the_file_accepted() {
        let compiler = [warning("A.java", 3, "compiler.warn.redundant.cast")];
        let vlie = [warning("A.java", 3, "J46010")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(report.lines[0].level, Some(LevelVerdict::Agree));
        assert!(report.files[0].compiler_accepts);
        assert!(report.files[0].vlie_accepts);
        assert_eq!(report.summary.files_compiler_accepts, 1);
    }

    #[test]
    fn a_matching_pair_whose_levels_agree_decides_the_level() {
        let compiler = [
            error("A.java", 3, "compiler.err.prob.found.req"),
            warning("A.java", 3, "compiler.warn.redundant.cast"),
        ];
        let vlie = [warning("A.java", 3, "J46010")];
        let report = compare(
            &files(&["A.java"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.lines[0].code, Some("match"));
        assert_eq!(report.lines[0].level, Some(LevelVerdict::Agree));
    }

    #[test]
    fn a_vlie_only_diagnostic_changes_no_parity_figure() {
        let vlie = [warning("A.java", 2, "J47001"), error("B.java", 1, "J47001")];
        let report = compare(
            &files(&["A.java", "B.java"]),
            &[],
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(
            report.summary,
            Summary {
                files_compiler_accepts: 2,
                acceptance_agree: 2,
                ..Summary::default()
            }
        );
        assert!(report.lines.is_empty());
        assert_eq!(report.vlie_only.len(), 2);
        assert_eq!(report.vlie_only[0].file, "A.java");
        assert_eq!(report.vlie_only[1].code, "J47001");
    }

    #[test]
    fn acceptance_counts_false_positives_on_files_the_compiler_accepts() {
        let compiler = [error("C.kt", 1, "UNRESOLVED_REFERENCE")];
        let vlie = [error("B.java", 1, "J06005")];
        let report = compare(
            &files(&["A.java", "B.java", "C.kt"]),
            &compiler,
            &vlie,
            &key_map(),
            BTreeMap::new(),
        );

        assert_eq!(report.summary.files_compiler_accepts, 2);
        assert_eq!(report.summary.acceptance_agree, 1);
        assert_eq!(report.summary.acceptance_false_positive, 1);
        assert_eq!(report.summary.acceptance_false_negative, 1);
        assert_eq!(report.files[1].acceptance, "false_positive");
        assert_eq!(report.files[2].acceptance, "false_negative");
    }
}
