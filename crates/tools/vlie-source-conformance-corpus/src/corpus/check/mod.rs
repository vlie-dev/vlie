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

pub mod failures;
pub mod hir;
pub mod javac;
pub mod report;
pub(crate) use self::stored::{StoredProject, StoredReport};
pub mod stored;
mod structural;
pub mod unit;

pub const REPORT_SCHEMA_VERSION: u32 = 4;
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

pub fn check_in(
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
pub fn unpinned_warning(cache_base: &Path, scan_dir: &Path) -> Result<Option<String>> {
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

pub fn check_paths(cache: &Path, path: Option<&Path>) -> Result<(PathBuf, PathBuf)> {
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
pub fn scan_scope(cache_base: &Path, scan_dir: &Path) -> String {
    let rel = scan_dir.strip_prefix(cache_base).unwrap_or(scan_dir);
    let mut scope = rel.to_string_lossy().replace('\\', "/");
    if !scope.is_empty() && !scope.ends_with('/') && !scan_dir.is_file() {
        scope.push('/');
    }
    scope
}

/// Fails on every broken invariant (`REQ-3700`) and on a parse error in a Java
/// file `javac` accepts (`REQ-8078`); other diagnostics never fail (`REQ-3701`).
pub fn ensure_no_failures(totals: &ReportTotals) -> Result<()> {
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

pub fn accumulate_totals(totals: &mut ReportTotals, project: &ProjectReport) {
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

pub fn check_project(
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
pub fn isolate_unit(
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

pub fn write_stack_size_warning(warning: Option<&str>, stderr: &mut dyn std::io::Write) {
    if let Some(warning) = warning {
        let _ = writeln!(stderr, "{warning}");
    }
}
