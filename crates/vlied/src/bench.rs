// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie bench workspace`: memory and latency on one large workspace,
//! measured in-process (ADR-0435).
//!
//! Each run is a fresh child process, because peak resident memory is a
//! high-water mark for the process and a second run in the same process would
//! read the first one's peak. The parent re-executes the binary once per run,
//! reads the child's one JSON line, and reports the minimum of the runs with
//! the spread beside it.
//!
//! A timing run reports the four workspace numbers. A retained-memory run
//! computes each never-evicted file query for a sample of files, one file at a
//! time on one thread, and differences the allocator's live-byte counter
//! around each, so the delta is what that query's memo keeps for the file. It
//! needs the binary built with `--features alloc-stats`; without it the
//! counter is absent and the report says so.

use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rowan::{TextRange, TextSize};
use serde::{Deserialize, Serialize};
use vlie_common::{FileId, SyntaxKind};
use vlie_parser::{SyntaxNode, TextEdit};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_vfs::Vfs;

use crate::streams::report;

// REQ-3903 and REQ-3904 define the strict startup thresholds at this size.
const STARTUP_TARGET_FILES: usize = 50_000;
const COLD_START_TARGET_SECS: u64 = 10;
const WARM_START_TARGET_SECS: u64 = 2;

/// The four workspace numbers of one timing run.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkspaceRun {
    /// Physical source files indexed, excluding additional compilation views.
    pub files: usize,
    /// Time from an empty database until the workspace type index is built.
    /// A persisted type entry leaves its file's item tree unloaded.
    pub fully_parsed: Duration,
    /// Peak resident memory once the workspace is indexed, in bytes.
    pub peak_rss_after_indexing: Option<u64>,
    /// Resident memory once the workspace is indexed, with every file closed,
    /// in bytes.
    pub rss_after_indexing: Option<u64>,
    /// Peak resident memory once the cold run's content indexes are written
    /// to the store too, in bytes: the high-water mark of a first start.
    pub peak_rss_after_persisting: Option<u64>,
    /// Resident memory once the content indexes are written, in bytes; it
    /// counts the store's mapped pages the run touched.
    pub rss_after_persisting: Option<u64>,
    /// Private memory after persistence, excluding reclaimable mapped pages.
    pub private_after_persisting: Option<u64>,
    /// Time to re-analyze one file after an edit inside one method body, or
    /// `None` when no file has a method body to edit.
    pub edit_reanalysis: Option<Duration>,
    /// What searching the classpath's types and members cost, or `None` when
    /// the workspace has no classpath archive.
    #[serde(default)]
    pub library_symbols: Option<LibrarySymbolRun>,
}

/// The `workspace/symbol` search of the classpath's archives in one timing
/// run: the cold run builds each archive's symbol index and stores it, and
/// every later run reads them from the library cache (SPC-0270).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LibrarySymbolRun {
    /// Archives on the classpath.
    pub archives: usize,
    /// Time of the first search with dependencies, which brings every
    /// archive's symbol index in.
    pub first_search: Duration,
    /// The fastest of the following searches, each for a new query.
    pub repeat_search: Duration,
    /// Class indexes this run built from archives rather than the cache.
    pub class_indexes_built: usize,
    /// Symbol indexes this run built from archives rather than the cache.
    pub symbol_indexes_built: usize,
}

/// Bytes one never-evicted query retains per file, over a sample.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueryRetained {
    /// The query's name.
    pub query: String,
    /// Files sampled.
    pub files: usize,
    /// Mean bytes retained per file.
    pub mean_bytes: f64,
    /// Bytes retained per KiB of source text.
    pub bytes_per_source_kib: f64,
}

/// What a child reports on its one line of output.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum ChildReport {
    Timings(Box<WorkspaceRun>),
    Retained { queries: Option<Vec<QueryRetained>> },
}

