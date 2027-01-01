// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::panic::{UnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use self::hir::check_hir;
use self::javac::{JavacManifest, JavacOutcome, JavacVerdicts, VlieVerdict};
use self::report::{
    AllowEntry, Allowlist, CorpusReport, DiagnosticRecord, FilePanic, ProjectReport, READ_ERROR,
    ReportTotals, UnitReport, language_label, render_report, write_json_report,
};
use self::structural::panic_to_string;
use self::unit::{CheckedUnit, check_unit};
use super::check_common::{
    CACHE_BASE, CorpusProject, SourceUnit, collect_files, extract_project, resolve_scan_dir,
};
use super::download::ensure_at_pins;
use super::upstream_sources;

mod failures;
mod hir;
pub(crate) mod javac;
pub(crate) mod report;
pub(crate) use self::stored::{StoredProject, StoredReport};
mod stored;
mod structural;
mod unit;

pub(crate) const REPORT_SCHEMA_VERSION: u32 = 4;
const ALLOWLIST_PATH: &str = "tests/corpus-allowlist.json";
pub(crate) const JAVAC_MANIFEST_PATH: &str = "tests/corpus-javac-manifest.json";

pub(crate) fn check(path: Option<&Path>, json_out: &Path, failures_dir: &Path) -> Result<()> {
    let allowlist = Allowlist::load(Path::new(ALLOWLIST_PATH))?;
    let javac = JavacManifest::load(Path::new(JAVAC_MANIFEST_PATH))?;
    check_in(
        Path::new(CACHE_BASE),
        path,
        json_out,
        failures_dir,
        &allowlist,
        &javac,
    )
}

fn check_in(
    cache_base: &Path,
    path: Option<&Path>,
    json_out: &Path,
    failures_dir: &Path,
    allowlist: &Allowlist,
    javac: &JavacVerdicts,
) -> Result<()> {
    // First, so that a run that stops at any later point, even by an abort,
    // leaves no earlier report that `corpus compare` would take for this one's.
    remove_earlier_report(json_out)?;
    let (cache_base, scan_dir) = check_paths(cache_base, path)?;
    if let Some(warning) = unpinned_warning(&cache_base, &scan_dir)? {
        let _ = writeln!(std::io::stderr(), "warning: {warning}");
    }

    // Only the whole-cache scan substitutes language roots. An explicit
    // directory outside those roots can contain both source languages.
    let paths = if scan_dir.metadata()?.is_file() {
        vec![scan_dir.clone()]
    } else if scan_dir == cache_base {
        whole_cache_files(&cache_base, javac)?
    } else if scan_dir.starts_with(cache_base.join("kotlin")) {
        collect_files(&scan_dir, &["kt"])?
    } else if scan_dir.starts_with(cache_base.join("java")) {
        collect_files(&scan_dir, &["java"])?
    } else if scan_dir.starts_with(&cache_base) {
        anyhow::bail!(
            "expected a java/ or kotlin/ corpus directory under {}",
            cache_base.display()
        );
    } else {
        collect_files(&scan_dir, &["java", "kt"])?
    };

    if paths.is_empty() {
        anyhow::bail!("no source files found under {}", scan_dir.display());
    }

    let _ = writeln!(
        std::io::stdout(),
        "Running corpus check on {} source file(s) under {}...",
        paths.len(),
        scan_dir.display()
    );

    let stack = vlie_runtime::depth::stack_size();
    emit_stack_size_warning_once(&mut std::io::stderr());
    let pool = rayon::ThreadPoolBuilder::new()
        .stack_size(stack)
        .build()
        .context("failed to build rayon thread pool")?;

    let total = paths.len();
    let done = AtomicUsize::new(0);
    let mut projects: Vec<ProjectReport> = pool.install(|| {
        paths
            .par_iter()
            .map(|p| {
                let project = extract_project(p, &cache_base);
                let result = check_project(project, allowlist, javac, Some(failures_dir));
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                if n.is_multiple_of(100) || n == total {
                    let _ = writeln!(std::io::stderr(), "  [{n}/{total}]");
                }
                result
            })
            .collect()
    });
    projects.sort_by(|a, b| a.path.cmp(&b.path));

    // Stale allowlist entry detection, limited to the entries this scan covers.
    let seen_paths: FxHashSet<String> = projects.iter().map(|p| p.path.clone()).collect();
    allowlist.warn_stale(&seen_paths, &scan_scope(&cache_base, &scan_dir));

    let mut totals = ReportTotals::default();
    for project in &projects {
        accumulate_totals(&mut totals, project);
    }

    let report = CorpusReport {
        schema_version: REPORT_SCHEMA_VERSION,
        totals,
        projects,
    };

    let _ = write!(std::io::stdout(), "{}", render_report(&report)?);
    write_json_report(json_out, &report)?;

    ensure_no_failures(&report.totals)?;
    ensure_units_checked(&report)
}

