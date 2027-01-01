// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One run of `vlie check`: how it ended, what it listed, and what external
//! `time` measured of it.

use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::super::artifact::SeverityCounts;
use super::super::{DiagnosticRecord, cache};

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

/// One `vlie check` invocation's result.
pub(super) struct CheckRun {
    /// What the run measured, and what the result cache keeps of it.
    pub(super) measured: cache::CachedRun,
    /// The signal that ended the child, when one did.
    pub(super) signal: Option<i32>,
    /// The child's own stderr, kept so a crash reports its panic message
    /// instead of requiring a manual re-run to see it. Empty for a run served
    /// from the cache.
    pub(super) stderr: String,
    /// Whether the result came from the cache.
    pub(super) cached: bool,
}

impl CheckRun {
    /// Whether the tool itself failed. Exit 0 says no diagnostic and 1 says
    /// some, both a check that ran; anything else is a panic, a signal or a
    /// usage error. A signal decides before the code, because an old GNU
    /// `time` exits with the signal's own number.
    pub(super) fn crashed(&self) -> bool {
        self.signal.is_some() || !matches!(self.measured.exit_code, 0 | 1)
    }
}

/// The arguments every corpus `vlie check` starts with. `--no-sync` answers
/// from the model the serial preparation left: the checks run several at
/// once, so none may start a build or stop at a trust refusal (REQ-3751).
/// `--limit 0` lists every diagnostic, because each one is compared.
pub(super) fn check_arguments() -> [&'static str; 7] {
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

/// Runs [`check_arguments`] on the project in `dir`, returning how the child
/// ended and every **error**-severity diagnostic, with `file` relativized to
/// `dir` so baselines are portable across machines, which see different
/// absolute download paths.
///
/// A crash is a result: its half-written output is not read. A run that ended
/// as a success but measured nothing usable is an error, because it would read
/// as a project without findings: a diagnostic that doesn't parse, no source
/// line analyzed, or an exit code for "found errors" with no error.
pub(super) fn run_vlie_check(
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
        // Only errors have a baseline. Everything else is counted, and `vlie`
        // does that itself: warnings outnumber errors by one to two orders of
        // magnitude on real projects, so as records they would be serialized,
        // piped and parsed for a number (`REQ-7033`).
        .args(["--min-severity", "error", "--count-severities"])
        // The cores the harness doesn't spend on other projects.
        .arg("--jobs")
        .arg(workers.to_string())
        .arg("--project")
        .arg(dir);
    if let Some(path) = type_output {
        command.env("VLIE_ORACLE_TYPE_RECORDS", path);
    }
    let started = std::time::Instant::now();
    let output = command
        .output()
        .with_context(|| format!("failed to run {}", binary.display()))?;
    let duration_secs = started.elapsed().as_secs_f64();

    #[cfg(unix)]
    let own_signal = std::os::unix::process::ExitStatusExt::signal(&output.status);
    #[cfg(not(unix))]
    let own_signal = None;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let (stderr, time_report) = split_time_report(&stderr);
    let mut run = CheckRun {
        measured: cache::CachedRun {
            exit_code: output.status.code().unwrap_or(-1),
            lines: parse_lines(stderr),
            diagnostics: Vec::new(),
            severities: SeverityCounts::default(),
            duration_secs,
            peak_rss_bytes: parse_peak_rss(time_report),
        },
        // GNU `time` exits normally with 128 plus the signal that killed its
        // child, and says so on stderr, where BSD `time` re-raises the signal.
        signal: own_signal.or_else(|| parse_terminating_signal(time_report)),
        stderr: stderr.to_owned(),
        cached: false,
    };
    if run.crashed() {
        return Ok(run);
    }

    run.measured.severities = parse_severities(&run.stderr).with_context(|| {
        format!(
            "`vlie check` gave no counts by severity in {}; is the binary older than the harness?",
            dir.display()
        )
    })?;
    let dir_prefix = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    if let Some(path) = type_output {
        relativize_type_records(path, &dir_prefix)?;
    }
    run.measured.diagnostics =
        parse_diagnostics(&String::from_utf8_lossy(&output.stdout), &dir_prefix)?;
    if run.measured.lines == 0 {
        bail!(
            "`vlie check` reported no analyzed source line in {}, so it measured nothing; look \
             at the checkout and its model",
            dir.display()
        );
    }
    if run.measured.exit_code == 1 && run.measured.diagnostics.is_empty() {
        bail!("`vlie check` exited with 1, its code for reported errors, and listed no error");
    }
    Ok(run)
}

/// Rewrites the type records at `path` with file names relative to
/// `dir_prefix`.
fn relativize_type_records(path: &Path, dir_prefix: &Path) -> Result<()> {
    let input = std::fs::read(path)
        .with_context(|| format!("reading corpus type records {}", path.display()))?;
    let mut records: Vec<vlie_fixtures::inferred_types::TypeRecord> =
        vlie_fixtures::inferred_types::decode_type_json(&input)
            .context("decoding corpus type records")?;
    for record in &mut records {
        record.range.file = relativize(&record.range.file, dir_prefix);
    }
    let write = || -> Result<()> {
        let mut output = std::io::BufWriter::new(std::fs::File::create(path)?);
        serde_json::to_writer(&mut output, &records)?;
        output.flush()?;
        Ok(())
    };
    write().with_context(|| format!("writing corpus type records {}", path.display()))
}

/// The errors in `stdout`, one JSON record a line.
///
/// A record of another severity is an error of the run: `vlie` was asked for
/// errors alone, and a baseline would take it for one. See "Only
/// `error`-severity diagnostics have a baseline" in
/// `project/specs/SPC-0820-check-corpus-harness.md`.
fn parse_diagnostics(stdout: &str, dir_prefix: &Path) -> Result<Vec<DiagnosticRecord>> {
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
        if raw.severity != "error" {
            bail!("`vlie check` listed a diagnostic below `--min-severity error`: {line}");
        }
        diagnostics.push(DiagnosticRecord {
            file: relativize(&raw.file, dir_prefix),
            // `vlie check` numbers lines from 0.
            line: raw.range.start.line.saturating_add(1),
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
    Ok(diagnostics)
}

/// `stderr` split into the child's own output and the report external `time`
/// appended to it, which is empty when the child ran without one.
///
/// GNU `time -v` writes how the child ended and then its table, whose first
/// row names the command. BSD `time -l` writes the elapsed times and then its
/// table, whose first row is the peak resident set. Each table is longer than
/// what a crash report quotes, so it has to come off first.
pub(super) fn split_time_report(stderr: &str) -> (&str, &str) {
    let line_start = |at: usize| stderr[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let start = if let Some(table) = stderr.find("\tCommand being timed: ") {
        let before = stderr[..table].trim_end_matches('\n');
        let last = &before[line_start(before.len())..];
        // The child's last line may lack its newline, so the line is searched.
        [
            "Command terminated by signal ",
            "Command stopped by signal ",
            "Command exited with non-zero status ",
        ]
        .iter()
        .find_map(|ending| last.rfind(ending))
        .map_or(table, |at| before.len() - last.len() + at)
    } else if let Some(peak) = stderr.find("  maximum resident set size") {
        let row = line_start(peak);
        let times = line_start(row.saturating_sub(1));
        if stderr[times..row].split_whitespace().nth(1) == Some("real") {
            times
        } else {
            row
        }
    } else {
        stderr.len()
    };
    stderr.split_at(start)
}

/// What a crash report quotes of the child's `stderr`: its last panic with the
/// backtrace after it, or the last lines when it names no panic.
pub(super) fn crash_excerpt(stderr: &str) -> Option<String> {
    const LAST_LINES: usize = 20;
    const PANIC_LINES: usize = 200;
    let lines: Vec<&str> = stderr.lines().collect();
    let excerpt = match lines
        .iter()
        .rposition(|line| line.contains(" panicked at "))
    {
        Some(panic) => &lines[panic..lines.len().min(panic + PANIC_LINES)],
        None => &lines[lines.len().saturating_sub(LAST_LINES)..],
    };
    let excerpt = excerpt.join("\n");
    (!excerpt.trim().is_empty()).then_some(excerpt)
}

/// The signal GNU `time` reports its child was killed by, from its
/// `Command terminated by signal N` line.
pub(super) fn parse_terminating_signal(stderr: &str) -> Option<i32> {
    stderr
        .lines()
        .find_map(|line| line.trim().strip_prefix("Command terminated by signal "))
        .and_then(|n| n.trim().parse().ok())
}

/// Peak resident set, in bytes, from external `time`'s report.
///
/// BSD `time -l` prints bytes; GNU `time -v` prints kbytes. Returns 0 when
/// neither appears, so a platform with neither simply records no memory rather
/// than failing the run.
pub(super) fn parse_peak_rss(stderr: &str) -> u64 {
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
            return if kbytes {
                value.saturating_mul(1024)
            } else {
                value
            };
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

/// Strips `dir_prefix` and the separator after it off `file`, if present.
pub(super) fn relativize(file: &str, dir_prefix: &Path) -> String {
    file.strip_prefix(dir_prefix.to_string_lossy().as_ref())
        // Another directory whose name only starts the same keeps its path.
        .filter(|rest| rest.starts_with(['/', '\\']))
        .map(|rest| rest.trim_start_matches(['/', '\\']))
        .unwrap_or(file)
        .to_owned()
}

/// The counts of `vlie check --count-severities`, which it writes in the order
/// of severity.
fn parse_severities(stderr: &str) -> Option<SeverityCounts> {
    let counts: Vec<usize> = stderr
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("Found ")?
                .strip_suffix(" before --min-severity and --limit.")
        })?
        .split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect();
    let [error, warning, information, hint] = counts[..] else {
        return None;
    };
    Some(SeverityCounts {
        error,
        warning,
        information,
        hint,
    })
}
