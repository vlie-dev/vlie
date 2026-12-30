// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Worker selection and the unit order of each schedule.

use vlie_salsa::SourceFile;

/// The order units are analyzed in.
///
/// Order is a *policy*, not a property of the driver, because the consumers want
/// genuinely different things: a batch run wants the shortest makespan, while an
/// editor wants the file the user is looking at to be finished first and does
/// not care when the rest lands. Without this as a parameter the LSP forks the
/// driver on day one.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Schedule {
    /// Source order — as given. The reference order, and what the determinism
    /// harness compares every other mode against.
    #[default]
    Given,
    /// Named units first, in the order named; everything else after, in source
    /// order. The LSP's open file, or the files an MCP request named.
    ///
    /// Units named here that are not in the batch are ignored, so a caller may
    /// pass a stale "currently open" list without filtering it first.
    PriorityFirst(Vec<SourceFile>),
    /// Force every function body, largest estimated cost first, and collect
    /// each file's diagnostics as soon as its last body is forced.
    ///
    /// Longest-processing-time-first is near-optimal for makespan when the cost
    /// distribution has a heavy tail, and this one does: a single generated file
    /// can carry more inference work than thousands of ordinary ones. Naive
    /// chunking is not — it can leave the largest body to start last, so the
    /// whole machine waits on it.
    ///
    /// Forcing is what makes the granularity *bodies* rather than files.
    /// `inference` is keyed on `FunctionLoc`, so the expensive layer is
    /// already per-body; file-level scheduling alone is bounded below by the
    /// single worst file, which is exactly the case that dominates. Collecting
    /// a file the moment its bodies are done, with no barrier behind the
    /// slowest body, keeps the pool busy and reads each body's memos while
    /// they are still hot.
    ///
    /// Ordering work is not ordering results: reports are delivered and
    /// returned in the caller's order.
    LongestFirst,
}

/// How much concurrency the driver may use.
///
/// `Serial` is a genuinely different code path, not a pool sized one. That
/// keeps stack traces and flamegraphs free of work-stealing frames, and gives
/// the determinism harness something real to compare a parallel run against
/// rather than the same path with a smaller pool.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Jobs {
    /// One thread, no pool.
    #[default]
    Serial,
    /// A pool of `n` workers. `Jobs::pool(1)` returns `Serial`, so there is
    /// exactly one way to express "one thread".
    Pool(std::num::NonZeroUsize),
}

impl Jobs {
    /// `n` workers, collapsing 1 to [`Jobs::Serial`].
    pub fn pool(n: usize) -> Self {
        match std::num::NonZeroUsize::new(n) {
            Some(n) if n.get() > 1 => Jobs::Pool(n),
            _ => Jobs::Serial,
        }
    }

    /// As many workers as this machine will actually give us.
    ///
    /// `available_parallelism` honours cgroup CPU quotas and thread affinity,
    /// which the host CPU count does not: a CI runner with a 2-CPU quota on a
    /// 64-core host would otherwise start 64 workers and thrash. Falls back to
    /// serial if the platform cannot answer.
    pub fn auto() -> Self {
        match std::thread::available_parallelism() {
            Ok(n) => Jobs::pool(n.get()),
            Err(_) => Jobs::Serial,
        }
    }

    /// Number of worker threads this setting will use.
    pub fn threads(self) -> usize {
        match self {
            Jobs::Serial => 1,
            Jobs::Pool(n) => n.get(),
        }
    }
}

/// Where a [`Jobs`] setting came from, so `vlie check` can say why it chose what
/// it chose.
///
/// In CI this turns "why was this run slow" into a line in the log, which is
/// worth more than the byte it costs.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum JobsSource {
    /// `--jobs` on the command line.
    Flag,
    /// The `VLIE_JOBS` environment variable.
    Env,
    /// `[analysis] jobs` in `.vlie.toml`.
    Config,
    /// Detected from the machine.
    Auto,
}

impl JobsSource {
    /// How to describe this source in the reported line.
    pub fn describe(self, jobs: Jobs) -> String {
        let n = jobs.threads();
        let unit = if n == 1 { "job" } else { "jobs" };
        match self {
            JobsSource::Flag => format!("{n} {unit} (--jobs)"),
            JobsSource::Env => format!("{n} {unit} (VLIE_JOBS)"),
            JobsSource::Config => format!("{n} {unit} ([analysis] jobs)"),
            JobsSource::Auto => format!("{n} {unit} (auto-detected)"),
        }
    }
}

