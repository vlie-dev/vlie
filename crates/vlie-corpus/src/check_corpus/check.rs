// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Building the `vlie` binary, running `vlie check` on one project, and turning
//! its result into that project's buffered report and artifact.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::baseline::{
    Baseline, BaselineEntry, compare, is_under, load_existing_baseline, write_baseline,
};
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
    range: RawRange,
}

#[derive(Deserialize)]
struct RawRange {
    start: RawPosition,
}

#[derive(Deserialize)]
struct RawPosition {
    line: u32,
}

/// Builds `vlie` and its engine `vlied` in release mode (idempotent — cargo no-ops if
/// already up to date) and returns the path of `vlie`.
pub(super) fn build_vlie_binary(profile: &str) -> Result<PathBuf> {
    println!("Building vlie ({profile})...");
    let status = Command::new("cargo")
        .args(["build", "--profile", profile, "-p", "vlie", "-p", "vlied"])
        .status()
        .context("failed to invoke cargo build")?;
    if !status.success() {
        bail!("cargo build --profile {profile} -p vlie -p vlied failed");
    }
    Ok(Path::new("target").join(profile).join("vlie"))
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

fn run_vlie_check(binary: &Path, dir: &Path, workers: usize) -> Result<CheckRun> {
    // Under a peak-RSS reporter when this machine has one — see [`vlie_corpus::rusage`]
    // for why `getrusage(RUSAGE_CHILDREN)` cannot serve here, and why the
    // reporter is optional.
    let output = vlie_corpus::rusage::command_reporting_peak_rss(binary)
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
        .arg(dir)
        .output()
        .with_context(|| format!("failed to run {}", binary.display()))?;

    let exit_code = output.status.code().unwrap_or(-1);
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
    let cache_key = (!args.no_cache && !args.verify_determinism)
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
            let run = run_vlie_check(binary, dir, workers)?;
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
        let again = run_vlie_check(binary, dir, workers)?;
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
        return Ok(ProjectReport {
            stdout: out,
            stderr: err,
            crashed: false,
            regressed: differs,
            artifact: blank_artifact(
                project.name,
                sync,
                started,
                &run,
                cache_hit,
                &incomplete,
                prepared,
            ),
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
        let existing = load_existing_baseline(path)?;
        // Carry the existing not-part-of-the-build exclusions through the
        // recompute, so an excluded diagnostic doesn't come back as an entry.
        let excluded_paths = existing.map(|b| b.excluded_paths).unwrap_or_default();
        let diagnostics: Vec<DiagnosticRecord> = diagnostics
            .into_iter()
            .filter(|d| !excluded_paths.iter().any(|e| is_under(&d.file, &e.prefix)))
            .collect();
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
    for (excluded, count) in baseline.excluded_paths.iter().zip(&result.excluded_counts) {
        if *count == 0 {
            let _ = writeln!(
                out,
                "  excluded path '{}' matched no diagnostics — remove it from the baseline ({})",
                excluded.prefix, excluded.reason
            );
        } else {
            let _ = writeln!(
                out,
                "  excluded {count} diagnostic(s) under '{}' — {}",
                excluded.prefix, excluded.reason
            );
        }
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
    if !stats.top_files.is_empty() && result.counted.len() > 20 {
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
    artifact.baseline = baseline.entries.len();
    if stale.is_none() {
        artifact.fixed = result.fixed.len();
        artifact.fixed_entries = result.fixed;
    }
    artifact.baseline_stale = stale;
    artifact.added_entries = result.added;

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
    failed: Vec<String>,
    unresolved: Vec<String>,
}

impl IncompleteBuilds {
    fn of(model: Option<&vlie_project::ProjectConfig>) -> Self {
        let mut builds = Self::default();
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
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn corpus_check_accepts_skipped_extension_notices() {
        let dir = tempfile::tempdir().unwrap();
        let tools = tempfile::tempdir().unwrap();
        let binary = tools.path().join("vlie");
        vlie_test_support::write_executable(&binary, r#"#!/bin/sh
printf '%s\n' '{"message":"skipped","skipped_extensions":["own"]}' '{"file":"A.java","code":"J06005","severity":"error","range":{"start":{"line":0}}}'
exit 1
"#).unwrap();
        let run = run_vlie_check(&binary, dir.path(), 1).unwrap();
        assert_eq!(run.diagnostics.len(), 1);
        assert_eq!(run.diagnostics[0].code, "J06005");
        assert_eq!(run.exit_code, 1);
    }

    /// A build that failed is listed apart from one that only left
    /// dependencies unresolved.
    #[test]
    fn incomplete_builds_are_split_by_kind() {
        let model = serde_json::from_str(
            r#"{"version": 2, "modules": [], "failed_builds": [
              {"path": "app", "error": "boom"},
              {"path": ".", "error": "module :a: 1", "unresolved_only": true}]}"#,
        )
        .unwrap();
        let builds = IncompleteBuilds::of(Some(&model));
        assert_eq!(builds.failed, ["app: boom"]);
        assert_eq!(builds.unresolved, [".: module :a: 1"]);
        assert!(IncompleteBuilds::of(None).failed.is_empty());
    }

    /// REQ-3751: a corpus check answers from the model the serial
    /// preparation left, so the checks that run at once start no build.
    #[test]
    fn a_corpus_check_never_syncs() {
        let arguments = check_arguments();
        assert_eq!(arguments[0], "check");
        assert!(arguments.contains(&"--no-sync"), "{arguments:?}");
        assert!(arguments.ends_with(&["--limit", "0"]), "{arguments:?}");
    }

    /// GNU `time` reports the signal that killed its child, which then reads
    /// as an out-of-memory kill where BSD `time` would re-raise it.
    #[test]
    fn gnu_times_terminating_signal_is_read_from_stderr() {
        let stderr =
            "\tCommand terminated by signal 9\n\tMaximum resident set size (kbytes): 7000000\n";
        assert_eq!(parse_terminating_signal(stderr), Some(9));
        assert_eq!(
            parse_terminating_signal("Analyzed 3 file(s), 10 line(s)"),
            None
        );
    }

    /// Checks the project in `dir` with a stand-in `vlie` that runs `script`,
    /// after a preparation that ended with `sync_error`, against the baseline
    /// at `baseline` in `environment`.
    #[cfg(unix)]
    fn check_with(
        dir: &Path,
        script: &str,
        update_baseline: bool,
        verify_determinism: bool,
        sync_error: Option<&str>,
        environment: Option<&Environment>,
        baseline: &Path,
    ) -> Result<ProjectReport> {
        let tools = tempfile::TempDir::new().unwrap();
        let binary = tools.path().join("vlie");
        vlie_test_support::write_executable(&binary, format!("#!/bin/sh\n{script}\n")).unwrap();
        let args = CheckCorpusArgs {
            update_baseline,
            project: None,
            language: None,
            verify_determinism,
            no_cache: true,
            resync: false,
            detach: false,
            profile: "release".to_string(),
            vlie: None,
            jobs: None,
            prepare: false,
            list: false,
        };
        let project = projects::all().next().unwrap();
        let prepared = Preparation {
            sync_error,
            environment,
            baseline,
        };
        check_one(&binary, project, dir, tools.path(), &args, 1, &prepared)
    }

    /// Checks the project in `dir` with no baseline, in no environment.
    #[cfg(unix)]
    fn report_of(
        dir: &Path,
        script: &str,
        verify_determinism: bool,
        sync_error: Option<&str>,
    ) -> ProjectReport {
        let none = dir.join("no-baseline.json");
        check_with(
            dir,
            script,
            false,
            verify_determinism,
            sync_error,
            None,
            &none,
        )
        .unwrap()
    }

    #[test]
    #[cfg(unix)]
    fn corpus_report_preserves_the_escape_counter_from_phase_measurement() {
        let dir = tempfile::TempDir::new().unwrap();
        let report = report_of(
            dir.path(),
            "printf '%s\\n' '  phase inference 0.123s bodies_inferred=20 escaped_solver_state=3' >&2",
            false,
            None,
        );
        assert!(report.stdout.contains("  escaped_solver_state=3\n"));
        assert!(!report.stdout.contains("0.123s"));
        let unmeasured = report_of(dir.path(), "exit 0", false, None);
        assert!(!unmeasured.stdout.contains("escaped_solver_state="));
    }

    /// REQ-7925: a model that doesn't load, and a preparation that failed, are
    /// named in the project's printed report and in its artifact, however the
    /// check ends. The preparation's error wins over the load error.
    #[test]
    #[cfg(unix)]
    fn the_report_and_artifact_name_why_a_project_has_no_model() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        let invalid = r#"{"version": 3, "modules": [{"id": ":nested",
            "source_roots": [{"path": "../outside/src", "kind": "main"}]}]}"#;
        std::fs::write(dir.path().join(".vlie/project.json"), invalid).unwrap();
        let rule = "invalid source path or archive reference (module `:nested`)";

        // A completed run, a crash, and the determinism comparison.
        for (script, verify) in [("exit 0", false), ("exit 101", false), ("exit 0", true)] {
            let report = report_of(dir.path(), script, verify, None);
            assert!(report.stdout.contains(rule), "{}", report.stdout);
            let recorded = report.artifact.sync_error.unwrap();
            assert!(recorded.contains(rule), "{recorded}");
            assert_eq!(report.artifact.sync, artifact::SyncStatus::Unsynced);
        }

        // What a sync that built that model ends with, having written nothing.
        std::fs::remove_file(dir.path().join(".vlie/project.json")).unwrap();
        let model: vlie_project::ProjectConfig = serde_json::from_str(invalid).unwrap();
        let error = vlie_project::write_project_config(dir.path(), &model)
            .unwrap_err()
            .to_string();
        for load_fails in [false, true] {
            if load_fails {
                std::fs::write(dir.path().join(".vlie/project.json"), "{").unwrap();
            }
            let report = report_of(dir.path(), "exit 0", false, Some(&error));
            assert!(report.stdout.contains(&error), "{}", report.stdout);
            assert_eq!(report.artifact.sync_error.as_ref(), Some(&error));
        }
    }

    /// REQ-3761: a baseline recorded elsewhere, or with no environment, is
    /// stale.
    #[test]
    fn a_baseline_from_another_or_an_unknown_environment_is_stale() {
        use super::super::environment::tests::env;
        let here = env("laptop", "jdk21");
        let mut baseline = Baseline::default();
        assert!(staleness(&baseline, Some(&here)).is_some(), "legacy");
        baseline.environment = Some(env("ci", "jdk21"));
        assert!(staleness(&baseline, Some(&here)).is_some(), "other machine");
        baseline.environment = Some(here.clone());
        assert_eq!(staleness(&baseline, Some(&here)), None);
        assert!(staleness(&baseline, None).is_some(), "no current identity");
    }

    /// A stand-in `vlie` that reports one error, `J06004` at `A.java:3`.
    #[cfg(unix)]
    const ONE_ERROR: &str = concat!(
        r#"echo '{"file":"A.java","code":"J06004","severity":"error","#,
        r#""range":{"start":{"line":2}}}'; exit 1"#
    );

    /// A baseline file naming the given `(file, line, code)` entries,
    /// recorded in `environment`.
    #[cfg(unix)]
    fn baseline_file(
        dir: &Path,
        entries: &[(&str, u32, &str)],
        environment: Option<&Environment>,
    ) -> PathBuf {
        let baseline = Baseline {
            entries: entries
                .iter()
                .map(|(file, line, code)| BaselineEntry {
                    file: (*file).to_string(),
                    line: *line,
                    code: (*code).to_string(),
                })
                .collect(),
            excluded_paths: Vec::new(),
            environment: environment.cloned(),
        };
        let path = dir.join("baseline.json");
        write_baseline(&path, &baseline).unwrap();
        path
    }

    /// REQ-3761: a stale baseline withholds what only a like measurement can
    /// say, and still fails an error it doesn't name (REQ-3758, REQ-9708).
    #[test]
    #[cfg(unix)]
    fn a_stale_baseline_withholds_fixed_errors_and_still_gates_new_ones() {
        use super::super::environment::tests::env;
        let (here, elsewhere) = (env("laptop", "jdk21"), env("ci", "jdk21"));
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let stale = |entries: &[(&str, u32, &str)]| {
            let path = baseline_file(files.path(), entries, Some(&elsewhere));
            check_with(
                project.path(),
                ONE_ERROR,
                false,
                false,
                None,
                Some(&here),
                &path,
            )
            .unwrap()
        };

        // The baseline names the error and one that vanished.
        let report = stale(&[("A.java", 3, "J06004"), ("B.java", 1, "J06004")]);
        let a = &report.artifact;
        assert!(!report.regressed);
        assert_eq!((a.added, a.fixed), (0, 0), "fixed is withheld");
        assert!(a.fixed_entries.is_empty());
        assert!(a.baseline_stale.is_some());
        assert!(
            report.stdout.contains("baseline is stale"),
            "{}",
            report.stdout
        );
        assert!(
            !report.stdout.contains("no longer reported"),
            "{}",
            report.stdout
        );

        // The baseline doesn't name the error: stale or not, it fails.
        let report = stale(&[("B.java", 1, "J06004")]);
        assert!(report.regressed);
        assert_eq!(report.artifact.added, 1);
        assert_eq!(report.artifact.added_entries.len(), 1);
        assert!(report.artifact.baseline_stale.is_some());
    }

    #[test]
    #[cfg(unix)]
    fn a_stale_baseline_names_its_required_machine_and_toolchain_before_reporting_errors() {
        use super::super::environment::tests::env;
        let recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
        let current = env(
            "github-actions-ubuntu-24.04",
            "linux-x86_64-117216f71a0df925",
        );
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let path = baseline_file(files.path(), &[("B.java", 1, "J06004")], Some(&recorded));
        let report = check_with(
            project.path(),
            ONE_ERROR,
            false,
            false,
            None,
            Some(&current),
            &path,
        )
        .unwrap();

        assert!(report.regressed);
        assert_eq!(report.artifact.added, 1);
        let stale = report
            .artifact
            .baseline_stale
            .as_deref()
            .expect("baseline recorded on another machine is stale");
        assert!(stale.contains("arm64-worker"), "{stale}");
        assert!(stale.contains("linux-aarch64-7ea5bc1988f5de60"), "{stale}");
        assert!(stale.contains("github-actions-ubuntu-24.04"), "{stale}");
        assert!(stale.contains("linux-x86_64-117216f71a0df925"), "{stale}");

        let stale_pos = report
            .stdout
            .find("baseline is stale:")
            .expect("stale notice on stdout");
        let errors_pos = report
            .stdout
            .find("Errors:")
            .expect("error summary on stdout");
        assert!(stale_pos < errors_pos, "{}", report.stdout);
        let before_errors = &report.stdout[stale_pos..errors_pos];
        assert!(before_errors.contains("arm64-worker"), "{before_errors}");
        assert!(
            before_errors.contains("linux-aarch64-7ea5bc1988f5de60"),
            "{before_errors}"
        );
        assert!(
            report.stderr.contains("error(s) the baseline doesn't name"),
            "{}",
            report.stderr
        );
    }

    /// Per-code movement is a comparison, so a stale baseline withholds it.
    #[test]
    #[cfg(unix)]
    fn per_code_movement_is_reported_only_against_a_like_baseline() {
        use super::super::environment::tests::env;
        let (here, elsewhere) = (env("laptop", "jdk21"), env("ci", "jdk21"));
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        // One error of another code was accepted; this run reports J06004.
        let entries = [("A.java", 3, "J06004"), ("C.java", 1, "J01001")];
        for (recorded, moved) in [(&here, true), (&elsewhere, false)] {
            let path = baseline_file(files.path(), &entries, Some(recorded));
            let report = check_with(
                project.path(),
                ONE_ERROR,
                false,
                false,
                None,
                Some(&here),
                &path,
            )
            .unwrap();
            assert_eq!(report.stdout.contains("per-code movement:"), moved);
            assert_eq!(report.stdout.contains("no longer reported"), moved);
            assert_eq!(report.artifact.fixed, usize::from(moved));
            assert_eq!(report.artifact.baseline_stale.is_some(), !moved);
        }
    }

    /// A matching baseline is not stale, reports what vanished, and stamps
    /// the artifact with the environment that measured it.
    #[test]
    #[cfg(unix)]
    fn a_matching_baseline_reports_fixed_errors_and_the_artifact_is_stamped() {
        use super::super::environment::tests::env;
        let here = env("laptop", "jdk21");
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let path = baseline_file(
            files.path(),
            &[("A.java", 3, "J06004"), ("B.java", 1, "J06004")],
            Some(&here),
        );
        let report = check_with(
            project.path(),
            ONE_ERROR,
            false,
            false,
            None,
            Some(&here),
            &path,
        )
        .unwrap();
        let a = &report.artifact;
        assert_eq!((a.added, a.fixed), (0, 1));
        assert_eq!(a.baseline_stale, None);
        assert_eq!(a.environment.as_ref(), Some(&here));
        assert!(
            report.stdout.contains("no longer reported"),
            "{}",
            report.stdout
        );

        // A crash and the determinism comparison stamp it too.
        let none = files.path().join("none.json");
        for (script, verify) in [("exit 101", false), ("exit 0", true)] {
            let report = check_with(
                project.path(),
                script,
                false,
                verify,
                None,
                Some(&here),
                &none,
            )
            .unwrap();
            assert_eq!(report.artifact.environment.as_ref(), Some(&here));
        }
        let report = check_with(project.path(), "exit 0", false, false, None, None, &none).unwrap();
        assert_eq!(
            report.artifact.environment, None,
            "unknown is recorded as such"
        );
    }

    /// `--update-baseline` stamps the environment, keeps the exclusions, and
    /// never overwrites a baseline that doesn't load.
    #[test]
    #[cfg(unix)]
    fn update_baseline_stamps_the_environment_and_leaves_an_invalid_file_alone() {
        use super::super::environment::tests::env;
        let here = env("laptop", "jdk21");
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let path = files.path().join("baseline.json");

        // No file yet: the update starts from an empty baseline.
        check_with(
            project.path(),
            ONE_ERROR,
            true,
            false,
            None,
            Some(&here),
            &path,
        )
        .unwrap();
        let written = load_existing_baseline(&path).unwrap().unwrap();
        assert_eq!(written.environment.as_ref(), Some(&here));
        assert_eq!(written.entries.len(), 1);

        // Invalid files stay byte for byte.
        for invalid in [
            "{ not json".to_string(),
            r#"{"excluded_paths": [{"prefix": "gen", "reason": "  "}]}"#.to_string(),
        ] {
            std::fs::write(&path, &invalid).unwrap();
            let result = check_with(
                project.path(),
                ONE_ERROR,
                true,
                false,
                None,
                Some(&here),
                &path,
            );
            assert!(result.is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), invalid);
        }
    }

    /// REQ-3753: each run prints every exclusion's drop count, and a prefix
    /// that matched nothing is reported without failing the run.
    #[test]
    #[cfg(unix)]
    fn each_exclusion_prints_its_drop_count_or_a_stale_notice() {
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let path = files.path().join("baseline.json");
        std::fs::write(
            &path,
            r#"{"excluded_paths": [
                {"prefix": "gen", "reason": "generated by the build"},
                {"prefix": "gone", "reason": "removed upstream"}]}"#,
        )
        .unwrap();
        let script = concat!(
            r#"echo '{"file":"gen/G.java","code":"J06004","severity":"error","#,
            r#""range":{"start":{"line":0}}}'; exit 1"#
        );
        let report = check_with(project.path(), script, false, false, None, None, &path).unwrap();
        assert!(
            report
                .stdout
                .contains("excluded 1 diagnostic(s) under 'gen' — generated by the build"),
            "{}",
            report.stdout
        );
        assert!(
            report
                .stdout
                .contains("excluded path 'gone' matched no diagnostics"),
            "{}",
            report.stdout
        );
        assert!(!report.regressed, "a stale prefix does not fail the run");
    }

    #[test]
    fn relativize_strips_the_download_directory_prefix() {
        let dir = Path::new("/home/ci/tests/.cache/check-corpus/small-java-util");
        let file = "/home/ci/tests/.cache/check-corpus/small-java-util/com/example/Foo.java";
        assert_eq!(relativize(file, dir), "com/example/Foo.java");
    }

    #[test]
    fn relativize_leaves_a_path_without_the_prefix_unchanged() {
        let dir = Path::new("/home/ci/tests/.cache/check-corpus/small-java-util");
        let file = "/somewhere/else/Foo.java";
        assert_eq!(relativize(file, dir), file);
    }
}
