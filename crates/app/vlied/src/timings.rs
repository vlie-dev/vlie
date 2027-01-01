// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a check cost, by phase and by file, when the environment asks for it.

use crate::streams::report;

/// Print each analysis phase's time and counted work as project totals, the
/// executions of every check that ran, and the forcing pass's estimate and
/// force records, under `VLIE_PHASES=1` (REQ-3912).
///
/// One line per phase, `phase <name> <seconds>s <counter>=<value>…`, so
/// `cargo xtask bench` can read it back. Time is self time summed over every
/// worker, so above one worker it is thread time; compare it at `--jobs 1`
/// (REQ-3917). The counts are the same at every worker count.
pub(crate) fn report_phases(outcome: &vlied::CheckOutcome) {
    report(format_args!("Phase totals (self time; counted work):"));
    let times = vlie_runtime::phase_spans::phase_times();
    for (phase, time) in times {
        let counts: Vec<String> = outcome
            .work
            .iter()
            .filter(|count| count.phase == phase)
            .map(|count| format!("{}={}", count.name, count.value))
            .collect();
        report(format_args!(
            "  phase {} {:.6}s {}",
            phase.name(),
            time.as_secs_f64(),
            counts.join(" ")
        ));
    }
    let executions: u64 = outcome.checks.iter().map(|&(_, count)| count).sum();
    report(format_args!(
        "Check executions: {executions} across {} diagnostic(s).",
        outcome.checks.len()
    ));
    for &(kind, count) in &outcome.checks {
        report(format_args!("  check {} {count}", kind.code()));
    }
    // The longest-first forcing pass, split so a serial estimate term and
    // parallel inference contention read apart.
    let forcing = vlie_analysis::forcing_totals();
    report(format_args!("Forcing pass (wall time; counted work):"));
    report(format_args!(
        "  forcing estimate {:.6}s bodies={}",
        forcing.estimate.as_secs_f64(),
        forcing.bodies
    ));
    report(format_args!(
        "  forcing force {:.6}s passes={} cycle_initials={}",
        forcing.force.as_secs_f64(),
        forcing.passes,
        forcing.cycle_initials
    ));
    // Not a `phase` row: whether the check waited for the classpath prefetch
    // before analysis (REQ-8885).
    report(format_args!(
        "  prefetch joined={}",
        outcome.timings.classpath_prefetch_joined
    ));
}

