// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Building the `vlie` binary, checking one project with it, and turning the
//! result into that project's buffered report and artifact.

mod run;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use vlie_diagnostics::DiagnosticKind;

use super::baseline::{Baseline, BaselineEntry, compare, load_existing_baseline, write_baseline};
use super::environment::Environment;
use super::{CheckCorpusArgs, ProjectReport, artifact, cache, projects, stats};
use run::{CheckRun, crash_excerpt, run_vlie_check};

/// The workspace build command and the binary it produces.
fn vlie_build(root: &Path, profile: &str) -> (Command, PathBuf) {
    let mut command = Command::new("cargo");
    command
        .current_dir(root)
        .args(["build", "--profile", profile, "-p", "vlie", "-p", "vlied"]);
    (command, root.join("target").join(profile).join("vlie"))
}

/// Builds `vlie` and `vlied` with the selected profile in the workspace
/// and returns the path of `vlie`.
pub(super) fn build_vlie_binary(root: &Path, profile: &str) -> Result<PathBuf> {
    let _ = writeln!(std::io::stdout(), "Building vlie ({profile})...");
    let (mut command, binary) = vlie_build(root, profile);
    let status = command.status().context("failed to invoke cargo build")?;
    if !status.success() {
        bail!("cargo build --profile {profile} -p vlie -p vlied failed");
    }
    Ok(binary)
}

/// What the serial preparation and the run settled before a project is
/// checked.
pub(super) struct Preparation<'a> {
    /// Why the project's sync failed, when it did.
    pub(super) sync_error: Option<&'a str>,
    /// The environment measuring, or `None` when it has no identity.
    pub(super) environment: Option<&'a Environment>,
    /// The project's baseline file, which may not exist.
    pub(super) baseline: &'a Path,
    /// The digest of the binaries checking, or `None` for a run that neither
    /// reads nor fills the result cache.
    pub(super) binaries: Option<&'a str>,
}

/// A project's model as the check and its report see it.
struct ProjectModel {
    sync: artifact::SyncStatus,
    /// Why the sync failed or the model doesn't load.
    sync_error: Option<String>,
    /// The console's words for the model.
    status: &'static str,
    incomplete: IncompleteBuilds,
}

impl ProjectModel {
    /// The model in `dir`, after a preparation that ended with `sync_error`.
    fn load(dir: &Path, sync_error: Option<&str>) -> Self {
        // A model that doesn't load gives `vlie check` no classpath, so the
        // project counts as unsynced.
        let (model, load_error) = match vlie_sync_dispatch::load_project_config(dir) {
            Ok(model) => (model, None),
            Err(error) => (None, Some(error.to_string())),
        };
        Self {
            sync: if model.is_some() {
                artifact::SyncStatus::Synced
            } else {
                artifact::SyncStatus::Unsynced
            },
            // The preparation's error is the cause when both exist: a failed
            // sync leaves a model that is stale, unloadable or missing.
            sync_error: sync_error.map(str::to_owned).or(load_error),
            status: model
                .as_ref()
                .map_or("NOT SYNCED — no classpath", super::sync::model_status),
            incomplete: IncompleteBuilds::of(model.as_ref()),
        }
    }

    /// The line that opens the project's report when its model is missing or
    /// outdated, so every way a check ends shows why.
    fn sync_note(&self) -> String {
        self.sync_error
            .as_ref()
            .map(|error| format!("  sync or model load failed: {error}\n"))
            .unwrap_or_default()
    }
}

/// [`check_one`], with a failure to measure as the project's own report: it
/// ends that project and not the run, whose other projects keep theirs, and it
/// counts as a crash, so it never reads as a project without findings.
pub(super) fn check_project(
    binary: &Path,
    project: &projects::Project,
    dir: &Path,
    root: &Path,
    args: &CheckCorpusArgs,
    workers: usize,
    prepared: &Preparation<'_>,
) -> ProjectReport {
    check_one(binary, project, dir, root, args, workers, prepared).unwrap_or_else(|error| {
        unmeasured_report(
            project,
            dir,
            prepared.sync_error,
            prepared.environment,
            &error,
        )
    })
}

