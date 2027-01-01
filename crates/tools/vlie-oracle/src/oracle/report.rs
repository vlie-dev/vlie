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
pub type KeyCounts = BTreeMap<String, usize>;

/// Counts one more diagnostic of `key`.
pub fn count(counts: &mut KeyCounts, key: String) {
    *counts.entry(key).or_default() += 1;
}

/// Stream the complete report, including both sets of inferred type records,
/// to `path`, whose directory it creates.
pub fn write_json_report(path: &Path, report: &impl Serialize) -> Result<()> {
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
pub struct FileVerdict {
    pub file: String,
    pub compiler_accepts: bool,
    pub vlie_accepts: bool,
    /// `agree`, `false_positive` or `false_negative`.
    pub acceptance: &'static str,
}

/// One diagnostic as the report lists it on a line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Reported {
    /// The compiler key or the Vlie code.
    pub key: String,
    pub level: Level,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fragment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// The level verdict of one diagnostic or paired line (`REQ-9747`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelVerdict {
    Agree,
    /// Compiler warns and Vlie reports an error.
    FalsePositive,
    /// Compiler reports an error and Vlie reports only a warning.
    FalseNegative,
}

impl LevelVerdict {
    pub fn compare(compiler: Level, vlie: Level) -> Self {
        match (compiler, vlie) {
            (Level::Warning, Level::Error) => Self::FalsePositive,
            (Level::Error, Level::Warning) => Self::FalseNegative,
            _ => Self::Agree,
        }
    }
}

/// The diagnostics both tools report on one line.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct LineVerdict {
    pub file: String,
    pub line: u32,
    pub compiler: Vec<Reported>,
    pub vlie: Vec<Reported>,
    /// `paired`, `compiler_only` or `vlie_only`.
    pub position: &'static str,
    /// `match`, `differ` or `unmapped` for a paired line; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    /// For a paired line, `agree` when the levels agree, `false_positive`
    /// when the compiler warns and Vlie reports an error, and
    /// `false_negative` when the compiler reports an error and Vlie warns
    /// (REQ-9747). On a warning-only compiler line, any Vlie error produces
    /// `false_positive` regardless of whether a matching warning is also
    /// present; otherwise comparison uses a matching pair when the line has
    /// one (preferring agreeing levels) and each side's highest level when
    /// none matches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<LevelVerdict>,
    /// Every Vlie code the line's compiler keys map to, so a key with several
    /// codes shows all of them when the descriptors can't tell them apart.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
}

/// One Vlie diagnostic whose descriptor declares no compiler counterpart.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct VlieOnlyDiagnostic {
    pub file: String,
    pub line: u32,
    pub code: String,
    pub level: Level,
}

/// Counts per property, each labeled with what it measures.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Files the compiler accepts. Errors Vlie reports on them form the
    /// false-positive measure, because code that compiles can't show a
    /// missed error (REQ-9705).
    pub files_compiler_accepts: usize,
    pub acceptance_agree: usize,
    pub acceptance_false_positive: usize,
    pub acceptance_false_negative: usize,
    pub position_paired: usize,
    pub position_compiler_only: usize,
    pub position_vlie_only: usize,
    pub code_match: usize,
    pub code_differ: usize,
    pub code_unmapped: usize,
    pub level_agree: usize,
    /// Paired lines where the compiler warns and Vlie reports an error.
    pub level_false_positive: usize,
    /// Paired lines where the compiler reports an error and Vlie warns.
    pub level_false_negative: usize,
}

/// One tool run that left no verdict: the compiler crashed or exited with an
/// error and no source diagnostic, or Vlie exited abnormally. Its bundle
/// enters no figure (REQ-9701).
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct FailedRun {
    /// The test, example, file or module the run covered.
    pub bundle: String,
    /// `javac`, `kotlinc` or `vlie`.
    pub tool: &'static str,
    pub reason: String,
}

/// The diagnostics no line of the comparison holds, by the tool that gave
/// them: each names no compared file, so nothing can pair with it.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Unplaced {
    pub compiler: KeyCounts,
    pub vlie: KeyCounts,
}