/// Clear the measurement caches, run `runs` timing children and one
/// retained-memory child on `project_dir`, and print the report to stderr.
///
/// # Errors
///
/// Returns `Err` when cache setup, re-execution, or a child fails.
pub fn run_workspace(
    project_dir: &Path,
    runs: usize,
    sample: usize,
    verbose: bool,
    log_format: vlie::cli::LogFormat,
) -> std::io::Result<()> {
    if std::env::var("VLIE_STORE").as_deref() == Ok("0") {
        return Err(std::io::Error::other(
            "workspace startup measurements require the persistent store",
        ));
    }
    let exe = std::env::current_exe()?;
    let project_dir = std::path::absolute(project_dir)?;
    let cache_dir = project_dir.join(".vlie/cache");
    std::fs::create_dir_all(&cache_dir)?;
    // Hold the lock through all children so overlapping benchmarks on the same
    // workspace cannot clear each other's caches.
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(cache_dir.join("workspace-bench.lock"))?;
    lock.lock()?;
    let library_cache = cache_dir.join("workspace-bench");
    reset_caches(&library_cache)?;
    // The parent has already reported an invalid filter or stack setting.
    // Children inherit valid directives and the parent's verbosity.
    let (filter, notice) = vlie::logging::filter("warn", verbose);
    let fallback_filter = notice.map(|_| filter.to_string());
    let logging = ChildLogging {
        verbose,
        log_format,
        fallback_filter: fallback_filter.as_deref(),
    };
    let mut timings = Vec::with_capacity(runs);
    for run in 0..runs.max(1) {
        report(format_args!("run {}/{}...", run + 1, runs.max(1)));
        match spawn_child(
            &exe,
            &project_dir,
            &library_cache,
            "timings",
            sample,
            &logging,
        )? {
            ChildReport::Timings(measured) => timings.push(*measured),
            ChildReport::Retained { .. } => return Err(unexpected_child()),
        }
    }
    let retained = match spawn_child(
        &exe,
        &project_dir,
        &library_cache,
        "retained",
        sample,
        &logging,
    )? {
        ChildReport::Retained { queries } => queries,
        ChildReport::Timings(_) => return Err(unexpected_child()),
    };
    let report = render_report(&timings, retained.as_deref());
    std::io::stderr().write_all(report.as_bytes())
}

fn reset_caches(cache: &Path) -> std::io::Result<()> {
    // Both stores are isolated in the timing children's XDG cache base.
    match std::fs::remove_dir_all(cache) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(std::io::Error::new(
            error.kind(),
            format!("clearing benchmark cache {}: {error}", cache.display()),
        )),
    }
}

/// Run one child measurement in this process and print its report line to
/// stdout. `mode` is `timings` or `retained`.
///
/// # Errors
///
/// Returns `Err` for an unknown mode or a failed measurement or report.
pub fn run_child(project_dir: &Path, mode: &str, sample: usize) -> std::io::Result<()> {
    let report = match mode {
        "timings" => ChildReport::Timings(Box::new(measure_timings(project_dir)?)),
        "retained" => ChildReport::Retained {
            queries: measure_retained(project_dir, sample),
        },
        other => {
            return Err(std::io::Error::other(format!(
                "unknown bench mode '{other}'"
            )));
        }
    };
    let line = serde_json::to_string(&report).map_err(std::io::Error::other)?;
    writeln!(std::io::stdout(), "{line}")
}

struct ChildLogging<'a> {
    verbose: bool,
    log_format: vlie::cli::LogFormat,
    fallback_filter: Option<&'a str>,
}

