// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Git preparation of a generated repository and its linked worktree, shared
//! by the attach and delta workloads.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use vlie_core::{ProcessRequest, ProcessRunner};

use crate::record::{Figure, ProjectRecord, Unit};

/// Number of Java source files in each generated package.
pub const FILES_PER_PACKAGE: usize = 20;

/// The path of the `index`th generated Java source in a benchmark project.
pub fn java_source_path(index: usize) -> PathBuf {
    PathBuf::from("src")
        .join("main")
        .join("java")
        .join(format!("p{}", index / FILES_PER_PACKAGE))
        .join(format!("C{index}.java"))
}

/// Source indices and paths of the changed files of a generated worktree.
/// The changes are distributed evenly; requests exceeding the source count
/// repeat the final source.
pub fn changed_sources(files: usize, changes: usize) -> impl Iterator<Item = (usize, PathBuf)> {
    let step = (files / changes.max(1)).max(1);
    (0..changes).map(move |index| {
        let index = index.saturating_mul(step).min(files.saturating_sub(1));
        (index, java_source_path(index))
    })
}

/// Commits everything under `base` as a new repository, then checks out
/// the commit in a detached linked worktree at `target`.
///
/// # Errors
/// Returns the first Git execution or exit error without running subsequent
/// commands.
pub fn commit_with_worktree(runner: &dyn ProcessRunner, base: &Path, target: &Path) -> Result<()> {
    for args in [
        &["init", "-q"][..],
        &["add", "-A"][..],
        &["commit", "-qm", "base"][..],
    ] {
        git(runner, base, args.iter().map(OsStr::new))?;
    }
    git(
        runner,
        base,
        ["worktree", "add", "-q", "--detach"]
            .map(OsStr::new)
            .into_iter()
            .chain(std::iter::once(target.as_os_str())),
    )
}

/// Run Git with a fixed identity and without the user's signing and hooks.
fn git<'a>(
    runner: &dyn ProcessRunner,
    dir: &Path,
    args: impl Iterator<Item = &'a OsStr>,
) -> Result<()> {
    let mut request = ProcessRequest::new("git").current_dir(dir);
    request.args.extend(
        [
            "-c",
            "user.name=bench",
            "-c",
            "user.email=bench@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ]
        .map(OsString::from),
    );
    request.args.extend(args.map(OsString::from));
    let output = runner.output(&request).context("starting git")?;
    ensure!(
        output.success,
        "git {:?} failed (status {:?}): {}",
        request.args,
        output.code,
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

/// Validate an attach workload and return the points it measures.
///
/// # Errors
/// Returns an error when runs, files or changes are outside their supported range.
pub fn attach_points(
    runs: usize,
    files: usize,
    changes: usize,
    scaling: bool,
) -> Result<Vec<(usize, usize)>> {
    ensure!(runs > 0, "--runs must be at least 1");
    ensure!(files > 0, "--files must be at least 1");
    ensure!(
        changes > 0 && changes <= files,
        "--changes must be between 1 and --files"
    );
    Ok(if scaling {
        vec![
            (2_000, 10),
            (files, changes),
            (files, 200.min(files)),
            (files, 1_000.min(files)),
        ]
    } else {
        vec![(files, changes)]
    })
}

/// The shared entries and delta files of the session of `root` in the answer of
/// `vlie daemon list`.
///
/// # Errors
/// Returns an error if the requested sibling or its attachment counts are absent.
pub fn sibling_entry(list: &serde_json::Value, root: &str) -> Result<(u64, u64)> {
    let entry = list
        .as_array()
        .and_then(|arr| arr.iter().find(|s| s["root"] == root))
        .context("sibling session missing from daemon list")?;
    let shared = entry["shared_entries"]
        .as_u64()
        .context("the daemon doesn't state the sibling's shared entries")?;
    let delta = entry["delta_files"]
        .as_u64()
        .context("the daemon didn't attach the sibling to its base")?;
    Ok((shared, delta))
}

/// What one measured point gave.
pub struct AttachCase {
    /// Number of source files.
    pub files: usize,
    /// Number of modified files.
    pub changes: usize,
    /// Entries shared with the base.
    pub shared: u64,
    /// Files in the attached delta.
    pub delta: u64,
    /// The attach time of each run, in seconds.
    pub samples: Vec<f64>,
    /// The warm base daemon resident memory, when observed.
    pub rss_before: Option<u64>,
    /// The daemon's growth in each run that read it, in bytes.
    pub rss_deltas: Vec<f64>,
}

impl AttachCase {
    /// Render the attachment times and observed daemon memory against the budget.
    pub fn render(&self) -> String {
        let case = self;
        const BUDGET_SECS: f64 = 0.200;
        let sorted = |values: &[f64]| {
            let mut values = values.to_vec();
            values.sort_by(f64::total_cmp);
            values
        };
        let times = sorted(&case.samples);
        let at = |index: usize| times.get(index).map_or(f64::NAN, |time| time * 1e3);
        let within = times.iter().filter(|&&time| time < BUDGET_SECS).count();
        let mut out = format!(
            "attach sibling ({} files, {} modified, {} shared, delta {}): \
         median {:.1} ms, min {:.1} ms, max {:.1} ms ({within}/{} within {:.0} ms budget)\n",
            case.files,
            case.changes,
            case.shared,
            case.delta,
            at(times.len() / 2),
            at(0),
            at(times.len().saturating_sub(1)),
            times.len(),
            BUDGET_SECS * 1e3,
        );
        let growth = sorted(&case.rss_deltas);
        if let Some(median) = growth.get(growth.len() / 2) {
            let _ = writeln!(
                out,
                "daemon RSS: warm base {:.1} MiB, sibling attach delta median {:.1} MiB",
                case.rss_before.unwrap_or(0) as f64 / (1024.0 * 1024.0),
                median / (1024.0 * 1024.0)
            );
        }
        out
    }

    /// Convert the measurement to its record, including memory only when read.
    pub fn into_record(self) -> ProjectRecord {
        let mut figures = vec![Figure::new("attach", Unit::Seconds, self.samples)];
        if !self.rss_deltas.is_empty() {
            figures.push(Figure::new("rss_delta", Unit::Bytes, self.rss_deltas));
        }
        ProjectRecord {
            language: None,
            invalid_reason: None,
            name: format!(
                "generated {}-file worktree pair with {} changes",
                self.files, self.changes
            ),
            figures,
        }
    }
}

/// The report line of the `samples`, in seconds, against the budget. A run
/// has at least one.
pub fn delta_summary(files: usize, changes: usize, budget: f64, samples: &[f64]) -> String {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let within = sorted.iter().filter(|&&sample| sample < budget).count();
    let at = |index: usize| sorted.get(index).map_or(f64::NAN, |sample| sample * 1e3);
    format!(
        "delta of {files} files with {changes} changes: median {:.1} ms, min {:.1} ms, \
         max {:.1} ms, {within} of {} runs within the {:.0} ms budget",
        at(sorted.len() / 2),
        at(0),
        at(sorted.len().saturating_sub(1)),
        sorted.len(),
        budget * 1e3
    )
}