/// The files of a scan of the whole cache, which must hold every pinned
/// source: a language or a source that is missing, or left from another pin,
/// is an error and not a smaller corpus.
fn whole_cache_files(cache_base: &Path, javac: &JavacVerdicts) -> Result<Vec<PathBuf>> {
    for lang in ["kotlin", "java"] {
        ensure_at_pins(&cache_base.join(lang), lang, &upstream_sources(lang)?)?;
    }
    let mut paths = collect_files(&cache_base.join("java"), &["java"])?;
    if let Some(warning) = javac.coverage_warning(paths.len()) {
        let _ = writeln!(std::io::stderr(), "warning: {warning}");
    }
    paths.extend(collect_files(&cache_base.join("kotlin"), &["kt"])?);
    Ok(paths)
}

/// What to tell the user when a scan below a language root reads files that
/// may be of another revision than the `javac` manifest and the allowlist.
fn unpinned_warning(cache_base: &Path, scan_dir: &Path) -> Result<Option<String>> {
    for lang in ["kotlin", "java"] {
        let cache = cache_base.join(lang);
        if scan_dir.starts_with(&cache) {
            let current = ensure_at_pins(&cache, lang, &upstream_sources(lang)?);
            return Ok(current.err().map(|error| format!("{error:#}")));
        }
    }
    Ok(None)
}