fn spawn_child(
    exe: &Path,
    project_dir: &Path,
    library_cache: &Path,
    mode: &str,
    sample: usize,
    logging: &ChildLogging<'_>,
) -> std::io::Result<ChildReport> {
    let mut command = std::process::Command::new(exe);
    command
        .env("XDG_CACHE_HOME", library_cache)
        .args(["--oneshot", "bench", "workspace"])
        .arg(project_dir)
        .args(["--child", mode, "--sample", &sample.to_string()])
        .stderr(std::process::Stdio::inherit());
    if logging.verbose {
        command.arg("--verbose");
    }
    if logging.log_format == vlie::cli::LogFormat::Json {
        command.args(["--log-format", "json"]);
    }
    if let Some(filter) = logging.fallback_filter {
        command.env("VLIE_LOG", filter);
    }
    if vlie_common::depth::stack_size_warning().is_some() {
        command.env(
            "VLIE_STACK_SIZE",
            (vlie_common::depth::stack_size() / (1024 * 1024)).to_string(),
        );
    }
    let output = command.output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(format!(
            "bench child '{mode}' failed: {}",
            output.status
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().last().unwrap_or_default();
    serde_json::from_str(line).map_err(std::io::Error::other)
}

fn unexpected_child() -> std::io::Error {
    std::io::Error::other("bench child reported the wrong mode")
}

/// One timing run: index to `FullyParsed`, read memory, then edit one body.
fn measure_timings(project_dir: &Path) -> std::io::Result<WorkspaceRun> {
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();

    let started = Instant::now();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, project_dir);
    if let Some(warning) = &report.model_warning {
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "warning: {warning}");
    }
    let files = sources(&db, &report.files_indexed);
    // Later runs can index unchanged files from the store without parsing them.
    let store = vlied::open_store(project_dir, report.model_fingerprint)
        .ok_or_else(|| std::io::Error::other("benchmark workspace store unavailable"))?;
    store.hold_files(&db, &files);
    vlie_def::persist::load(&mut db, &store, &files, &vlie_service::workspace_indexes());
    vlie_def::workspace_type_index(&db);
    let fully_parsed = started.elapsed();

    db.gc_sweep();
    vlie_common::memory::purge();
    let peak_rss_after_indexing = vlie_common::memory::peak_rss();
    let rss_after_indexing = vlie_common::memory::current_rss();
    // Full syntax trees for the search indexes are transient. Evict
    // them between batches so the benchmark can finish a cold write.
    for batch in files.chunks(2048) {
        vlie_def::persist::persist(&db, &store, batch, &vlie_service::content_indexes())
            .map_err(std::io::Error::other)?;
        db.gc_sweep();
    }
    store.reclaim_if_due();
    vlie_common::memory::purge();
    let peak_rss_after_persisting = vlie_common::memory::peak_rss();
    let rss_after_persisting = vlie_common::memory::current_rss();
    let private_after_persisting = vlie_common::memory::private_rss();

    for warning in vlie_workspace::bootstrap_classpath(&mut db, project_dir) {
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "warning: {warning}");
    }
    let edit_reanalysis = measure_edit(&mut db, &files).map_err(std::io::Error::other)?;
    let library_symbols = measure_library_symbols(&db);

    let physical_files = report
        .files_indexed
        .iter()
        .filter(|&&id| vfs.file_of(id) == id)
        .count();
    Ok(WorkspaceRun {
        files: physical_files,
        fully_parsed,
        peak_rss_after_indexing,
        rss_after_indexing,
        peak_rss_after_persisting,
        rss_after_persisting,
        private_after_persisting,
        edit_reanalysis,
        library_symbols,
    })
}

/// Search the classpath's archives for types and members: once to bring
/// every archive's symbol index in, then for four more queries.
fn measure_library_symbols(db: &VlieDatabase) -> Option<LibrarySymbolRun> {
    use vlie_service::{SearchScope, workspace_symbols};
    let archives = db.classpath()?.jars(db).len();
    let search = |query: &str| {
        let started = Instant::now();
        std::hint::black_box(workspace_symbols(db, query, &SearchScope::WorkspaceAndDeps));
        started.elapsed()
    };
    let first_search = search("Map");
    let repeat_search = ["List", "String", "stream", "Builder"]
        .into_iter()
        .map(search)
        .min()?;
    let builds = vlie_stubs::index_builds();
    // The cold run's indexes reach the library cache on the writer thread;
    // wait for them, as a server that exits would, so the next run reads them.
    let waited = Instant::now();
    while waited.elapsed() < Duration::from_secs(120) {
        let flushing = Instant::now();
        vlie_stubs::flush_stub_cache();
        if flushing.elapsed() < Duration::from_secs(2) {
            break;
        }
    }
    Some(LibrarySymbolRun {
        archives,
        first_search,
        repeat_search,
        class_indexes_built: builds.class_indexes,
        symbol_indexes_built: builds.symbol_indexes,
    })
}

