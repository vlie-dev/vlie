// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-jobs` — assert that `vlie check` reports the same
//! diagnostics at every worker count.
//!
//! Concurrency bugs in an incremental compiler mostly surface as *wrong output*,
//! not slow output, and a benchmark cannot see that by construction. The
//! in-process suite covers the sharp cases — mutual recursion, cross-file
//! cycles — on hand-built inputs; this covers whole real projects, where the
//! interactions are ones nobody thought to write a fixture for.
//!
//! Three job counts rather than two. A 1-versus-N comparison can hide an
//! ordering bug that only appears with a specific degree of interleaving:
//! `--jobs 1` is a genuinely different code path from a pool, and two workers is
//! the smallest pool that can interleave at all.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Args;

use vlie_xtask_core::workspace::workspace_root;

/// Worker counts compared against each other.
///
/// `"1"` appears twice on purpose, and it is the control. A difference between
/// two runs at the *same* worker count is not a concurrency bug — it is
/// pre-existing nondeterminism, and without this the harness would blame the
/// pool for it. That is not hypothetical: the first run of this check reported
/// nine projects differing across job counts, and `--jobs 1` differed from
/// `--jobs 1` on the same project.
const JOB_COUNTS: [&str; 4] = ["1", "1", "2", "0"];

/// Arguments for `cargo xtask check-jobs`.
#[derive(Args)]
pub struct CheckJobsArgs {
    /// Only check one project, by name (e.g. `vavr`).
    #[arg(long)]
    project: Option<String>,
    /// Path to the `vlie` binary to test (defaults to `target/release/vlie`).
    #[arg(long)]
    binary: Option<PathBuf>,
}

/// Runs `vlie check` at several worker counts and verifies identical diagnostics.
pub fn run(args: CheckJobsArgs) -> Result<()> {
    let root = workspace_root()?;
    let binary = match args.binary {
        Some(path) if path.is_absolute() => path,
        Some(path) => root.join(path),
        None => root.join("target/release/vlie"),
    };
    if !binary.exists() {
        bail!(
            "{} not found — build `vlie` first or pass `--binary <path>`",
            binary.display()
        );
    }

    let corpus = root.join("tests/.cache/check-corpus");
    let projects = discover_projects(&corpus, args.project.as_deref())?;
    if projects.is_empty() {
        bail!(
            "no corpus projects under {} — run `mise run corpus-prepare` first",
            corpus.display()
        );
    }

    let mut failures = Vec::new();
    let mut nondeterministic = Vec::new();
    let mut incomplete = Vec::new();
    for project in &projects {
        let name = project
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let _ = write!(
            std::io::stdout(),
            "checking {name} at jobs {} ... ",
            JOB_COUNTS.join(", ")
        );
        let _ = std::io::stdout().flush();

        let mut baseline: Option<Run> = None;
        let mut verdict = "same";
        for (index, jobs) in JOB_COUNTS.iter().enumerate() {
            let output = match run_check(&binary, project, jobs) {
                Ok(output) => output,
                Err(error) => {
                    verdict = "INCOMPLETE";
                    incomplete.push(format!("{name}: {error:#}"));
                    break;
                }
            };
            let Some(base_output) = &baseline else {
                baseline = Some(output);
                continue;
            };
            if *base_output == output {
                continue;
            }
            // Index 1 is the second run at one worker — the control. A
            // difference there means the analysis is nondeterministic on its
            // own, so nothing later in this loop can be attributed to the pool.
            if index == 1 {
                verdict = "NONDETERMINISTIC";
                nondeterministic.push(describe_difference(
                    &name,
                    "1 (first run)",
                    base_output,
                    "1 (second run)",
                    &output,
                ));
                break;
            }
            verdict = "DIFFERS";
            failures.push(describe_difference(&name, "1", base_output, jobs, &output));
        }
        let _ = writeln!(std::io::stdout(), "{verdict}");
    }

    for report in incomplete.iter().chain(&nondeterministic).chain(&failures) {
        let _ = writeln!(std::io::stderr(), "\n{report}");
    }
    if !incomplete.is_empty() {
        bail!(
            "`vlie check` did not complete on {} project(s); {} more differed",
            incomplete.len(),
            nondeterministic.len() + failures.len()
        );
    }
    if !nondeterministic.is_empty() {
        bail!(
            "{} project(s) are nondeterministic at a fixed worker count — \
             a concurrency verdict is not available for them until that is fixed",
            nondeterministic.len()
        );
    }
    if !failures.is_empty() {
        bail!(
            "{} project(s) produced different diagnostics at different worker counts",
            failures.len()
        );
    }

    let _ = writeln!(
        std::io::stdout(),
        "\n{} project(s) identical across {} runs each.",
        projects.len(),
        JOB_COUNTS.len()
    );
    Ok(())
}

