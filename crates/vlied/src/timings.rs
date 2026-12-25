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
    let times = vlie_common::phase_spans::phase_times();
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
        use std::io::Write as _;
        match std::fs::File::create(dest) {
            Ok(f) => {
                let mut w = std::io::BufWriter::new(f);
                for t in timings {
                    let _ = writeln!(
                        w,
                        r#"{{"path":{:?},"lines":{},"bodies":{},"wall_ns":{}}}"#,
                        t.path.display().to_string(),
                        t.lines,
                        t.bodies,
                        t.wall.as_nanos(),
                    );
                }
            }
            Err(e) => report(format_args!("Could not write timings to {dest}: {e}")),
        }
        return;
    }

    let mut sorted: Vec<&vlied::FileTiming> = timings.iter().collect();
    sorted.sort_by_key(|t| std::cmp::Reverse(t.wall));

    let total: f64 = timings.iter().map(|t| t.wall.as_secs_f64()).sum();
    if total <= 0.0 {
        return;
    }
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
            .map(|n| n.to_string_lossy().into_owned())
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