/// Resolve the worker count from every surface that can set it.
///
/// Precedence is **CLI > env > config > auto**, which is conventional and
/// therefore what people assume without reading anything. Each surface exists
/// for a case the others cannot cover: a flag for interactive and scripted runs,
/// an environment variable because CI images frequently cannot alter a command
/// line, and a config key so a repo can pin a default for everyone.
///
/// `0` at any surface means "auto-detect" rather than "no threads", so a caller
/// can express auto explicitly and override a lower-precedence fixed value.
/// A `VLIE_JOBS` that is not a number is ignored rather than fatal: a broken
/// environment variable should not stop a check.
pub fn resolve_jobs(flag: Option<usize>, config: Option<usize>) -> (Jobs, JobsSource) {
    jobs_from(flag, std::env::var("VLIE_JOBS").ok().as_deref(), config)
}

/// [`resolve_jobs`] with the text `VLIE_JOBS` holds as an argument.
fn jobs_from(flag: Option<usize>, env: Option<&str>, config: Option<usize>) -> (Jobs, JobsSource) {
    let env = env.and_then(|value| value.trim().parse::<usize>().ok());
    let (requested, source) = match (flag, env, config) {
        (Some(n), _, _) => (n, JobsSource::Flag),
        (None, Some(n), _) => (n, JobsSource::Env),
        (None, None, Some(n)) => (n, JobsSource::Config),
        (None, None, None) => return (Jobs::auto(), JobsSource::Auto),
    };
    if requested == 0 {
        return (Jobs::auto(), source);
    }
    (Jobs::pool(requested), source)
}

// `SourceFile` is a Salsa input handle and does not implement `Debug`, so the
// derive cannot be used. The count is the part worth seeing in a log line
// anyway — the handles themselves are opaque ids.
impl std::fmt::Debug for Schedule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Schedule::Given => f.write_str("Given"),
            Schedule::LongestFirst => f.write_str("LongestFirst"),
            Schedule::PriorityFirst(first) => {
                write!(f, "PriorityFirst({} units)", first.len())
            }
        }
    }
}

impl Schedule {
    /// Indices into `units`, in the order they should be computed.
    ///
    /// Always a permutation of `0..units.len()`: a schedule reorders work, it
    /// never adds or drops any.
    pub(super) fn order(&self, units: &[SourceFile]) -> Vec<usize> {
        match self {
            // `LongestFirst` orders bodies, not units; the batch driver runs it
            // through its own body scheduler, and every other path that reads
            // a unit order walks it in source order.
            Schedule::Given | Schedule::LongestFirst => (0..units.len()).collect(),
            Schedule::PriorityFirst(first) => {
                let mut taken = vec![false; units.len()];
                let mut order = Vec::with_capacity(units.len());
                for wanted in first {
                    // Linear, but `first` is an editor's open-file list — a
                    // handful of entries against a project's worth of units.
                    if let Some(index) = units.iter().position(|u| u == wanted)
                        && !taken[index]
                    {
                        taken[index] = true;
                        order.push(index);
                    }
                }
                order.extend((0..units.len()).filter(|&i| !taken[i]));
                order
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Jobs, JobsSource};

    /// The flag outranks the environment, which outranks the configuration.
    /// `0` asks for the detected count on the surface that says it, and a
    /// `VLIE_JOBS` that is no number says nothing.
    #[test]
    fn the_first_surface_that_names_a_job_count_decides_it() {
        let auto = Jobs::auto();
        let cases = [
            (
                (Some(2), Some("3"), Some(4)),
                (Jobs::pool(2), JobsSource::Flag),
            ),
            ((None, Some("3"), Some(4)), (Jobs::pool(3), JobsSource::Env)),
            ((None, Some(" 3 "), None), (Jobs::pool(3), JobsSource::Env)),
            ((None, None, Some(4)), (Jobs::pool(4), JobsSource::Config)),
            ((None, None, None), (auto, JobsSource::Auto)),
            ((Some(0), Some("3"), Some(4)), (auto, JobsSource::Flag)),
            ((None, Some("0"), Some(4)), (auto, JobsSource::Env)),
            ((None, None, Some(0)), (auto, JobsSource::Config)),
            (
                (None, Some("many"), Some(4)),
                (Jobs::pool(4), JobsSource::Config),
            ),
            ((None, Some("-1"), None), (auto, JobsSource::Auto)),
            ((Some(1), None, None), (Jobs::Serial, JobsSource::Flag)),
        ];
        for ((flag, env, config), expected) in cases {
            assert_eq!(
                super::jobs_from(flag, env, config),
                expected,
                "--jobs {flag:?}, VLIE_JOBS {env:?}, [analysis] jobs {config:?}"
            );
        }
    }
}