/// What one `vlie check` run reported.
#[derive(Debug, PartialEq, Eq)]
struct Run {
    status: i32,
    stdout: String,
}

impl Run {
    /// A run that analyzed the project exits 0 or 1. Anything else (a refusal,
    /// a malformed configuration, a panic, a signal) compared nothing, however
    /// alike the output of four such runs looks.
    fn new(status: Option<i32>, stdout: &[u8]) -> Option<Self> {
        let status = status.filter(|code| matches!(code, 0 | 1))?;
        Some(Self {
            status,
            stdout: String::from_utf8_lossy(stdout).into_owned(),
        })
    }
}

/// Run `vlie check` and return its exit status and diagnostics.
///
/// The timing lines legitimately differ between runs — that is the whole point
/// of the pool — and the reported job count differs by construction. Both go to
/// stderr, so comparing stdout alone drops them without filtering.
fn run_check(binary: &Path, project: &Path, jobs: &str) -> Result<Run> {
    let output = Command::new(binary)
        .arg("check")
        .arg("--all")
        // A stale corpus model would be refused as untrusted, as in
        // `check-corpus`.
        .arg("--no-sync")
        .arg("--jobs")
        .arg(jobs)
        .arg("--project")
        .arg(project)
        .env("VLIE_NO_DAEMON", "1")
        .output()
        .with_context(|| format!("running {} on {}", binary.display(), project.display()))?;

    Run::new(output.status.code(), &output.stdout).with_context(|| {
        format!(
            "`vlie check --jobs {jobs}` did not complete on {} ({}):\n{}",
            project.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

/// A first-difference report, rather than a whole-file diff.
///
/// A run over a real project can produce thousands of diagnostics, and dumping
/// two of them side by side buries the one line that matters.
fn describe_difference(
    project: &str,
    base_jobs: &str,
    base: &Run,
    jobs: &str,
    other: &Run,
) -> String {
    let base_lines: Vec<&str> = base.stdout.lines().collect();
    let other_lines: Vec<&str> = other.stdout.lines().collect();
    let mut report = format!(
        "{project}: --jobs {base_jobs} produced {} diagnostic line(s), --jobs {jobs} produced {}",
        base_lines.len(),
        other_lines.len()
    );
    if base.status != other.status {
        let _ = write!(
            report,
            "\n  exit status: {} and {}",
            base.status, other.status
        );
    }
    if let Some((index, (a, b))) = base_lines
        .iter()
        .zip(&other_lines)
        .enumerate()
        .find(|(_, (a, b))| a != b)
    {
        let _ = write!(
            report,
            "\n  first difference at line {}:\n    --jobs {base_jobs}: {a}\n    --jobs {jobs}: {b}",
            index + 1
        );
    }
    report
}

fn discover_projects(corpus: &Path, only: Option<&str>) -> Result<Vec<PathBuf>> {
    let mut projects: Vec<PathBuf> = std::fs::read_dir(corpus)
        .with_context(|| format!("reading {}", corpus.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .filter(|path| {
            only.is_none_or(|name| {
                path.file_name()
                    .is_some_and(|n| n.to_string_lossy() == name)
            })
        })
        .collect();
    // Deterministic order, so a failure names the same project on a re-run.
    projects.sort();
    Ok(projects)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_did_not_analyze_the_project_is_not_a_result() {
        assert!(Run::new(Some(0), b"").is_some());
        assert!(Run::new(Some(1), b"error").is_some());
        assert_eq!(Run::new(Some(2), b"same"), None);
        assert_eq!(Run::new(Some(101), b""), None);
        assert_eq!(Run::new(None, b""), None);
    }

    #[test]
    fn runs_differing_only_in_exit_status_differ() {
        let clean = Run::new(Some(0), b"same");
        let failed = Run::new(Some(1), b"same");
        assert_ne!(clean, failed);
        let report = clean
            .zip(failed)
            .map(|(a, b)| describe_difference("p", "1", &a, "2", &b));
        assert!(report.is_some_and(|r| r.contains("exit status: 0 and 1")));
    }
}