/// The report of a project that `error` kept from being measured.
pub(super) fn unmeasured_report(
    project: &projects::Project,
    dir: &Path,
    sync_error: Option<&str>,
    environment: Option<&Environment>,
    error: &anyhow::Error,
) -> ProjectReport {
    let model = ProjectModel::load(dir, sync_error);
    let mut artifact = blank_artifact(project.name, &model, environment);
    artifact.crashed = true;
    artifact.panic = Some(format!("{error:#}"));
    ProjectReport {
        stdout: model.sync_note(),
        stderr: format!("{} on {}: {error:#}\n", artifact.ending(), project.name),
        crashed: true,
        regressed: false,
        artifact,
    }
}

/// Checks one project against its baseline and buffers everything it prints,
/// or returns why the project couldn't be measured.
fn check_one(
    binary: &Path,
    project: &projects::Project,
    dir: &Path,
    root: &Path,
    args: &CheckCorpusArgs,
    workers: usize,
    prepared: &Preparation<'_>,
) -> Result<ProjectReport> {
    use std::fmt::Write as _;
    let Preparation {
        sync_error,
        environment,
        baseline: path,
        binaries,
    } = *prepared;
    let model = ProjectModel::load(dir, sync_error);
    let mut out = model.sync_note();
    let mut err = String::new();
    // A baseline that doesn't load fails the project before the check it would
    // make useless. A determinism check compares with none.
    let existing = if args.verify_determinism {
        None
    } else {
        load_existing_baseline(path)?
    };

    // Check the whole downloaded project, not a scoped subdirectory — a
    // same-module sibling package (`com.google.common.base` imported from
    // `com.google.common.collect`) is otherwise never indexed into the
    // workspace at all, showing as a false-positive unresolved import even with
    // every real dependency correctly resolved.
    let type_output = if args.record_types {
        let directory = root.join("tests/.cache/check-corpus/.types");
        std::fs::create_dir_all(&directory)?;
        let output = directory.join(format!("{}.json", project.name));
        // A prior night's capture must not stand in for the current run.
        match std::fs::remove_file(&output) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        Some(output)
    } else {
        None
    };
    let cache_key =
        binaries.and_then(|binaries| cache::key(binaries, dir, path, project.name, environment));
    let run = match cache_key.as_deref().and_then(|key| cache::load(root, key)) {
        Some(measured) => CheckRun {
            measured,
            signal: None,
            stderr: String::new(),
            cached: true,
        },
        None => {
            let run = run_vlie_check(binary, dir, workers, type_output.as_deref())?;
            // A crash says nothing about the next run, and the cache keeps
            // neither its signal nor its message.
            if let Some(key) = &cache_key
                && !run.crashed()
                && let Err(error) = cache::store(root, key, &run.measured)
            {
                let _ = writeln!(err, "  couldn't cache the result: {error:#}");
            }
            run
        }
    };

    // VLIE_PHASES reports the inference counter on stderr. Preserve the
    // count in each project's deterministic report without its phase time.
    if let Some(escaped) = run.stderr.lines().find_map(|line| {
        line.trim_start()
            .strip_prefix("phase inference ")?
            .split_whitespace()
            .find_map(|field| {
                field
                    .strip_prefix("escaped_solver_state=")?
                    .parse::<u64>()
                    .ok()
            })
    }) {
        let _ = writeln!(out, "  escaped_solver_state={escaped}");
    }

    if run.crashed() {
        return Ok(crash_report(project, &model, environment, &run, out));
    }

    if args.verify_determinism {
        let again = run_vlie_check(binary, dir, workers, None)?;
        if again.crashed() {
            return Ok(crash_report(project, &model, environment, &again, out));
        }
        let (first, second) = (&run.measured.diagnostics, &again.measured.diagnostics);
        let differs = first.len() != second.len()
            || std::iter::zip(first, second)
                .any(|(a, b)| BaselineEntry::of(a) != BaselineEntry::of(b));
        if differs {
            let _ = writeln!(
                err,
                "  NONDETERMINISTIC: two identical runs reported {} and {} diagnostic(s)",
                first.len(),
                second.len()
            );
        } else {
            let _ = writeln!(
                out,
                "  deterministic across two runs ({} diagnostic(s))",
                first.len()
            );
        }
        let mut artifact = run_artifact(project.name, &model, environment, &run);
        artifact.determinism = true;
        return Ok(ProjectReport {
            stdout: out,
            stderr: err,
            crashed: false,
            regressed: differs,
            artifact,
        });
    }

    let cache::CachedRun {
        lines, diagnostics, ..
    } = &run.measured;
    let lines = *lines;

    if args.update_baseline {
        // Only a missing baseline starts empty: one that exists and doesn't
        // load failed above, so an update never overwrites it.
        let existing = existing.unwrap_or_default();
        let comparison = compare(diagnostics, &existing);
        let exclusions = exclusion_reports(&existing, &comparison.excluded_counts);
        let diagnostics = comparison.counted;
        let excluded_paths = existing.excluded_paths;
        // A project `vlie check` panics on holds no stable baseline
        // (REQ-3759).
        let internal = [
            DiagnosticKind::JInternalError.code(),
            DiagnosticKind::KInternalError.code(),
        ];
        if let Some(error) = diagnostics
            .iter()
            .find(|d| internal.contains(&d.code.as_str()))
        {
            bail!(
                "{} is not updated: vlie reports the internal error {} at {}:{}, and a \
                 baseline never accepts one",
                path.display(),
                error.code,
                error.file,
                error.line
            );
        }
        let stats = stats::Stats::of(&diagnostics);
        let mut entries: Vec<BaselineEntry> = diagnostics.iter().map(BaselineEntry::of).collect();
        entries.sort();
        let baseline = Baseline {
            entries,
            excluded_paths,
            environment: environment.cloned(),
        };
        write_baseline(path, &baseline)?;
        let _ = writeln!(
            out,
            "Updated baseline: {} error(s), {} code(s)",
            baseline.entries.len(),
            stats.by_code.len()
        );
        let mut artifact = run_artifact(project.name, &model, environment, &run);
        apply_stats(&mut artifact, &stats, lines, diagnostics.len(), 0);
        artifact.baseline = baseline.entries.len();
        artifact.exclusions = exclusions;
        for exclusion in &artifact.exclusions {
            let _ = writeln!(out, "  {exclusion}");
        }
        return Ok(ProjectReport {
            stdout: out,
            stderr: err,
            crashed: false,
            regressed: false,
            artifact,
        });
    }

    // A project without a baseline file accepts no error, and says so; it
    // doesn't abort the run, whose other projects still compare.
    let has_baseline = existing.is_some();
    let baseline = existing.unwrap_or_else(|| {
        let _ = writeln!(
            err,
            "  no baseline at {} — run with --update-baseline first",
            path.display()
        );
        Baseline::default()
    });
    let result = compare(diagnostics, &baseline);
    let mut regressed = false;
    // A baseline recorded in another or an unknown environment measured a
    // possibly different classpath, so what only a like measurement can say,
    // fixed errors and per-code movement, is withheld. The exact-entry gate
    // above is independent of this: a stale baseline never excuses an error.
    let stale = has_baseline
        .then(|| staleness(&baseline, environment))
        .flatten();
    if let Some(why) = &stale {
        let _ = writeln!(
            out,
            "  baseline is stale: {why}; fixed errors and per-code movement are not compared"
        );
    }

    let _ = writeln!(
        out,
        "Errors: {} (baseline {})",
        result.counted.len(),
        baseline.entries.len()
    );
    let _ = writeln!(out, "  by severity: {}", run.measured.severities);
    if !result.added.is_empty() {
        let _ = writeln!(
            err,
            "  {} error(s) the baseline doesn't name:",
            result.added.len()
        );
        for entry in result.added.iter().take(artifact::LISTED_ENTRIES) {
            let _ = writeln!(err, "    {} {}:{}", entry.code, entry.file, entry.line);
        }
        if result.added.len() > artifact::LISTED_ENTRIES {
            let _ = writeln!(
                err,
                "    ... and {} more",
                result.added.len() - artifact::LISTED_ENTRIES
            );
        }
        regressed = true;
    }
    if stale.is_none() && !result.fixed.is_empty() {
        let _ = writeln!(
            out,
            "  {} baseline error(s) no longer reported; update the baseline when the owner asks",
            result.fixed.len()
        );
    }
    // Always print what the not-part-of-the-build exclusions dropped. An
    // exclusion that is never shown is an exclusion nobody re-reviews, and the
    // whole point of the `reason` field is that it stays in front of the
    // person reading the report.
    let exclusions = exclusion_reports(&baseline, &result.excluded_counts);
    for exclusion in &exclusions {
        let _ = writeln!(out, "  {exclusion}");
    }
    // Per-code attribution: which rule moved, not merely that a number did.
    let stats = stats::Stats::of(&result.counted);
    let baseline_by_code = baseline.by_code();
    let moved = stats::code_deltas(&stats.by_code, &baseline_by_code);
    if stale.is_none() && !moved.is_empty() && !baseline_by_code.is_empty() {
        let _ = writeln!(out, "  per-code movement:");
        for (code, was, now) in moved.iter().take(10) {
            let delta = *now as i64 - *was as i64;
            let _ = writeln!(out, "    {code:<8} {was:>7} -> {now:<7} ({delta:+})");
        }
    }

    if result.added.is_empty() {
        let _ = writeln!(out, "  OK");
    }

    // Health signals, so a result cannot read stronger than it is.
    let _ = writeln!(
        out,
        "  {} distinct (file, code), {} distinct code(s), {} file(s) with syntax errors, \
         {:.2} unresolved/kloc, {}",
        stats.distinct_file_code,
        stats.distinct_codes,
        stats.parse_failure_files,
        stats.unresolved_per_kloc(lines),
        model.status
    );
    if !stats.top_files.is_empty() {
        let _ = writeln!(out, "  most affected files:");
        for (file, count) in &stats.top_files {
            let _ = writeln!(out, "    {count:>6}  {file}");
        }
    }

    let mut artifact = run_artifact(project.name, &model, environment, &run);
    apply_stats(
        &mut artifact,
        &stats,
        lines,
        result.counted.len(),
        result.added.len(),
    );
    artifact.regressed = regressed;
    artifact.has_baseline = has_baseline;
    artifact.exclusions = exclusions;
    artifact.baseline = baseline.entries.len();
    if stale.is_none() {
        artifact.fixed = result.fixed.len();
        artifact.fixed_entries = result.fixed;
    }
    artifact.baseline_stale = stale;
    artifact.added_entries = result.added.iter().map(BaselineEntry::of).collect();
    artifact.added_diagnostics = result.added;

    Ok(ProjectReport {
        stdout: out,
        stderr: err,
        crashed: false,
        regressed,
        artifact,
    })
}

