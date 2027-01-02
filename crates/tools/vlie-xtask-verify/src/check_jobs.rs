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
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};
use clap::Args;

use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};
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
    let plan = CheckPlan::resolve(args, &root, &OsFiles)?;
    plan.compare(
        Command::output,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
}

/// The binary and corpus projects that a worker-count check will compare.
pub struct CheckPlan {
    /// Resolved executable path.
    binary: PathBuf,
    /// Selected projects, in deterministic order.
    projects: Vec<PathBuf>,
}

impl CheckPlan {
    /// Resolves the binary and the requested project subset in the workspace.
    ///
    /// # Errors
    /// Returns an error when the binary is absent or not a regular file, the
    /// corpus cannot be read, or no project matches the request.
    pub fn resolve(args: CheckJobsArgs, root: &Path, fs: &impl ReadFileSystem) -> Result<Self> {
        let binary = args.binary.map_or_else(
            || {
                root.join("target/release")
                    .join(format!("vlie{}", std::env::consts::EXE_SUFFIX))
            },
            |path| root.join(path),
        );
        if fs.file_len(&binary).is_none() {
            bail!(
                "{} not found — build `vlie` first or pass `--binary <path>`",
                binary.display()
            );
        }
        let corpus = root.join("tests/.cache/check-corpus");
        let mut projects: Vec<PathBuf> = fs
            .children(&corpus)
            .with_context(|| format!("reading {}", corpus.display()))?
            .into_iter()
            .filter(|path| fs.is_dir(path))
            .filter(|path| {
                args.project
                    .as_deref()
                    .is_none_or(|name| path.file_name().is_some_and(|n| n == name))
            })
            .collect();
        projects.sort();
        if projects.is_empty() {
            bail!(
                "no corpus projects under {} — run `mise run corpus-prepare` first",
                corpus.display()
            );
        }
        Ok(Self { binary, projects })
    }

    /// The resolved executable path.
    pub fn binary(&self) -> &Path {
        &self.binary
    }

    /// The selected projects in deterministic order.
    pub fn projects(&self) -> &[PathBuf] {
        &self.projects
    }

    /// Compares the selected projects, running the same-worker control before
    /// attributing a difference to multiple workers. Reports count projects,
    /// even when both non-control worker counts differ.
    ///
    /// # Errors
    /// Returns an error for an incomplete run, a nondeterministic control, or
    /// a difference between the diagnostics at different worker counts.
    pub fn compare(
        &self,
        mut execute: impl FnMut(&mut Command) -> std::io::Result<Output>,
        progress: &mut impl std::io::Write,
        errors: &mut impl std::io::Write,
    ) -> Result<()> {
        let mut failures = Vec::new();
        let mut nondeterministic = Vec::new();
        let mut incomplete = Vec::new();
        for project in self.projects() {
            let name = project
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default();
            let _ = write!(
                progress,
                "checking {name} at jobs {} ... ",
                JOB_COUNTS.join(", ")
            );
            let _ = progress.flush();
            let decision = compare_project(&name, |jobs| {
                run_check(self.binary(), project, jobs, &mut execute)
            });
            let verdict = match decision {
                Decision::Same => "same",
                Decision::Incomplete(report) => {
                    incomplete.push(report);
                    "INCOMPLETE"
                }
                Decision::Nondeterministic(report) => {
                    nondeterministic.push(report);
                    "NONDETERMINISTIC"
                }
                Decision::Different(report) => {
                    failures.push(report);
                    "DIFFERS"
                }
            };
            let _ = writeln!(progress, "{verdict}");
        }
        for report in incomplete.iter().chain(&nondeterministic).chain(&failures) {
            let _ = writeln!(errors, "\n{report}");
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
                "{} project(s) are nondeterministic at a fixed worker count — a concurrency verdict is not available for them until that is fixed",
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
            progress,
            "\n{} project(s) identical across {} runs each.",
            self.projects.len(),
            JOB_COUNTS.len()
        );
        Ok(())
    }
}

enum Decision {
    Same,
    Incomplete(String),
    Nondeterministic(String),
    Different(String),
}

fn compare_project(name: &str, mut run: impl FnMut(&str) -> Result<Run>) -> Decision {
    let baseline = match run(JOB_COUNTS[0]) {
        Ok(output) => output,
        Err(error) => return Decision::Incomplete(format!("{name}: {error:#}")),
    };
    let mut differences = Vec::new();
    for (index, jobs) in JOB_COUNTS.iter().enumerate().skip(1) {
        let other = match run(jobs) {
            Ok(output) => output,
            Err(error) => {
                differences.push(format!("{name}: {error:#}"));
                return Decision::Incomplete(differences.join("\n\n"));
            }
        };
        if baseline == other {
            continue;
        }
        if index == 1 {
            return Decision::Nondeterministic(describe_difference(
                name,
                "1 (first run)",
                &baseline,
                "1 (second run)",
                &other,
            ));
        }
        differences.push(describe_difference(
            name,
            JOB_COUNTS[0],
            &baseline,
            jobs,
            &other,
        ));
    }
    if differences.is_empty() {
        Decision::Same
    } else {
        Decision::Different(differences.join("\n\n"))
    }
}

/// What one `vlie check` run reported.
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    status: i32,
    stdout: String,
}

impl Run {
    /// A run that analyzed the project exits 0 or 1. Anything else (a refusal,
    /// a malformed configuration, a panic, a signal) compared nothing, however
    /// alike the output of four such runs looks. Invalid UTF-8 also makes the
    /// diagnostics incomplete.
    pub fn new(status: Option<i32>, stdout: &[u8]) -> Option<Self> {
        let status = status.filter(|code| matches!(code, 0 | 1))?;
        Some(Self {
            status,
            stdout: String::from_utf8(stdout.to_vec()).ok()?,
        })
    }
}

/// Run `vlie check` and return its exit status and diagnostics.
///
/// The timing lines legitimately differ between runs — that is the whole point
/// of the pool — and the reported job count differs by construction. Both go to
/// stderr, so comparing stdout alone drops them without filtering.
fn run_check(
    binary: &Path,
    project: &Path,
    jobs: &str,
    execute: &mut impl FnMut(&mut Command) -> std::io::Result<Output>,
) -> Result<Run> {
    let mut command = Command::new(binary);
    command
        .arg("check")
        .arg("--all")
        // A stale corpus model would be refused as untrusted, as in
        // `check-corpus`.
        .arg("--no-sync")
        .arg("--jobs")
        .arg(jobs)
        .arg("--project")
        .arg(project)
        .env("VLIE_NO_DAEMON", "1");
    let output = execute(&mut command)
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
pub fn describe_difference(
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
    let first = base_lines
        .iter()
        .zip(&other_lines)
        .position(|(a, b)| a != b);
    let missing_line =
        (base_lines.len() != other_lines.len()).then_some(base_lines.len().min(other_lines.len()));
    if let Some(index) = first.or(missing_line) {
        let a = base_lines
            .get(index)
            .copied()
            .unwrap_or("<end of diagnostics>");
        let b = other_lines
            .get(index)
            .copied()
            .unwrap_or("<end of diagnostics>");
        let _ = write!(
            report,
            "\n  first difference at line {}:\n    --jobs {base_jobs}: {a}\n    --jobs {jobs}: {b}",
            index + 1
        );
    } else if base.stdout != other.stdout {
        let _ = write!(report, "\n  diagnostic line endings differ");
    }
    report
}