#[cfg(test)]
thread_local! {
    static RANKED_FILES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Report what each file cost, either as a summary on stderr (`VLIE_TIMINGS=1`)
/// or as JSON-lines to a path (`VLIE_TIMINGS=<path>`).
///
/// The summary answers one question: is the project's cost concentrated or
/// spread? Concentration points at per-body cost that scales super-linearly
/// with body size; an even spread across every file points at a term that
/// grows with project size instead — a symbol index, resolution candidate
/// sets, `DeclProvider` lookups. The two want completely different fixes, and
/// whole-project throughput cannot tell them apart.
pub(crate) fn report_file_timings(timings: &[vlied::FileTiming], dest: &str) {
    if timings.is_empty() {
        return;
    }

    if dest != "1" && !dest.is_empty() {
        let result = std::fs::File::create(dest)
            .and_then(|file| write_file_timings(std::io::BufWriter::new(file), timings));
        if let Err(error) = result {
            report(format_args!("Could not write timings to {dest}: {error}"));
        }
        return;
    }

    let total: f64 = timings.iter().map(|t| t.wall.as_secs_f64()).sum();
    if total <= 0.0 {
        return;
    }

    #[cfg(test)]
    RANKED_FILES.with(|ranked| ranked.set(ranked.get() + timings.len()));
    let mut sorted: Vec<&vlied::FileTiming> = timings.iter().collect();
    sorted.sort_by_key(|t| std::cmp::Reverse(t.wall));
    let share = |n: usize| -> f64 {
        100.0
            * sorted
                .iter()
                .take(n)
                .map(|t| t.wall.as_secs_f64())
                .sum::<f64>()
            / total
    };

    report(format_args!(
        "Per-file analysis cost over {} file(s):",
        timings.len()
    ));
    report(format_args!(
        "  concentration: top 1 {:.1}%, top 10 {:.1}%, top 1% of files {:.1}%, top 10% {:.1}%",
        share(1),
        share(10),
        share((timings.len() / 100).max(1)),
        share((timings.len() / 10).max(1))
    ));
    report(format_args!("  slowest files:"));
    for t in sorted.iter().take(10) {
        let name = t
            .path
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        report(format_args!(
            "    {:>8.1}ms  {:>6} lines  {:>4} bodies  {:>7.0} lines/s  {}",
            t.wall.as_secs_f64() * 1000.0,
            t.lines,
            t.bodies,
            if t.wall.as_secs_f64() > 0.0 {
                t.lines as f64 / t.wall.as_secs_f64()
            } else {
                0.0
            },
            name
        ));
    }
}

/// Encode one complete JSON object per line and report failures, including
/// errors while flushing buffered records to the destination.
fn write_file_timings(
    mut writer: impl std::io::Write,
    timings: &[vlied::FileTiming],
) -> std::io::Result<()> {
    #[derive(serde::Serialize)]
    struct Record<'a> {
        path: &'a str,
        lines: usize,
        bodies: usize,
        wall_ns: u128,
    }

    for timing in timings {
        serde_json::to_writer(
            &mut writer,
            &Record {
                path: &timing.path.to_string_lossy(),
                lines: timing.lines,
                bodies: timing.bodies,
                wall_ns: timing.wall.as_nanos(),
            },
        )?;
        writer.write_all(b"\n")?;
    }
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    fn capture_summary(timings: &[vlied::FileTiming], dest: &str) -> String {
        use std::io::Read as _;
        let (mut reader, writer) = std::io::pipe().unwrap();
        {
            let scope = vlie_lsp::logging::Scope::for_command(writer, "check", PathBuf::from("."));
            let _context = scope.context().enter();
            report_file_timings(timings, dest);
        }
        let mut text = String::new();
        reader.read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn timing_summary_orders_files_and_handles_zero_wall_time() {
        let timings: Vec<_> = [("slow.java", 3), ("zero.kt", 0), ("fast.kt", 1)]
            .into_iter()
            .map(|(name, seconds)| vlied::FileTiming {
                path: PathBuf::from(name),
                lines: 6,
                bodies: 1,
                wall: Duration::from_secs(seconds),
            })
            .collect();
        let summary = capture_summary(&timings, "1");
        assert!(summary.contains("top 1 75.0%, top 10 100.0%"), "{summary}");
        assert!(summary.find("slow.java").unwrap() < summary.find("fast.kt").unwrap());
        assert!(summary.find("fast.kt").unwrap() < summary.find("zero.kt").unwrap());
        assert!(!summary.contains("NaN"));
        assert_eq!(capture_summary(&timings, ""), summary);
        RANKED_FILES.with(|ranked| ranked.set(0));
        assert!(capture_summary(&timings[1..2], "1").is_empty());
        let zero_timings: Vec<_> = (0..256)
            .map(|index| vlied::FileTiming {
                path: PathBuf::from(format!("zero{index}.kt")),
                lines: 6,
                bodies: 1,
                wall: Duration::ZERO,
            })
            .collect();
        assert!(capture_summary(&zero_timings, "1").is_empty());
        RANKED_FILES.with(|ranked| assert_eq!(ranked.get(), 0));
        let dir = tempfile::tempdir().unwrap();
        assert!(
            capture_summary(&timings, dir.path().to_str().unwrap())
                .contains("Could not write timings")
        );
    }

    #[test]
    fn timing_writer_reports_write_and_flush_failures() {
        struct FailedDestination {
            write_fails: bool,
        }

        impl std::io::Write for FailedDestination {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.write_fails {
                    Err(std::io::ErrorKind::StorageFull.into())
                } else {
                    Ok(bytes.len())
                }
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::ErrorKind::StorageFull.into())
            }
        }

        let timing = vlied::FileTiming {
            path: PathBuf::from("A.java"),
            lines: 1,
            bodies: 0,
            wall: Duration::ZERO,
        };
        for write_fails in [false, true] {
            let error = write_file_timings(
                FailedDestination { write_fails },
                std::slice::from_ref(&timing),
            )
            .unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
        }
    }

    #[test]
    fn timing_json_lines_round_trip_file_names() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("timings.jsonl");
        report_file_timings(&[], output.to_str().unwrap());
        assert!(!output.exists());
        let timings: Vec<_> = (0u8..=127)
            .map(|code| vlied::FileTiming {
                path: PathBuf::from(format!("file{}é.java", char::from(code))),
                lines: usize::from(code),
                bodies: 2,
                wall: Duration::from_nanos(u64::from(code)),
            })
            .collect();
        report_file_timings(&timings, output.to_str().unwrap());
        let contents = std::fs::read_to_string(output).unwrap();
        let records: Vec<serde_json::Value> = contents
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(records.len(), timings.len());
        for (record, timing) in records.iter().zip(&timings) {
            assert_eq!(record["path"], timing.path.to_string_lossy().as_ref());
            assert_eq!(record["lines"], timing.lines);
            assert_eq!(record["bodies"], timing.bodies);
            assert_eq!(record["wall_ns"], timing.wall.as_nanos() as u64);
        }
    }
}
