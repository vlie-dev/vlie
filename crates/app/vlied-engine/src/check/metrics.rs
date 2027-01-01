// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Wall-clock phase timings, source statistics, and check-execution counters.

use std::path::PathBuf;

/// Wall-clock breakdown of a [`crate::run_check`] pass.
///
/// No phase here covers a build-system invocation: any pre-answer build sync
/// when build files changed runs in [`vlie_sync_dispatch::ensure_model_current`]
/// before [`crate::run_check_scoped`] begins, and [`crate::run_check_scoped`]
/// reads the `.vlie/project.json` model on disk. The sum of the phases is the
/// whole cold-start analysis cost of the command.
pub struct CheckTimings {
    /// Whether this check reused an already loaded workspace.
    pub warm: bool,
    /// Reading `.vlie/project.json`, resolving modules and source roots,
    /// walking those roots, and interning every discovered file.
    pub workspace_bootstrap: std::time::Duration,
    /// Detecting the JDK image and Kotlin stdlib, hashing the dependency jars
    /// from the project model, and registering them as the classpath input.
    /// Decoding those jars into stubs is lazy, so that cost lands in
    /// [`Self::analysis`], not here — see [`Self::stub_decode`], which
    /// separates it out.
    pub classpath_bootstrap: std::time::Duration,
    /// Running the diagnostic catalog over every indexed file, *including* the
    /// lazy stub decoding it triggers. [`Self::stub_decode`] and
    /// [`Self::file_analysis`] split this into its two parts.
    pub analysis: std::time::Duration,
    /// Waiting for the classpath prefetch to finish, after whatever part of it
    /// overlapped the shared warm-up. Zero when the prefetch was not joined or
    /// the indexes were already warm on disk, which is the common case on a
    /// second run.
    pub classpath_prefetch: std::time::Duration,
    /// Whether the check waited for the classpath prefetch before analysis,
    /// which it does only when the analyzed source dominates the classpath and
    /// the check isn't of a single file (REQ-8884). When `false` it waited for
    /// nothing, any prefetch ran beside analysis, and
    /// [`Self::classpath_prefetch`] is zero.
    pub classpath_prefetch_joined: bool,
    /// Worker threads the analysis phase ran on. Decides whether
    /// [`Self::stub_decode`] can be subtracted from [`Self::analysis`] at all —
    /// see [`Self::file_analysis`].
    pub jobs: usize,
    /// Forcing the workspace-wide shared queries (module graph, type index)
    /// before per-file analysis begins.
    ///
    /// Not an optimization — total work is unchanged. It moves cost that would
    /// otherwise be billed to whichever file happened to force it first out of
    /// the per-file numbers, so those numbers describe files rather than
    /// iteration order. See [`FileTiming`].
    pub shared_warmup: std::time::Duration,
    /// The part of [`Self::analysis`] spent indexing archives and parsing
    /// `.class` files into stubs, rather than analyzing source.
    pub stub_decode: std::time::Duration,
}

impl CheckTimings {
    /// Total wall-clock time of the check, bootstrap included.
    pub fn total(&self) -> std::time::Duration {
        self.workspace_bootstrap
            + self.classpath_bootstrap
            + self.shared_warmup
            + self.classpath_prefetch
            + self.analysis
    }

    /// The part of [`Self::analysis`] to charge source analysis with.
    ///
    /// Serially, decoding the classpath happens *inside* the analysis phase and
    /// nothing else runs while it does, so subtracting it isolates source
    /// analysis. On a pool, concurrent decodes overlap each other and source
    /// analysis, so above one worker this reports the phase's wall time.
    pub fn file_analysis(&self) -> std::time::Duration {
        if self.jobs > 1 {
            return self.analysis;
        }
        self.analysis.saturating_sub(self.stub_decode)
    }
}

/// Size of the source the check actually analyzed, for throughput reporting.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceStats {
    /// Files interned into the Salsa workspace.
    pub files: usize,
    /// Lines across those files, counted as `\n` plus a final unterminated
    /// line — an empty file counts zero.
    pub lines: usize,
    /// Bytes of source text across those files.
    pub bytes: usize,
    /// Classpath jars registered for the run — the JDK image, the Kotlin
    /// stdlib, and every dependency jar named by the project model.
    pub jars: usize,
    /// Total on-disk size of those jars, for the jars that could be stat'd.
    pub jar_bytes: u64,
}

impl SourceStats {
    /// Lines analyzed per second over `elapsed`; zero for a zero duration.
    pub fn lines_per_second(&self, elapsed: std::time::Duration) -> f64 {
        let secs = elapsed.as_secs_f64();
        if secs <= 0.0 {
            return 0.0;
        }
        self.lines as f64 / secs
    }
}

/// What one file cost to analyze.
#[derive(Clone, Debug)]
pub struct FileTiming {
    /// Absolute path to the source file.
    pub path: PathBuf,
    /// Lines in the file.
    pub lines: usize,
    /// Function bodies lowered from it.
    pub bodies: usize,
    /// Wall time spent in the diagnostic query for this file. Salsa memoizes
    /// across files, so a shared dependency's cost is charged to whichever
    /// file forced it first.
    pub wall: std::time::Duration,
}

/// What a caller wants measured beyond the diagnostics of a check.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Measure {
    /// Walk Salsa's memo tables once analysis ends and report their size.
    pub memos: bool,
}

/// Every descriptor's check-execution count, in descriptor order, for the
/// difference across a run.
pub fn check_snapshot() -> Vec<u64> {
    vlie_diagnostics::DiagnosticKind::ALL
        .iter()
        .map(|&kind| vlie_runtime::counters::check_executions(kind))
        .collect()
}

/// The checks that ran between two [`check_snapshot`]s, with their counts.
pub fn checks_since(before: &[u64]) -> Vec<(vlie_diagnostics::DiagnosticKind, u64)> {
    vlie_diagnostics::DiagnosticKind::ALL
        .iter()
        .zip(before)
        .map(|(&kind, &base)| {
            let now = vlie_runtime::counters::check_executions(kind);
            (kind, now.saturating_sub(base))
        })
        .filter(|&(_, count)| count > 0)
        .collect()
}
