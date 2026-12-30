// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Building the `vlie` binary, running `vlie check` on one project, and turning
//! its result into that project's buffered report and artifact.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::baseline::{Baseline, BaselineEntry, compare, load_existing_baseline, write_baseline};
use super::environment::Environment;
use super::{CheckCorpusArgs, DiagnosticRecord, ProjectReport, artifact, cache, projects, stats};

/// The workspace extension notice accompanying the diagnostic stream.
#[derive(Deserialize)]
struct SkippedExtensions {
    skipped_extensions: Vec<String>,
    message: String,
}

/// The diagnostic shape read into a `DiagnosticRecord`.
#[derive(Deserialize)]
struct RawDiagnostic {
    file: String,
    code: String,
    severity: String,
    message: Option<String>,
    range: RawRange,
}

#[derive(Deserialize)]
struct RawRange {
    start: RawPosition,
}

#[derive(Deserialize)]
struct RawPosition {
    line: u32,
    character: Option<u32>,
}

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
    println!("Building vlie ({profile})...");
    let (mut command, binary) = vlie_build(root, profile);
    let status = command.status().context("failed to invoke cargo build")?;
    if !status.success() {
        bail!("cargo build --profile {profile} -p vlie -p vlied failed");
    }
    Ok(binary)
}

/// Runs `<binary> check --no-sync --format json --limit 0 <dir>`, returning its exit code and
/// every **error**-severity diagnostic, with `file` relativized to `dir` (so
/// baselines are portable across machines/CI runners, which see different
/// absolute download paths).
///
/// A warning, information or hint diagnostic is dropped here before any
/// counting, tolerance or unknown-code comparison sees it, because this
/// check tracks false-positive errors. See "Only `error`-severity
/// diagnostics are tracked" in `project/specs/SPC-0820-check-corpus-harness.md`.
/// One `vlie check` invocation's raw result.
struct CheckRun {
    exit_code: i32,
    /// The signal that ended the child, when one did.
    signal: Option<i32>,
    diagnostics: Vec<DiagnosticRecord>,
    lines: u64,
    peak_rss: u64,
    /// The child's stderr, kept so a crash reports its own panic message
    /// instead of requiring a manual re-run to see it.
    stderr: String,
}

/// The arguments every corpus `vlie check` starts with. `--no-sync` answers
/// from the model the serial preparation left: the checks run several at
/// once, so none may start a build or stop at a trust refusal (REQ-3751).
/// `--limit 0` lists every diagnostic, because each one is compared.
fn check_arguments() -> [&'static str; 7] {
    [
        "check",
        "--all",
        "--no-sync",
        "--format",
        "json",
        "--limit",
        "0",
    ]
}