/// Why `baseline` is stale in `current`, or `None` when both measured in the
/// same environment (`REQ-3761`).
fn staleness(baseline: &Baseline, current: Option<&Environment>) -> Option<String> {
    Environment::compare(baseline.environment.as_ref(), current)
        .staleness()
        .map(str::to_owned)
}

/// The builds a model is incomplete in, each as `path: error`.
#[derive(Default)]
struct IncompleteBuilds {
    model_incomplete: bool,
    failed: Vec<String>,
    unresolved: Vec<String>,
}

impl IncompleteBuilds {
    fn of(model: Option<&vlie_sync_dispatch::ProjectConfig>) -> Self {
        let mut builds = Self {
            model_incomplete: model.is_some_and(|config| !config.is_complete()),
            ..Self::default()
        };
        for build in model.iter().flat_map(|config| &config.failed_builds) {
            let list = if build.unresolved_only {
                &mut builds.unresolved
            } else {
                &mut builds.failed
            };
            list.push(format!("{}: {}", build.path, build.error));
        }
        builds
    }
}

/// The report of a check that crashed: how the child ended and what it wrote.
fn crash_report(
    project: &projects::Project,
    model: &ProjectModel,
    environment: Option<&Environment>,
    run: &CheckRun,
    stdout: String,
) -> ProjectReport {
    use std::fmt::Write as _;
    let mut artifact = run_artifact(project.name, model, environment, run);
    artifact.crashed = true;
    artifact.panic = crash_excerpt(&run.stderr);
    let mut stderr = format!(
        "{} on {} — treating as a crash\n",
        artifact.ending(),
        project.name
    );
    if let Some(excerpt) = &artifact.panic {
        let _ = writeln!(stderr, "  child stderr:\n{excerpt}");
    }
    ProjectReport {
        stdout,
        stderr,
        crashed: true,
        regressed: false,
        artifact,
    }
}