/// The whole report for one oracle run.
#[derive(Debug, Serialize)]
pub struct Report {
    /// The compiler versions that produced the verdicts (REQ-9704).
    pub versions: BTreeMap<String, String>,
    pub summary: Summary,
    pub files: Vec<FileVerdict>,
    pub lines: Vec<LineVerdict>,
    /// Per-file structural type comparisons, including unpaired entries.
    pub inferred_types: Vec<FileTypeComparison>,
    /// Compiler keys no descriptor names, with how many times each appeared,
    /// so the next counterpart to record is the most frequent one.
    pub unmapped_keys: KeyCounts,
    /// The compiler diagnostics whose key is outside the comparison for a
    /// recorded reason (`KeyMap::outside_comparison`), which enter no figure.
    pub outside_comparison: KeyCounts,
    /// The diagnostics that name no compared file, which enter no figure.
    pub unplaced: Unplaced,
    /// Vlie diagnostics with no compiler counterpart, outside every figure.
    pub vlie_only: Vec<VlieOnlyDiagnostic>,
    /// Every tool run that left no valid verdict. The figures above count
    /// only the comparisons both tools completed.
    pub failed_runs: Vec<FailedRun>,
    /// Kotlin compiler tests neither tool ran because the dependencies they
    /// need are unavailable, outside every figure.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub invalid_comparisons: Vec<String>,
    /// How many of the inputs no tool ran on, by the reason.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub skipped: BTreeMap<&'static str, usize>,
}

/// Compares the diagnostics of both tools over the given files.
///
/// `files` lists every analyzed file, so a file with no diagnostic on either
/// side still gets an acceptance verdict. Diagnostics carry the same file
/// names as `files`.
pub fn compare(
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
pub fn print_summary(report: &Report) {
    let s = &report.summary;
    print_failed_runs(&report.failed_runs);
    writeln!(
        std::io::stdout(),
        "acceptance: {} agree, {} false positive, {} false negative ({} file(s) the compiler accepts form the false-positive measure)",
        s.acceptance_agree,
        s.acceptance_false_positive,
        s.acceptance_false_negative,
        s.files_compiler_accepts
    )
    .expect("writing oracle output");
    writeln!(
        std::io::stdout(),
        "position: {} paired, {} compiler only, {} Vlie only",
        s.position_paired,
        s.position_compiler_only,
        s.position_vlie_only
    )
    .expect("writing oracle output");
    writeln!(
        std::io::stdout(),
        "code: {} match, {} differ, {} unmapped ({} distinct compiler key(s) no descriptor names)",
        s.code_match,
        s.code_differ,
        s.code_unmapped,
        report.unmapped_keys.len()
    )
    .expect("writing oracle output");
    writeln!(
        std::io::stdout(),
        "level: {} agree, {} false positive (compiler warns, Vlie errs), {} false negative (compiler errs, Vlie warns)",
        s.level_agree, s.level_false_positive, s.level_false_negative
    )
    .expect("writing oracle output");
    writeln!(
        std::io::stdout(),
        "vlie-only: {} diagnostic(s) with no compiler counterpart, outside every figure",
        report.vlie_only.len()
    )
    .expect("writing oracle output");
    writeln!(
        std::io::stdout(),
        "outside every figure: {}",
        left_out(&report.unplaced, &report.outside_comparison)
    )
    .expect("writing oracle output");
}

/// Names every run that left no verdict.
pub fn print_failed_runs(failed_runs: &[FailedRun]) {
    writeln!(
        std::io::stdout(),
        "failed runs: {} run(s) left out of every figure for lacking a valid tool verdict",
        failed_runs.len()
    )
    .expect("writing oracle output");
    for run in failed_runs {
        writeln!(
            std::io::stdout(),
            "  {} ({}): {}",
            run.bundle,
            run.tool,
            run.reason
        )
        .expect("writing oracle output");
    }
}

/// How many diagnostics the figures leave out, by why.
pub fn left_out(unplaced: &Unplaced, outside_comparison: &KeyCounts) -> String {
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
pub struct FileTypeComparison {
    pub file: String,
    pub differing: usize,
    #[serde(flatten)]
    pub comparison: TypeComparison,
    /// Full observations retained in the nightly artifact, including equal types.
    pub compiler_records: Vec<TypeRecord>,
    pub vlie_records: Vec<TypeRecord>,
}

/// Record type counts and exact differences independently of diagnostics.
/// Even a file with no type records on either side gets a comparison row.
pub fn compare_file_types(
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