fn remove_earlier_report(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("failed to remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Fails when every file of the scan was skipped, because a run that checked
/// nothing has found nothing out.
fn ensure_units_checked(report: &CorpusReport) -> Result<()> {
    if report.totals.units > report.totals.units_skipped {
        return Ok(());
    }
    let skipped = report
        .projects
        .iter()
        .find_map(|project| Some((&project.path, project.skipped_reason.as_ref()?)));
    match skipped {
        Some((path, reason)) => anyhow::bail!(
            "corpus check checked nothing: all {} file(s) were skipped, {path} as {reason}",
            report.projects.len()
        ),
        None => anyhow::bail!("corpus check checked nothing: no file holds a unit"),
    }
}

fn check_paths(cache: &Path, path: Option<&Path>) -> Result<(PathBuf, PathBuf)> {
    let scan = resolve_scan_dir(cache, path);
    let scan = scan.canonicalize().with_context(|| {
        format!(
            "failed to resolve corpus path {}; `cargo xtask corpus download` fetches the \
                 corpora",
            scan.display()
        )
    })?;
    // An external scan only requires the scanned path to exist.
    let cache = if cache.try_exists()? {
        cache
            .canonicalize()
            .with_context(|| format!("failed to resolve corpus cache {}", cache.display()))?
    } else {
        cache.to_path_buf()
    };
    Ok((cache, scan))
}

/// The scanned path in allowlist form: relative to `cache_base` with forward
/// slashes, empty for the whole cache, and ending in `/` for a directory.
fn scan_scope(cache_base: &Path, scan_dir: &Path) -> String {
    let rel = scan_dir.strip_prefix(cache_base).unwrap_or(scan_dir);
    let mut scope = rel.to_string_lossy().replace('\\', "/");
    if !scope.is_empty() && !scope.ends_with('/') && !scan_dir.is_file() {
        scope.push('/');
    }
    scope
}

/// Fails on every broken invariant (`REQ-3700`) and on a parse error in a Java
/// file `javac` accepts (`REQ-8078`); other diagnostics never fail (`REQ-3701`).
fn ensure_no_failures(totals: &ReportTotals) -> Result<()> {
    if totals.panics > 0
        || totals.failed_units > 0
        || totals.read_errors > 0
        || totals.hir_panics > 0
        || totals.hir_unexpected_missing > 0
        || totals.hir_arena_violations > 0
        || totals.javac_false_positives > 0
    {
        anyhow::bail!(
            "corpus check failed: {} panics, {} hir panics, {} hir unexpected-missing, \
             {} hir arena violations, {} failed units, {} read errors, \
             {} javac false positives",
            totals.panics,
            totals.hir_panics,
            totals.hir_unexpected_missing,
            totals.hir_arena_violations,
            totals.failed_units,
            totals.read_errors,
            totals.javac_false_positives,
        );
    }

    Ok(())
}

fn accumulate_totals(totals: &mut ReportTotals, project: &ProjectReport) {
    totals.projects += 1;
    if project.skipped_reason.is_some() {
        totals.projects_skipped += 1;
        if project
            .skipped_reason
            .as_deref()
            .is_some_and(|r| r.starts_with(READ_ERROR))
        {
            totals.read_errors += 1;
        }
        return;
    }
    totals.hir_functions += project.hir_functions;
    totals.hir_panics += project.hir_panics.len();
    totals.panics += project.unit_panics.len() + project.hir_panics.len();
    totals.hir_unexpected_missing += project.hir_unexpected_missing as usize;
    totals.hir_arena_violations += project.hir_arena_violations as usize;
    // A panicked unit has no unit report but is still one of the project's units.
    totals.units += project.unit_panics.len();
    let diagnostics = || project.units.iter().flat_map(|unit| &unit.diagnostics);
    if diagnostics().any(|diagnostic| diagnostic.enabled_by_default) {
        totals.diagnostic_files += 1;
    }
    if diagnostics().any(|diagnostic| diagnostic.enabled_by_default && diagnostic.is_error) {
        totals.diagnostic_error_files += 1;
    }
    if diagnostics().any(|diagnostic| !diagnostic.enabled_by_default) {
        totals.opt_in_diagnostic_files += 1;
    }

    if let Some(javac) = &project.javac {
        totals.javac_compared += 1;
        match javac.outcome {
            JavacOutcome::Agree => {}
            JavacOutcome::FalsePositive => totals.javac_false_positives += 1,
            JavacOutcome::AllowlistedFalsePositive => totals.javac_allowlisted += 1,
            JavacOutcome::FalseNegative => totals.javac_false_negatives += 1,
            JavacOutcome::PositionMismatch => totals.javac_position_mismatches += 1,
        }
    }

    for unit in &project.units {
        totals.units += 1;
        if unit.skipped_reason.is_some() {
            totals.units_skipped += 1;
        }
        let opt_in = unit
            .diagnostics
            .iter()
            .filter(|diagnostic| !diagnostic.enabled_by_default)
            .count();
        totals.diagnostics += unit.diagnostics.len() - opt_in;
        totals.opt_in_diagnostics += opt_in;
        totals.diagnostics_suppressed += unit.diagnostics_suppressed;
        if unit.roundtrip_failure.is_some() || !unit.structural_failures.is_empty() {
            totals.failed_units += 1;
        }
    }
}

fn check_project(
    project: CorpusProject,
    allowlist: &Allowlist,
    javac: &JavacVerdicts,
    failures_dir: Option<&Path>,
) -> ProjectReport {
    if let Some(reason) = project.skipped_reason.clone() {
        return ProjectReport {
            path: project.path.clone(),
            language: language_label(project.language),
            units: Vec::new(),
            unit_panics: Vec::new(),
            hir_panics: Vec::new(),
            hir_functions: 0,
            hir_unexpected_missing: 0,
            hir_arena_violations: 0,
            javac: None,
            skipped_reason: Some(reason),
        };
    }

    // Run HIR check once per project (all units in one DB).
    let hir = check_hir(&project);

    // Build a map of unit_name → HIR diagnostics for merging below.
    let hir_diag_map: FxHashMap<String, Vec<DiagnosticRecord>> =
        hir.diagnostics.into_iter().collect();

    let mut unit_reports: Vec<UnitReport> = Vec::with_capacity(project.units.len());
    let mut reconstructed: FxHashMap<String, String> = FxHashMap::default();
    let mut unit_panics: Vec<FilePanic> = Vec::new();
    for unit in &project.units {
        match isolate_unit(&project, unit, || {
            check_unit(&project, unit, allowlist, &hir_diag_map)
        }) {
            Ok(CheckedUnit {
                report,
                reconstructed: text,
            }) => {
                if let Some(text) = text {
                    reconstructed.insert(report.name.clone(), text);
                }
                unit_reports.push(report);
            }
            Err(panic) => unit_panics.push(panic),
        }
    }

    // Attach HIR failure messages to unit reports.
    for (kind, failures) in [
        (
            "hir_unexpected_missing",
            &hir.hir_unexpected_missing_failures,
        ),
        ("hir_arena_violation", &hir.hir_arena_violation_failures),
    ] {
        for (unit_name, message) in failures {
            if let Some(report) = unit_reports.iter_mut().find(|u| u.name == *unit_name) {
                let failure = format!("{kind}: {message}");
                report.structural_failures.push(failure);
            }
        }
    }

    let javac = compare_with_javac(&project, &unit_reports, allowlist, javac);

    // Save after the HIR failures are attached, so the artifacts cover every
    // failure `totals.failed_units` counts.
    if let Some(dir) = failures_dir {
        failures::save_all(dir, &project, &unit_reports, &reconstructed);
    }

    ProjectReport {
        path: project.path,
        language: language_label(project.language),
        units: unit_reports,
        unit_panics,
        hir_panics: hir.panics,
        hir_functions: hir.function_count,
        hir_unexpected_missing: hir.unexpected_missing as u32,
        hir_arena_violations: hir.arena_violations as u32,
        javac,
        skipped_reason: None,
    }
}

/// Compares Vlie's parse verdict on a whole `.java` file with `javac`'s
/// (`REQ-8078`, `REQ-8080`).
///
/// A bundle split into sections has no single text `javac` parsed, and a unit
/// that panicked has no verdict, so neither is compared.
fn compare_with_javac(
    project: &CorpusProject,
    reports: &[UnitReport],
    allowlist: &Allowlist,
    javac: &JavacVerdicts,
) -> Option<javac::JavacComparison> {
    let unit = project.whole_java_file()?;
    let [report] = reports else {
        return None;
    };
    if report.name != unit.name || report.skipped_reason.is_some() {
        return None;
    }
    let mut comparison = javac.compare(
        &project.path,
        VlieVerdict {
            first_error: report.first_parse_error,
            allowlisted: report.parse_errors_allowlisted,
        },
    )?;
    if comparison.outcome == JavacOutcome::AllowlistedFalsePositive {
        comparison.allowlist_entry = allowlist
            .find_entry(&project.path, Some(&unit.name))
            .map(AllowEntry::describe);
    }
    Some(comparison)
}

/// Runs one unit's checks so that a panic fails only that unit (`REQ-3700`).
///
/// The closure runs standalone parsing and CST checks with no Salsa database
/// or interior-mutable shared state, so requiring [`UnwindSafe`] directly
/// avoids `AssertUnwindSafe`.
fn isolate_unit(
    project: &CorpusProject,
    unit: &SourceUnit,
    checks: impl FnOnce() -> CheckedUnit + UnwindSafe,
) -> Result<CheckedUnit, FilePanic> {
    catch_unwind(checks).map_err(|payload| FilePanic {
        path: project.path.clone(),
        unit: unit.name.clone(),
        stage: "unit",
        reason: panic_to_string(&*payload),
    })
}

/// Print any invalid `VLIE_STACK_SIZE` fallback warning to `stderr` at most
/// once per process, because `vlie-corpus` installs no `tracing` subscriber
/// (`REQ-9954`).
fn emit_stack_size_warning_once(stderr: &mut dyn std::io::Write) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        write_stack_size_warning(vlie_runtime::depth::stack_size_warning(), stderr);
    });
}