/// Analyze the first file with a method body, insert a space inside that
/// body as an editor would, and time the second analysis.
fn measure_edit(
    db: &mut VlieDatabase,
    files: &[SourceFile],
) -> Result<Option<Duration>, vlie_analysis::DriverError> {
    let Some((file, offset)) = files
        .iter()
        .find_map(|&file| body_offset(db, file).map(|offset| (file, offset)))
    else {
        return Ok(None);
    };
    vlie_analysis::diagnostics_for(
        db,
        &[file],
        &vlie_analysis::Schedule::Given,
        vlie_analysis::Jobs::Serial,
    )?;
    let edit = TextEdit {
        range: TextRange::empty(offset),
        new_text: Arc::from(" "),
    };
    vlie_parser::queries::edit_open_document(db, file, &edit);
    let started = Instant::now();
    vlie_analysis::diagnostics_for(
        db,
        &[file],
        &vlie_analysis::Schedule::Given,
        vlie_analysis::Jobs::Serial,
    )?;
    Ok(Some(started.elapsed()))
}

/// An offset just inside the opening brace of the file's first method,
/// constructor or function body that holds more than its braces.
fn body_offset(db: &VlieDatabase, file: SourceFile) -> Option<TextSize> {
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    root.descendants().find_map(|node| {
        let parent = node.parent()?;
        let is_body = matches!(
            (node.kind(), parent.kind()),
            (
                SyntaxKind::BLOCK,
                SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
            ) | (
                SyntaxKind::KT_BLOCK,
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            )
        );
        (is_body && u32::from(node.text_range().len()) > 2)
            .then(|| node.text_range().start() + TextSize::from(1))
    })
}

/// Bytes retained per file by each never-evicted file query, or `None` when
/// the binary has no allocation counter.
fn measure_retained(project_dir: &Path, sample: usize) -> Option<Vec<QueryRetained>> {
    vlie_common::alloc_stats::live_bytes()?;
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, project_dir);
    if let Some(warning) = &report.model_warning {
        tracing::warn!("{warning}");
    }
    let files = sources(&db, &report.files_indexed);
    let step = (files.len() / sample.max(1)).max(1);
    let sampled: Vec<SourceFile> = files.iter().copied().step_by(step).take(sample).collect();

    // Listed in dependency order, so each query's delta excludes what the
    // queries before it already retained for the same file.
    let queries: [(&str, ComputeQuery); 3] = [
        ("diet_cst", |db, file| {
            vlie_parser::queries::diet_cst(db, file);
        }),
        ("expanded_cst", |db, file| {
            vlie_parser::queries::expanded_cst(db, file);
        }),
        ("item_tree", |db, file| {
            vlie_def::queries::item_tree(db, file);
        }),
    ];
    let mut retained = [0i64; 3];
    let mut source_bytes = 0usize;
    for &file in &sampled {
        source_bytes += file.content(&db).len();
        for (slot, (_, compute)) in retained.iter_mut().zip(&queries) {
            let before = vlie_common::alloc_stats::live_bytes()?;
            compute(&db, file);
            let after = vlie_common::alloc_stats::live_bytes()?;
            *slot += after - before;
        }
    }

    let files = sampled.len().max(1);
    let source_kib = (source_bytes as f64 / 1024.0).max(f64::MIN_POSITIVE);
    Some(
        queries
            .iter()
            .zip(retained)
            .map(|((name, _), bytes)| QueryRetained {
                query: (*name).to_owned(),
                files: sampled.len(),
                mean_bytes: bytes as f64 / files as f64,
                bytes_per_source_kib: bytes as f64 / source_kib,
            })
            .collect(),
    )
}

/// Computes one query for one file, discarding the result.
type ComputeQuery = fn(&VlieDatabase, SourceFile);

fn sources(db: &VlieDatabase, ids: &[FileId]) -> Vec<SourceFile> {
    ids.iter().filter_map(|&id| db.lookup_file(id)).collect()
}