fn run_vlie_check(
    binary: &Path,
    dir: &Path,
    workers: usize,
    type_output: Option<&Path>,
) -> Result<CheckRun> {
    // Under a peak-RSS reporter when this machine has one — see [`vlie_corpus::rusage`]
    // for why `getrusage(RUSAGE_CHILDREN)` cannot serve here, and why the
    // reporter is optional.
    let mut command = vlie_corpus::rusage::command_reporting_peak_rss(binary);
    command
        .args(check_arguments())
        // Only errors are counted, so anything else is produced, serialized,
        // piped and parsed purely to be dropped — and warnings outnumber errors
        // by one to two orders of magnitude on real projects. Result-neutral by
        // construction: this discards exactly what the loop below discarded.
        .args(["--min-severity", "error"])
        // The cores the harness doesn't spend on other projects.
        .arg("--jobs")
        .arg(workers.to_string())
        .arg("--project")
        .arg(dir);
    if let Some(path) = type_output {
        command
            .env("VLIE_NO_DAEMON", "1")
            .env("VLIE_ORACLE_TYPE_RECORDS", path);
    }
    let output = command
        .output()
        .with_context(|| format!("failed to run {}", binary.display()))?;

    let exit_code = output.status.code().unwrap_or(-1);
    if matches!(exit_code, 0 | 1)
        && let Some(path) = type_output
    {
        let input = std::fs::read(path)
            .with_context(|| format!("reading corpus type records {}", path.display()))?;
        let mut records: Vec<vlie_common::inferred_types::TypeRecord> =
            vlie_common::inferred_types::decode_type_json(&input)
                .context("decoding corpus type records")?;
        let prefix = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        for record in &mut records {
            record.range.file = relativize(&record.range.file, &prefix);
        }
        let output = std::fs::File::create(path)?;
        let mut output = std::io::BufWriter::new(output);
        serde_json::to_writer(&mut output, &records)?;
        output.flush()?;
    }
    #[cfg(unix)]
    let own_signal = std::os::unix::process::ExitStatusExt::signal(&output.status);
    #[cfg(not(unix))]
    let own_signal = None;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    // GNU `time` exits normally with 128 plus the signal that killed its
    // child, and says so on stderr, where BSD `time` re-raises the signal.
    let signal = own_signal.or_else(|| parse_terminating_signal(&stderr));
    let dir_prefix = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());

    let mut diagnostics = Vec::new();
    for line in stdout.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let raw: RawDiagnostic = match serde_json::from_str(line) {
            Ok(raw) => raw,
            Err(error) => {
                // A notice is the only other record in the JSON stream. The
                // CLI prints the same notice to stderr, retained in CheckRun.
                let notice: SkippedExtensions = serde_json::from_str(line)
                    .with_context(|| format!("failed to parse diagnostic line: {line}: {error}"))?;
                if notice.skipped_extensions.is_empty() || notice.message.is_empty() {
                    bail!("empty skipped-extension notice: {line}");
                }
                continue;
            }
        };
        // The engine applies the floor now, so this only guards against an
        // older binary on the PATH.
        if raw.severity != "error" {
            continue;
        }
        diagnostics.push(DiagnosticRecord {
            file: relativize(&raw.file, &dir_prefix),
            // `vlie check` numbers lines from 0.
            line: raw.range.start.line + 1,
            code: raw.code,
            severity: raw.severity,
            column: raw
                .range
                .start
                .character
                .and_then(|column| column.checked_add(1)),
            message: raw.message,
        });
    }
    Ok(CheckRun {
        exit_code,
        signal,
        diagnostics,
        lines: parse_lines(&stderr),
        peak_rss: parse_peak_rss(&stderr),
        stderr,
    })
}

/// The signal GNU `time` reports its child was killed by, from its
/// `Command terminated by signal N` line.
fn parse_terminating_signal(stderr: &str) -> Option<i32> {
    stderr
        .lines()
        .find_map(|line| line.trim().strip_prefix("Command terminated by signal "))
        .and_then(|n| n.trim().parse().ok())
}

/// Peak resident set, in bytes, from `/usr/bin/time`'s report.
///
/// BSD `time -l` prints bytes; GNU `time -v` prints kbytes. Returns 0 when
/// neither appears, so a platform with neither simply records no memory rather
/// than failing the run.
fn parse_peak_rss(stderr: &str) -> u64 {
    for line in stderr.lines() {
        let lower = line.to_ascii_lowercase();
        if !lower.contains("maximum resident set size") {
            continue;
        }
        let kbytes = lower.contains("kbytes");
        if let Some(value) = line
            .split_whitespace()
            .find_map(|t| t.trim_end_matches(':').parse::<u64>().ok())
        {
            return if kbytes { value * 1024 } else { value };
        }
    }
    0
}