fn write_stack_size_warning(warning: Option<&str>, stderr: &mut dyn std::io::Write) {
    if let Some(warning) = warning {
        let _ = writeln!(stderr, "{warning}");
    }
}

#[cfg(test)]
mod tests {
    use vlie_core::Language;
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};

    use super::report::{DiagnosticStage, diagnostic_records};
    use super::unit::tests::project_and_unit;
    use super::*;

    fn unit_report(name: &str) -> UnitReport {
        UnitReport {
            name: name.to_string(),
            language: "java",
            diagnostics: Vec::new(),
            diagnostics_suppressed: 0,
            first_parse_error: None,
            parse_errors_allowlisted: false,
            error_nodes: 0,
            roundtrip_failure: None,
            structural_failures: Vec::new(),
            skipped_reason: None,
        }
    }

    fn project_report(units: Vec<UnitReport>) -> ProjectReport {
        ProjectReport {
            path: "java/a.java".to_string(),
            language: "java",
            units,
            unit_panics: Vec::new(),
            hir_panics: Vec::new(),
            hir_functions: 0,
            hir_unexpected_missing: 0,
            hir_arena_violations: 0,
            javac: None,
            skipped_reason: None,
        }
    }

    fn diagnostic() -> DiagnosticRecord {
        DiagnosticRecord::from_diagnostic(
            &Diagnostic::new(
                DiagnosticKind::JExpectedSemicolon,
                text_size::TextRange::at(0.into(), 1.into()),
            ),
            DiagnosticStage::Parser,
        )
    }

    #[test]
    fn scan_scope_is_cache_relative_and_marks_directories() {
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("kotlin/compiler");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.kt");
        std::fs::write(&file, "fun f() {}").unwrap();

        assert_eq!(scan_scope(cache.path(), cache.path()), "");
        assert_eq!(scan_scope(cache.path(), &dir), "kotlin/compiler/");
        assert_eq!(scan_scope(cache.path(), &file), "kotlin/compiler/a.kt");
    }

    #[test]
    fn absolute_and_relative_scan_paths_use_the_same_allowlist_scope() {
        let cache = tempfile::tempdir_in(".").unwrap();
        let in_cache = PathBuf::from("kotlin/compiler");
        let dir = cache.path().join(&in_cache);
        std::fs::create_dir_all(&dir).unwrap();
        let absolute = dir.canonicalize().unwrap();

        for path in [in_cache, absolute] {
            let (cache_dir, scan_dir) = check_paths(cache.path(), Some(&path)).unwrap();
            assert!(scan_dir.starts_with(cache_dir.join("kotlin")));
            assert_eq!(scan_scope(&cache_dir, &scan_dir), "kotlin/compiler/");
        }
    }

    #[test]
    fn absolute_file_works_when_cache_root_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Standalone.java");
        std::fs::write(&file, "class Standalone {}").unwrap();
        let missing_cache = dir.path().join("absent-cache");

        let (cache_dir, scan_dir) = check_paths(&missing_cache, Some(&file)).unwrap();
        assert_eq!(cache_dir, missing_cache);
        assert_eq!(scan_dir, file.canonicalize().unwrap());
    }

    #[test]
    fn a_panicking_unit_is_isolated_as_a_panic() {
        let (project, unit) = project_and_unit(Language::Java, "class A {}");
        let panic = isolate_unit(&project, &unit, || panic!("parser blew up")).unwrap_err();
        assert_eq!(panic.path, "java/a.java");
        assert_eq!(panic.unit, "A.java");
        assert_eq!(panic.stage, "unit");
        assert!(panic.reason.contains("parser blew up"), "{}", panic.reason);

        let checked = isolate_unit(&project, &unit, || CheckedUnit {
            report: unit_report("A.java"),
            reconstructed: None,
        })
        .unwrap();
        assert_eq!(checked.report.name, "A.java");
    }

    #[test]
    fn a_passing_project_writes_no_failure_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("failures");
        let (project, unit) = project_and_unit(Language::Java, "class A { void m() {} }");
        let project = CorpusProject {
            units: vec![unit],
            ..project
        };
        let report = check_project(
            project,
            &Allowlist::default(),
            &JavacVerdicts::default(),
            Some(&target),
        );
        assert_eq!(report.units.len(), 1);
        assert!(report.units[0].roundtrip_failure.is_none());
        assert!(report.units[0].structural_failures.is_empty());
        assert!(!target.exists());
    }

    #[test]
    fn real_source_with_a_dangling_doc_comment_counts_as_opt_in() {
        let totals_for = |source: &str| {
            let (project, unit) = project_and_unit(Language::Java, source);
            let project = CorpusProject {
                units: vec![unit],
                ..project
            };
            let report = check_project(
                project,
                &Allowlist::default(),
                &JavacVerdicts::default(),
                None,
            );
            let mut totals = ReportTotals::default();
            accumulate_totals(&mut totals, &report);
            totals
        };

        let opt_in = totals_for("/** one */ /** two */ class Docs {}");
        assert_eq!(opt_in.opt_in_diagnostic_files, 1);
        assert!(opt_in.opt_in_diagnostics >= 1);
        assert_eq!(opt_in.diagnostic_files, 0);
        assert_eq!(opt_in.diagnostics, 0);

        let both = totals_for("/** one */ /** two */ class Docs { int y = ; }");
        assert_eq!(both.opt_in_diagnostic_files, 1);
        assert_eq!(both.diagnostic_files, 1);
        assert!(both.diagnostics >= 1);
    }

    #[test]
    fn unit_panics_count_as_panics_and_units() {
        let (project, unit) = project_and_unit(Language::Java, "class A {}");
        let panic = isolate_unit(&project, &unit, || panic!("boom")).unwrap_err();
        let mut report = project_report(vec![unit_report("B.java")]);
        report.unit_panics.push(panic);

        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &report);
        assert_eq!(totals.panics, 1);
        assert_eq!(totals.hir_panics, 0);
        assert_eq!(totals.units, 2);
        assert!(ensure_no_failures(&totals).is_err());
    }

    #[test]
    fn diagnostic_files_count_every_file_with_unsuppressed_diagnostics_once() {
        let mut first = unit_report("A.java");
        first.diagnostics = vec![diagnostic(), diagnostic()];
        let mut second = unit_report("B.java");
        second.diagnostics = vec![diagnostic()];
        let mut suppressed = unit_report("C.java");
        suppressed.diagnostics_suppressed = 3;
        let mut warning_only = unit_report("D.java");
        let range = text_size::TextRange::at(0.into(), 1.into());
        warning_only.diagnostics = diagnostic_records(
            &[
                Diagnostic::new(DiagnosticKind::JRedundantStrictfp, range),
                Diagnostic::new(DiagnosticKind::JMissingDeprecatedAnnotation, range),
            ],
            DiagnosticStage::SyntaxAnalysis,
        );

        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &project_report(vec![first, second]));
        accumulate_totals(&mut totals, &project_report(vec![suppressed]));
        accumulate_totals(&mut totals, &project_report(vec![warning_only]));
        accumulate_totals(&mut totals, &project_report(vec![unit_report("E.java")]));
        assert_eq!(totals.diagnostic_files, 2);
        assert_eq!(totals.diagnostic_error_files, 1);
        assert_eq!(totals.diagnostics, 5);
        assert!(ensure_no_failures(&totals).is_ok());
    }

    #[test]
    fn opt_in_diagnostics_count_apart_from_default_ones() {
        let range = text_size::TextRange::at(0.into(), 1.into());
        let opt_in = diagnostic_records(
            &[Diagnostic::new(DiagnosticKind::DanglingDocComment, range)],
            DiagnosticStage::SyntaxAnalysis,
        );
        assert!(!opt_in[0].enabled_by_default);

        let mut only_opt_in = unit_report("A.java");
        only_opt_in.diagnostics = opt_in.clone();
        let mut both = unit_report("B.java");
        both.diagnostics = opt_in;
        both.diagnostics.push(diagnostic());

        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &project_report(vec![only_opt_in]));
        assert_eq!(totals.diagnostic_files, 0);
        assert_eq!(totals.diagnostics, 0);
        assert_eq!(totals.opt_in_diagnostic_files, 1);
        assert_eq!(totals.opt_in_diagnostics, 1);

        accumulate_totals(&mut totals, &project_report(vec![both]));
        assert_eq!(totals.diagnostic_files, 1);
        assert_eq!(totals.diagnostic_error_files, 1);
        assert_eq!(totals.diagnostics, 1);
        assert_eq!(totals.opt_in_diagnostic_files, 2);
        assert_eq!(totals.opt_in_diagnostics, 2);
    }

    #[test]
    fn diagnostics_and_skipped_units_do_not_fail_the_check() {
        let totals = ReportTotals {
            diagnostics: 12,
            diagnostics_suppressed: 3,
            units_skipped: 5,
            ..ReportTotals::default()
        };
        assert!(ensure_no_failures(&totals).is_ok());
    }

    #[test]
    fn every_broken_invariant_fails_the_check() {
        let broken: [fn(&mut ReportTotals); 7] = [
            |t| t.panics = 1,
            |t| t.failed_units = 1,
            |t| t.read_errors = 1,
            |t| t.hir_panics = 1,
            |t| t.hir_unexpected_missing = 1,
            |t| t.hir_arena_violations = 1,
            |t| t.javac_false_positives = 1,
        ];
        for (i, break_it) in broken.iter().enumerate() {
            let mut totals = ReportTotals::default();
            break_it(&mut totals);
            assert!(ensure_no_failures(&totals).is_err(), "invariant {i}");
        }
    }

    /// Runs a check of `path` in the cache at `cache`, reporting to `json_out`.
    fn run_check(cache: &Path, path: Option<&Path>, json_out: &Path) -> Result<()> {
        check_in(
            cache,
            path,
            json_out,
            &cache.join("failures"),
            &Allowlist::default(),
            &JavacVerdicts::default(),
        )
    }

    #[test]
    fn a_whole_scan_refuses_a_cache_that_misses_a_source() {
        let cache = tempfile::tempdir().unwrap();
        std::fs::create_dir(cache.path().join("java")).unwrap();
        std::fs::write(cache.path().join("java/A.java"), "class A {}").unwrap();
        let report = cache.path().join("report.json");
        let err = run_check(cache.path(), None, &report).unwrap_err();
        assert!(format!("{err:#}").contains("corpus download"), "{err:#}");
        let absent = run_check(&cache.path().join("absent"), None, &report).unwrap_err();
        assert!(
            format!("{absent:#}").contains("corpus download"),
            "{absent:#}"
        );

        // A scan of one directory needs only that directory, and says that
        // the files may not be the pinned ones.
        let java = cache.path().join("java");
        let warning = unpinned_warning(cache.path(), &java).unwrap().unwrap();
        assert!(warning.contains("corpus download java"), "{warning}");
        assert_eq!(unpinned_warning(cache.path(), cache.path()).unwrap(), None);
        run_check(cache.path(), Some(Path::new("java")), &report).unwrap();
    }

    #[test]
    fn a_scan_that_checks_no_unit_fails() {
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("kotlin");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("a.kts"), "println(1)").unwrap();
        std::fs::write(dir.join("b.kt"), "// FILE: b.kts\nprintln(1)\n").unwrap();
        for (path, reason) in [
            ("kotlin/a.kts", "unsupported file extension"),
            ("kotlin/b.kt", "kts-only-bundle"),
        ] {
            let report = cache.path().join("report.json");
            let err = run_check(cache.path(), Some(Path::new(path)), &report).unwrap_err();
            assert!(err.to_string().contains(reason), "{err}");
        }
    }

    #[test]
    fn a_run_that_stops_early_leaves_no_earlier_report() {
        let cache = tempfile::tempdir().unwrap();
        std::fs::create_dir(cache.path().join("java")).unwrap();
        let report = cache.path().join("report.json");
        std::fs::write(&report, "earlier").unwrap();
        assert!(run_check(cache.path(), Some(Path::new("java")), &report).is_err());
        assert!(!report.exists());
    }

    fn write_java(dir: &tempfile::TempDir, source: &str) -> CorpusProject {
        let file = dir.path().join("java/A.java");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, source).unwrap();
        extract_project(&file, dir.path())
    }

    fn javac_rejecting(path: &str, position: u32) -> JavacVerdicts {
        let sources = crate::corpus::upstream_sources("java").unwrap();
        let manifest = JavacManifest::new(
            25,
            1,
            &sources,
            vec![javac::Rejection {
                path: path.to_string(),
                position: Some(position),
                key: "compiler.err.expected".to_string(),
            }],
        );
        let raw = serde_json::to_string(&manifest).unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), raw).unwrap();
        JavacManifest::load(file.path()).unwrap()
    }

    fn javac_outcome(source: &str, javac: &JavacVerdicts, allowlist: &Allowlist) -> JavacOutcome {
        let dir = tempfile::tempdir().unwrap();
        let report = check_project(write_java(&dir, source), allowlist, javac, None);
        report.javac.expect("a whole Java file is compared").outcome
    }

    #[test]
    fn a_parse_error_on_a_file_javac_accepts_is_a_false_positive() {
        let accepted = JavacVerdicts::default();
        assert_eq!(
            javac_outcome("class A {}", &accepted, &Allowlist::default()),
            JavacOutcome::Agree
        );
        assert_eq!(
            javac_outcome("class A { int y = ; }", &accepted, &Allowlist::default()),
            JavacOutcome::FalsePositive
        );
    }

    #[test]
    fn an_allowlisted_invalid_file_is_not_a_false_positive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("allowlist.json");
        std::fs::write(
            &path,
            r#"{"schema_version": 1, "entries": [
                {"match": "java/A.java", "suppress": ["diagnostics"], "reason": "invalid on purpose"}
            ]}"#,
        )
        .unwrap();
        let listed = Allowlist::load(&path).unwrap();
        assert_eq!(
            javac_outcome("class A { int y = ; }", &JavacVerdicts::default(), &listed),
            JavacOutcome::AllowlistedFalsePositive
        );
    }

    #[test]
    fn javac_rejections_are_false_negatives_or_position_agreements() {
        let source = "class A { int y = ; }";
        let error_at = source.find(';').unwrap() as u32;
        assert_eq!(
            javac_outcome(
                "class A {}",
                &javac_rejecting("java/A.java", 5),
                &Allowlist::default()
            ),
            JavacOutcome::FalseNegative
        );
        assert_eq!(
            javac_outcome(
                source,
                &javac_rejecting("java/A.java", error_at),
                &Allowlist::default()
            ),
            JavacOutcome::Agree
        );
        assert_eq!(
            javac_outcome(
                source,
                &javac_rejecting("java/A.java", error_at + 500),
                &Allowlist::default()
            ),
            JavacOutcome::PositionMismatch
        );
    }

    #[test]
    fn a_split_bundle_is_not_compared_with_javac() {
        let dir = tempfile::tempdir().unwrap();
        let project = write_java(
            &dir,
            "// FILE: A.java\nclass A {}\n// FILE: B.java\nclass B {}\n",
        );
        assert!(project.whole_java_file().is_none());
        let report = check_project(
            project,
            &Allowlist::default(),
            &JavacVerdicts::default(),
            None,
        );
        assert!(report.javac.is_none());
    }

    #[test]
    fn javac_outcomes_accumulate_into_totals_and_only_false_positives_fail() {
        let outcomes = [
            (JavacOutcome::Agree, false),
            (JavacOutcome::AllowlistedFalsePositive, false),
            (JavacOutcome::FalseNegative, false),
            (JavacOutcome::PositionMismatch, false),
            (JavacOutcome::FalsePositive, true),
        ];
        let mut totals = ReportTotals::default();
        for (outcome, _) in outcomes {
            let mut report = project_report(vec![unit_report("A.java")]);
            report.javac = Some(javac::JavacComparison {
                outcome,
                vlie_position: None,
                javac_position: None,
                javac_key: None,
                allowlist_entry: None,
            });
            accumulate_totals(&mut totals, &report);
        }
        assert_eq!(totals.javac_compared, 5);
        assert_eq!(totals.javac_allowlisted, 1);
        assert_eq!(totals.javac_false_negatives, 1);
        assert_eq!(totals.javac_position_mismatches, 1);
        assert_eq!(totals.javac_false_positives, 1);
        for (outcome, fails) in outcomes {
            let mut totals = ReportTotals::default();
            let mut report = project_report(vec![unit_report("A.java")]);
            report.javac = Some(javac::JavacComparison {
                outcome,
                vlie_position: None,
                javac_position: None,
                javac_key: None,
                allowlist_entry: None,
            });
            accumulate_totals(&mut totals, &report);
            assert_eq!(ensure_no_failures(&totals).is_err(), fails, "{outcome:?}");
        }
    }

    #[test]
    fn unit_with_roundtrip_and_structural_failures_counts_once() {
        let mut unit = unit_report("A.java");
        unit.roundtrip_failure = Some("first diff at byte 3".to_string());
        unit.structural_failures = vec!["gap".to_string(), "overlap".to_string()];
        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &project_report(vec![unit]));
        assert_eq!(totals.failed_units, 1);
    }

    #[test]
    fn suppressed_diagnostics_accumulate_into_totals() {
        let mut unit = unit_report("A.java");
        unit.diagnostics_suppressed = 4;
        let mut totals = ReportTotals::default();
        accumulate_totals(&mut totals, &project_report(vec![unit]));
        assert_eq!(totals.diagnostics_suppressed, 4);
        assert_eq!(totals.diagnostics, 0);
    }
}

#[cfg(test)]
mod stack_size_tests {
    use super::write_stack_size_warning;

    #[test]
    fn stack_size_warning_writes_line_only_when_present() {
        let mut buf = Vec::new();
        write_stack_size_warning(None, &mut buf);
        assert!(buf.is_empty());

        write_stack_size_warning(Some("Ignoring VLIE_STACK_SIZE=8"), &mut buf);
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "Ignoring VLIE_STACK_SIZE=8\n"
        );
    }
}