/// The minimum and spread of each workspace number, then the retained bytes.
fn render_report(runs: &[WorkspaceRun], retained: Option<&[QueryRetained]>) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let files = runs.first().map_or(0, |r| r.files);
    let _ = writeln!(
        out,
        "Workspace of {files} file(s), {} run(s); minimum (spread):",
        runs.len()
    );
    let seconds = |pick: fn(&WorkspaceRun) -> Option<Duration>| {
        min_spread(runs.iter().filter_map(pick).map(|d| d.as_secs_f64()))
            .map(|(min, spread)| format!("{min:.3}s ({spread:.3}s)"))
            .unwrap_or_else(|| "n/a".to_owned())
    };
    let mebibytes = |pick: fn(&WorkspaceRun) -> Option<u64>| {
        min_spread(runs.iter().filter_map(pick).map(|b| b as f64 / 1_048_576.0))
            .map(|(min, spread)| format!("{min:.1} MiB ({spread:.1} MiB)"))
            .unwrap_or_else(|| "n/a".to_owned())
    };
    if files != STARTUP_TARGET_FILES {
        let _ = writeln!(
            out,
            "Startup targets are stated for 50,000 files. Comparisons use the measured file count."
        );
    }
    let _ = writeln!(
        out,
        "Cache state: cold on the first run, warm on later runs."
    );
    let verdict = |seconds: f64, target: u64| {
        if seconds < target as f64 {
            "met"
        } else {
            "missed"
        }
    };
    let cold = runs.first().map_or_else(
        || format!("n/a (target under {COLD_START_TARGET_SECS} s: no measurement)"),
        |r| {
            let seconds = r.fully_parsed.as_secs_f64();
            let result = verdict(seconds, COLD_START_TARGET_SECS);
            format!("{seconds:.3}s (target under {COLD_START_TARGET_SECS} s: {result})")
        },
    );
    let _ = writeln!(out, "  time to FullyParsed, cold  {cold}");
    let hot = &runs[runs.len().min(1)..];
    let warm = min_spread(hot.iter().map(|r| r.fully_parsed.as_secs_f64())).map_or_else(
        || format!("n/a (target under {WARM_START_TARGET_SECS} s: no measurement)"),
        |(min, spread)| {
            let result = verdict(min, WARM_START_TARGET_SECS);
            format!(
                "{min:.3}s ({spread:.3}s spread; target under {WARM_START_TARGET_SECS} s: {result})"
            )
        },
    );
    let _ = writeln!(out, "  time to FullyParsed, warm  {warm}");
    let _ = writeln!(
        out,
        "  peak RSS after indexing    {}",
        mebibytes(|r| r.peak_rss_after_indexing)
    );
    let _ = writeln!(
        out,
        "  RSS, every file closed     {}",
        mebibytes(|r| r.rss_after_indexing)
    );
    let _ = writeln!(
        out,
        "  peak RSS after persisting  {}",
        mebibytes(|r| r.peak_rss_after_persisting)
    );
    let _ = writeln!(
        out,
        "  RSS after persisting       {}",
        mebibytes(|r| r.rss_after_persisting)
    );
    let _ = writeln!(
        out,
        "  private after persisting   {}",
        mebibytes(|r| r.private_after_persisting)
    );
    let _ = writeln!(
        out,
        "  re-analysis after an edit  {}",
        seconds(|r| r.edit_reanalysis)
    );
    // The first run builds and stores each archive's symbol index, so its
    // search is the cold one; a hot run reads them from the library cache,
    // and its time to FullyParsed plus its first search is the warm start of
    // a workspace with library symbols (REQ-1320, target under 2 s).
    if let Some(cold) = runs.first().and_then(|r| r.library_symbols.as_ref()) {
        let _ = writeln!(
            out,
            "Library symbols over {} archive(s):\n  first search, cold         {:.3}s ({} class and {} symbol index(es) built)",
            cold.archives,
            cold.first_search.as_secs_f64(),
            cold.class_indexes_built,
            cold.symbol_indexes_built
        );
        let hot: Vec<(&WorkspaceRun, &LibrarySymbolRun)> = hot
            .iter()
            .filter_map(|r| r.library_symbols.as_ref().map(|l| (r, l)))
            .collect();
        let figure = |pick: &dyn Fn(&WorkspaceRun, &LibrarySymbolRun) -> f64| {
            min_spread(hot.iter().map(|&(r, l)| pick(r, l)))
                .map(|(min, spread)| format!("{min:.3}s ({spread:.3}s)"))
                .unwrap_or_else(|| "n/a".to_owned())
        };
        let _ = writeln!(
            out,
            "  first search, hot          {}",
            figure(&|_, l| l.first_search.as_secs_f64())
        );
        let _ = writeln!(
            out,
            "  later search, hot          {}",
            figure(&|_, l| l.repeat_search.as_secs_f64())
        );
        let _ = writeln!(
            out,
            "  warm start with libraries  {}  (FullyParsed + first search; target under 2 s)",
            figure(&|r, l| (r.fully_parsed + l.first_search).as_secs_f64())
        );
        let _ = writeln!(
            out,
            "  indexes built, hot         {}",
            hot.iter()
                .map(|(_, l)| l.class_indexes_built + l.symbol_indexes_built)
                .max()
                .map_or_else(|| "n/a".to_owned(), |n| n.to_string())
        );
    }
    match retained {
        Some(queries) => {
            let _ = writeln!(out, "Retained per file by never-evicted queries:");
            for q in queries {
                let _ = writeln!(
                    out,
                    "  {:<14} {:>10.0} B/file  {:>8.0} B per KiB of source  over {} file(s)",
                    q.query, q.mean_bytes, q.bytes_per_source_kib, q.files
                );
            }
        }
        None => {
            let _ = writeln!(
                out,
                "Retained bytes: unavailable; build with `--features alloc-stats`."
            );
        }
    }
    out
}