/// Source lines from `vlie check`'s own summary line, so the harness does not
/// re-derive a number the engine already reports.
fn parse_lines(stderr: &str) -> u64 {
    stderr
        .lines()
        .find_map(|line| line.trim().strip_prefix("Analyzed "))
        .and_then(|rest| rest.split(',').nth(1))
        .and_then(|field| field.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Strips `dir_prefix` (and a leading separator) off `file`, if present.
fn relativize(file: &str, dir_prefix: &Path) -> String {
    let prefix = dir_prefix.to_string_lossy();
    file.strip_prefix(prefix.as_ref())
        .map(|s| s.trim_start_matches('/').to_string())
        .unwrap_or_else(|| file.to_string())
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
}

/// Check one project and buffer everything it would have printed.
///
/// Returns the same text, exit-status contributions and baseline side effects as
/// the sequential form; only the moment of printing moves.
pub(super) fn check_one(
    binary: &Path,
    project: &projects::Project,
    dir: &Path,
    root: &Path,
    args: &CheckCorpusArgs,
    workers: usize,
    prepared: &Preparation<'_>,
) -> Result<ProjectReport> {
    let Preparation {
        sync_error,
        environment,
        baseline: path,
    } = *prepared;
    use std::fmt::Write as _;
    let mut out = String::new();
    let mut err = String::new();
    let started = std::time::Instant::now();

    // A model that doesn't load gives `vlie check` no classpath, so the
    // project counts as unsynced.
    let (model, load_error) = match vlie_project::load_project_config(dir) {
        Ok(model) => (model, None),
        Err(error) => (None, Some(error.to_string())),
    };
    // The preparation's error is the cause when both exist: a failed sync
    // leaves a model that is stale, unloadable or missing. It opens the
    // report, so every way out of this function shows it.
    let sync_error = sync_error.map(str::to_owned).or(load_error);
    // From here the artifact names the combined cause.
    let prepared = &Preparation {
        sync_error: sync_error.as_deref(),
        ..*prepared
    };
    if let Some(error) = &sync_error {
        let _ = writeln!(out, "  sync or model load failed: {error}");
    }
    let sync = if model.is_some() {
        artifact::SyncStatus::Synced
    } else {
        artifact::SyncStatus::Unsynced
    };
    let incomplete = IncompleteBuilds::of(model.as_ref());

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
    let cache_key = (!args.no_cache && !args.verify_determinism && !args.record_types)
        .then(|| cache::key(binary, dir, path, project.name, environment))
        .flatten();
    let cached = cache_key.as_deref().and_then(|k| cache::load(root, k));
    let cache_hit = cached.is_some();
    let run = match cached {
        Some(hit) => CheckRun {
            exit_code: hit.exit_code,
            signal: None,
            diagnostics: hit.diagnostics,
            lines: hit.lines,
            peak_rss: 0,
            stderr: String::new(),
        },
        None => {
            let run = run_vlie_check(binary, dir, workers, type_output.as_deref())?;
            if let Some(key) = &cache_key {
                cache::store(
                    root,
                    key,
                    &cache::CachedRun {
                        exit_code: run.exit_code,
                        lines: run.lines,
                        diagnostics: run.diagnostics.clone(),
                    },
                )?;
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

    if args.verify_determinism {
        let again = run_vlie_check(binary, dir, workers, None)?;
        let differs = again.diagnostics.len() != run.diagnostics.len()
            || std::iter::zip(&again.diagnostics, &run.diagnostics)
                .any(|(a, b)| BaselineEntry::of(a) != BaselineEntry::of(b));
        if differs {
            let _ = writeln!(
                err,
                "  NONDETERMINISTIC: two identical runs reported {} and {} diagnostic(s)",
                run.diagnostics.len(),
                again.diagnostics.len()
            );
        } else {
            let _ = writeln!(
                out,
                "  deterministic across two runs ({} diagnostic(s))",
                run.diagnostics.len()
            );
        }
        let mut artifact = blank_artifact(
            project.name,
            sync,
            started,
            &run,
            cache_hit,
            &incomplete,
            prepared,
        );
        artifact.determinism = true;
        return Ok(ProjectReport {
            stdout: out,
            stderr: err,
            crashed: false,
            regressed: differs,
            artifact,
        });
    }

    let CheckRun {
        exit_code,
        diagnostics,
        ..
    } = &run;
    let (exit_code, diagnostics) = (*exit_code, diagnostics.clone());

    // 0 = no diagnostics, 1 = diagnostics found — both are `vlie check` running
    // successfully. Anything else (panic, SIGSEGV via signal exit, clap usage
    // error) means the tool itself failed on this project.
    if exit_code != 0 && exit_code != 1 {
        // The child's own stderr carries the panic message and backtrace, so
        // the crash reports its diagnosis rather than only its exit code.
        let tail: String = run
            .stderr
            .lines()
            .rev()
            .take(20)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        let mut artifact = blank_artifact(
            project.name,
            sync,
            started,
            &run,
            cache_hit,
            &incomplete,
            prepared,
        );
        let _ = writeln!(
            err,
            "{} on {} — treating as a crash",
            artifact.ending(),
            project.name
        );
        if !tail.trim().is_empty() {
            let _ = writeln!(err, "  child stderr:\n{tail}");
        }
        artifact.crashed = true;
        artifact.panic = (!tail.trim().is_empty()).then_some(tail);
        return Ok(ProjectReport {
            stdout: out,
            stderr: err,
            crashed: true,
            regressed: false,
            artifact,
        });
    }

    if args.update_baseline {
        // Only a missing baseline starts empty; one that exists but doesn't
        // load is an error, so an update never overwrites it.
        let existing = load_existing_baseline(path)?.unwrap_or_default();
        let comparison = compare(&diagnostics, &existing);
        let exclusions = exclusion_reports(&existing, &comparison.excluded_counts);
        let diagnostics = comparison.counted;
        let excluded_paths = existing.excluded_paths;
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
        let mut artifact = blank_artifact(
            project.name,
            sync,
            started,
            &run,
            cache_hit,
            &incomplete,
            prepared,
        );
        apply_stats(&mut artifact, &stats, run.lines, diagnostics.len(), 0);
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
    let existing = load_existing_baseline(path)?;
    let has_baseline = existing.is_some();
    let baseline = existing.unwrap_or_else(|| {
        let _ = writeln!(
            err,
            "  no baseline at {} — run with --update-baseline first",
            path.display()
        );
        Baseline::default()
    });
    let result = compare(&diagnostics, &baseline);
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
        stats.unresolved_per_kloc(run.lines),
        model
            .as_ref()
            .map_or("NOT SYNCED — no classpath", super::sync::model_status)
    );
    if !stats.top_files.is_empty() {
        let _ = writeln!(out, "  most affected files:");
        for (file, count) in &stats.top_files {
            let _ = writeln!(out, "    {count:>6}  {file}");
        }
    }

    let mut artifact = blank_artifact(
        project.name,
        sync,
        started,
        &run,
        cache_hit,
        &incomplete,
        prepared,
    );
    apply_stats(
        &mut artifact,
        &stats,
        run.lines,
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
    fn of(model: Option<&vlie_project::ProjectConfig>) -> Self {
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

/// A project artifact with everything known before the diagnostics are counted.
fn blank_artifact(
    name: &str,
    sync: artifact::SyncStatus,
    started: std::time::Instant,
    run: &CheckRun,
    cache_hit: bool,
    incomplete: &IncompleteBuilds,
    prepared: &Preparation<'_>,
) -> artifact::ProjectArtifact {
    artifact::ProjectArtifact {
        name: name.to_string(),
        commit: String::new(),
        sync,
        model_incomplete: incomplete.model_incomplete,
        determinism: false,
        exclusions: Vec::new(),
        duration_secs: started.elapsed().as_secs_f64(),
        peak_rss_bytes: run.peak_rss,
        cache_hit,
        lines: run.lines,
        counted: 0,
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
        environment: prepared.environment.cloned(),
        baseline_stale: None,
        exit_code: run.signal.is_none().then_some(run.exit_code),
        signal: run.signal,
        sync_error: prepared.sync_error.map(str::to_owned),
        failed_builds: incomplete.failed.clone(),
        unresolved_builds: incomplete.unresolved.clone(),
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