/// A project artifact with everything `run` says before its diagnostics are
/// counted.
fn run_artifact(
    name: &str,
    model: &ProjectModel,
    environment: Option<&Environment>,
    run: &CheckRun,
) -> artifact::ProjectArtifact {
    let mut artifact = blank_artifact(name, model, environment);
    artifact.duration_secs = run.measured.duration_secs;
    artifact.peak_rss_bytes = run.measured.peak_rss_bytes;
    artifact.cache_hit = run.cached;
    artifact.lines = run.measured.lines;
    artifact.severities = (!run.crashed()).then_some(run.measured.severities);
    artifact.exit_code = run.signal.is_none().then_some(run.measured.exit_code);
    artifact.signal = run.signal;
    artifact
}

/// A project artifact with everything known before the project is checked.
fn blank_artifact(
    name: &str,
    model: &ProjectModel,
    environment: Option<&Environment>,
) -> artifact::ProjectArtifact {
    artifact::ProjectArtifact {
        name: name.to_string(),
        commit: String::new(),
        sync: model.sync,
        model_incomplete: model.incomplete.model_incomplete,
        determinism: false,
        exclusions: Vec::new(),
        download_secs: 0.0,
        sync_secs: 0.0,
        duration_secs: 0.0,
        peak_rss_bytes: 0,
        cache_hit: false,
        lines: 0,
        counted: 0,
        severities: None,
        by_code: Default::default(),
        distinct_file_code: 0,
        distinct_codes: 0,
        top_files: Vec::new(),
        parse_failure_files: 0,
        unresolved_per_kloc: 0.0,
        added: 0,
        regressed: false,
        crashed: false,
        panic: None,
        has_baseline: true,
        baseline: 0,
        added_entries: Vec::new(),
        added_diagnostics: Vec::new(),
        fixed: 0,
        fixed_entries: Vec::new(),
        environment: environment.cloned(),
        baseline_stale: None,
        exit_code: None,
        signal: None,
        sync_error: model.sync_error.clone(),
        failed_builds: model.incomplete.failed.clone(),
        unresolved_builds: model.incomplete.unresolved.clone(),
    }
}

fn exclusion_reports(baseline: &Baseline, counts: &[usize]) -> Vec<artifact::ExclusionReport> {
    baseline
        .excluded_paths
        .iter()
        .zip(counts)
        .map(|(excluded, count)| artifact::ExclusionReport {
            prefix: excluded.prefix.clone(),
            reason: excluded.reason.clone(),
            count: *count,
        })
        .collect()
}

fn apply_stats(
    into: &mut artifact::ProjectArtifact,
    stats: &stats::Stats,
    lines: u64,
    counted: usize,
    added: usize,
) {
    into.counted = counted;
    into.by_code = stats.by_code.clone();
    into.distinct_file_code = stats.distinct_file_code;
    into.distinct_codes = stats.distinct_codes;
    into.top_files = stats.top_files.clone();
    into.parse_failure_files = stats.parse_failure_files;
    into.unresolved_per_kloc = stats.unresolved_per_kloc(lines);
    into.added = added;
}

#[cfg(test)]
mod tests;