/// The minimum of `values` and the spread above it, or `None` for no values.
fn min_spread(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    let (min, max) = values.fold(None, |acc: Option<(f64, f64)>, v| match acc {
        None => Some((v, v)),
        Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
    })?;
    Some((min, max - min))
}

#[cfg(test)]
mod tests {
    use super::*;

    // A real cancellation in either diagnostic pass must abort the measurement.
    #[test]
    fn edit_measurement_propagates_either_analysis_failure() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use vlie_salsa::CallCancellation;

        for (name, source) in [
            ("A.java", "class A { void f() { int x = 1; } }"),
            ("A.kt", "fun f() { val x = 1 }"),
        ] {
            for (query, execution, edited) in
                [("syntax_diagnostics(", 1, false), ("full_cst(", 2, true)]
            {
                let cancellation = Arc::new(CallCancellation::default());
                let executions = Arc::new(AtomicUsize::new(0));
                let mut db = VlieDatabase::with_event_hook({
                    let cancellation = cancellation.clone();
                    let executions = executions.clone();
                    move |event| {
                        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
                            && format!("{:?}", event.kind).contains(query)
                            && executions.fetch_add(1, Ordering::AcqRel) + 1 == execution
                        {
                            cancellation.cancel();
                        }
                    }
                });
                let mut vfs = Vfs::new();
                let project = tempfile::tempdir().unwrap();
                std::fs::write(project.path().join(name), source).unwrap();
                let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, project.path());
                let files = sources(&db, &report.files_indexed);
                assert_eq!(
                    executions.load(Ordering::Acquire),
                    0,
                    "{name}: {query} before measurement"
                );
                db.set_call(Some(cancellation.clone()));
                let result = measure_edit(&mut db, &files);
                assert_eq!(
                    result,
                    Err(vlie_analysis::DriverError::Cancelled),
                    "{name}: {query} execution {execution}"
                );
                assert_eq!(
                    executions.load(Ordering::Acquire),
                    execution,
                    "{name}: {query}"
                );
                assert!(cancellation.finish(), "{name}: {query} did not cancel");
                db.set_call(None);
                assert_eq!(
                    files[0].content(&db).len(),
                    source.len() + usize::from(edited),
                    "{name}: {query} edit state"
                );
            }
        }
    }

    #[test]
    fn edit_measurement_without_a_body_has_no_duration() {
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let project = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("A.java"), "interface A { void f(); }").unwrap();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, project.path());
        let files = sources(&db, &report.files_indexed);
        assert_eq!(files.len(), 1);
        assert_eq!(measure_edit(&mut db, &files), Ok(None));
    }

    fn startup_run(files: usize, milliseconds: u64) -> WorkspaceRun {
        WorkspaceRun {
            files,
            fully_parsed: Duration::from_millis(milliseconds),
            peak_rss_after_indexing: None,
            rss_after_indexing: None,
            peak_rss_after_persisting: None,
            rss_after_persisting: None,
            private_after_persisting: None,
            edit_reanalysis: None,
            library_symbols: None,
        }
    }

    #[test]
    fn startup_report_compares_the_first_and_fastest_later_runs_with_strict_targets() {
        let run = |milliseconds| startup_run(50_000, milliseconds);
        let report = render_report(&[run(9_500), run(2_500), run(2_000)], None);
        assert!(report.contains("Workspace of 50000 file(s)"));
        assert!(report.contains("cold  9.500s (target under 10 s: met)"));
        assert!(report.contains("warm  2.000s (0.500s spread; target under 2 s: missed)"));

        let report = render_report(&[run(10_000), run(1_500)], None);
        assert!(report.contains("cold  10.000s (target under 10 s: missed)"));
        assert!(report.contains("warm  1.500s (0.000s spread; target under 2 s: met)"));
    }

    #[test]
    fn startup_report_names_reference_size_and_missing_warm_sample() {
        for files in [49_999, 50_001] {
            let report = render_report(&[startup_run(files, 500)], None);
            assert!(report.contains(&format!("Workspace of {files} file(s)")));
            assert!(report.contains("Startup targets are stated for 50,000 files"));
            assert!(report.contains("warm  n/a (target under 2 s: no measurement)"));
        }
    }

    #[test]
    fn resetting_startup_caches_clears_previous_runs_and_preserves_other_project_data() {
        let project = tempfile::tempdir().unwrap();
        let library_cache = project.path().join(".vlie/cache/workspace-bench");
        let store_base =
            vlie_def::persist::workspace_store_dir_in(project.path(), &library_cache.join("vlie"));
        let store = store_base.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
        let other_format =
            store_base.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION + 1));
        let other_cache = vlie_stubs::default_cache_dir(Some(project.path()));
        for directory in [&store, &other_format, &library_cache, &other_cache] {
            std::fs::create_dir_all(directory).unwrap();
            std::fs::write(directory.join("prior-run"), "").unwrap();
        }

        reset_caches(&library_cache).unwrap();
        assert!(!store.exists());
        assert!(!library_cache.exists());
        assert!(!other_format.exists());
        assert!(other_cache.join("prior-run").is_file());
        reset_caches(&library_cache).unwrap();
    }

    #[test]
    fn min_spread_reports_the_minimum_and_the_range_above_it() {
        assert_eq!(min_spread([3.0, 1.0, 2.0].into_iter()), Some((1.0, 2.0)));
        assert_eq!(min_spread(std::iter::empty()), None);
    }

    #[test]
    fn the_report_gives_the_library_symbol_warm_start() {
        let run = |first: u64, built: usize| WorkspaceRun {
            files: 3,
            fully_parsed: Duration::from_millis(500),
            peak_rss_after_indexing: None,
            rss_after_indexing: None,
            peak_rss_after_persisting: None,
            rss_after_persisting: None,
            private_after_persisting: None,
            edit_reanalysis: None,
            library_symbols: Some(LibrarySymbolRun {
                archives: 7,
                first_search: Duration::from_millis(first),
                repeat_search: Duration::from_millis(4),
                class_indexes_built: built,
                symbol_indexes_built: built,
            }),
        };
        let report = render_report(&[run(9_000, 7), run(300, 0)], None);
        assert!(report.contains("Library symbols over 7 archive(s)"));
        assert!(report.contains("first search, cold         9.000s (7 class and 7 symbol"));
        assert!(report.contains("first search, hot          0.300s"));
        assert!(report.contains("warm start with libraries  0.800s"));
        assert!(report.contains("indexes built, hot         0"));
    }

    #[test]
    fn the_report_says_when_retained_bytes_are_unavailable() {
        let run = WorkspaceRun {
            files: 3,
            fully_parsed: Duration::from_millis(10),
            peak_rss_after_indexing: Some(1_048_576),
            rss_after_indexing: None,
            peak_rss_after_persisting: Some(2_097_152),
            rss_after_persisting: None,
            private_after_persisting: None,
            edit_reanalysis: None,
            library_symbols: None,
        };
        let report = render_report(&[run], None);
        assert!(report.contains("time to FullyParsed, cold  0.010s"));
        assert!(report.contains("time to FullyParsed, warm  n/a"));
        assert!(report.contains("RSS, every file closed     n/a"));
        assert!(report.contains("peak RSS after persisting  2.0 MiB"));
        assert!(report.contains("--features alloc-stats"));
    }
}
