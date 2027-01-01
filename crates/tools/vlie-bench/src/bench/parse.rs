// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench parse`: parser throughput over a source corpus, with no
//! analysis around it. `--mode compare` times the full and the diet parse of the
//! same in-memory files in alternating, paired iterations.

use std::fs;
use std::hint::black_box;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use walkdir::WalkDir;

use vlie_parse_queries::{ParseMode, parse_java, parse_kotlin, parse_kotlin_script};

use super::probe;
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};

/// Which parse mode `bench parse` times.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum BenchMode {
    /// Full parse of every file.
    #[default]
    Full,
    /// Diet parse of every file: bodies become stubs.
    Diet,
    /// Both modes on the same files, in alternating paired iterations, with the
    /// diet-over-full speedup.
    Compare,
}

impl BenchMode {
    pub fn parse_modes(self) -> &'static [ParseMode] {
        match self {
            Self::Full => &[ParseMode::Full],
            Self::Diet => &[ParseMode::Diet],
            Self::Compare => &[ParseMode::Full, ParseMode::Diet],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Diet => "diet",
            Self::Compare => "compare",
        }
    }
}

pub fn mode_label(mode: ParseMode) -> &'static str {
    match mode {
        ParseMode::Full => "full",
        ParseMode::Diet => "diet",
    }
}

#[derive(Args)]
pub struct ParseArgs {
    #[arg(default_value = "kotlin")]
    pub lang: String,

    #[arg(long)]
    pub dir: Option<PathBuf>,

    #[arg(long, default_value = "20")]
    pub iterations: usize,

    #[arg(long, default_value = "5")]
    pub warmup: usize,

    /// Parse mode to time: `full`, `diet`, or `compare` (both, paired).
    #[arg(long, value_enum, default_value_t)]
    pub mode: BenchMode,

    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    pub label: Option<String>,
}

pub enum Language {
    Kotlin,
    Java,
}

impl Language {
    pub fn from_name(name: &str) -> Result<Self> {
        match name {
            "kotlin" | "kt" => Ok(Self::Kotlin),
            "java" => Ok(Self::Java),
            other => bail!("unsupported language: {other}. Use 'kotlin' or 'java'."),
        }
    }

    pub fn extensions(&self) -> &[&str] {
        match self {
            Self::Kotlin => &["kt", "kts"],
            Self::Java => &["java"],
        }
    }

    pub fn default_dir(&self, workspace_root: &Path) -> PathBuf {
        workspace_root
            .join("tests/.cache")
            .join(self.display_name())
    }

    fn display_name(&self) -> &str {
        match self {
            Self::Kotlin => "kotlin",
            Self::Java => "java",
        }
    }

    fn parse_all(&self, sources: &SourceFiles, mode: ParseMode) {
        for (name, src) in &sources.entries {
            match self {
                Self::Kotlin if name.ends_with(".kts") => {
                    drop(black_box(parse_kotlin_script(black_box(src), mode)));
                }
                Self::Kotlin => drop(black_box(parse_kotlin(black_box(src), mode))),
                Self::Java => drop(black_box(parse_java(black_box(src), mode))),
            }
        }
    }
}

pub struct SourceFiles {
    entries: Vec<(String, String)>,
    total_bytes: u64,
}

impl SourceFiles {
    /// Creates a source corpus from named, already loaded UTF-8 texts.
    pub fn from_entries(entries: Vec<(String, String)>) -> Self {
        let total_bytes = entries.iter().map(|(_, text)| text.len() as u64).sum();
        Self {
            entries,
            total_bytes,
        }
    }

    fn load(dir: &Path, extensions: &[&str]) -> Result<Self> {
        if !dir.is_dir() {
            bail!(
                "corpus directory does not exist: {}. Download it with `cargo xtask corpus download`.",
                dir.display()
            );
        }
        let mut entries = Vec::new();

        for entry in WalkDir::new(dir) {
            let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !extensions.contains(&ext) {
                continue;
            }
            match fs::read_to_string(path) {
                Ok(content) => {
                    let name = path
                        .strip_prefix(dir)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .to_string();
                    entries.push((name, content));
                }
                Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                    writeln!(
                        std::io::stderr(),
                        "  warning: skipping non-UTF8 file: {}",
                        path.display()
                    )
                    .expect("failed printing to stderr");
                }
                Err(error) => {
                    return Err(error).with_context(|| format!("reading {}", path.display()));
                }
            }
        }

        Ok(Self::from_entries(entries))
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn total_mb(&self) -> f64 {
        self.total_bytes as f64 / (1024.0 * 1024.0)
    }
}

pub struct BenchStats {
    pub median: Duration,
    pub best: Duration,
    pub total_mb: f64,
    pub file_count: usize,
    pub parser_name: String,
}

fn per_sec(amount: f64, secs: f64) -> f64 {
    if secs > 0.0 { amount / secs } else { 0.0 }
}

fn print_iteration(label: &str, i: usize, elapsed: Duration, total_mb: f64, file_count: usize) {
    let secs = elapsed.as_secs_f64();
    let ms = secs * 1000.0;
    let throughput = per_sec(total_mb, secs);
    let files_per_sec = per_sec(file_count as f64, secs);
    writeln!(
        std::io::stdout(),
        "  {label} {i}: {ms:.1} ms  ({throughput:.1} MB/s, {files_per_sec:.0} files/s)",
        label = label,
        i = i,
        ms = ms,
        throughput = throughput,
        files_per_sec = files_per_sec,
    )
    .expect("failed printing to stdout");
}

/// Times one pass of `mode` over every file.
fn time_pass(sources: &SourceFiles, language: &Language, mode: ParseMode) -> Duration {
    let start = Instant::now();
    language.parse_all(sources, mode);
    start.elapsed()
}

/// The modes of iteration `i`, in the order they run: a compare run swaps the order on
/// every other iteration, so neither mode always runs first on a warm or cold cache.
pub fn pass_order(modes: &[ParseMode], i: usize) -> Vec<ParseMode> {
    let mut order = modes.to_vec();
    if i % 2 == 1 {
        order.reverse();
    }
    order
}

/// Runs `count` passes of every mode, printing each, and returns the durations per mode
/// in `modes` order.
pub fn run_passes(
    sources: &SourceFiles,
    language: &Language,
    modes: &[ParseMode],
    count: usize,
    label: &str,
) -> Vec<Vec<Duration>> {
    let total_mb = sources.total_mb();
    let file_count = sources.len();
    let mut durations = vec![Vec::with_capacity(count); modes.len()];
    for i in 0..count {
        for mode in pass_order(modes, i) {
            let elapsed = time_pass(sources, language, mode);
            let tag = if modes.len() > 1 {
                format!("{label} [{}]", mode_label(mode))
            } else {
                label.to_owned()
            };
            print_iteration(&tag, i + 1, elapsed, total_mb, file_count);
            if let Some(slot) = modes.iter().position(|m| *m == mode) {
                durations[slot].push(elapsed);
            }
        }
    }
    durations
}

pub fn compute_stats(
    durations: &mut [Duration],
    sources: &SourceFiles,
    parser_name: &str,
) -> BenchStats {
    durations.sort();
    let median = durations[durations.len() / 2];
    let best = durations[0];

    BenchStats {
        median,
        best,
        total_mb: sources.total_mb(),
        file_count: sources.len(),
        parser_name: parser_name.to_string(),
    }
}

fn print_summary(stats: &BenchStats, total_bytes: u64) {
    let median_secs = stats.median.as_secs_f64();
    writeln!(
        std::io::stdout(),
        "\n--- Summary (vlie {} parser) ---",
        stats.parser_name
    )
    .expect("failed printing to stdout");
    writeln!(std::io::stdout(), "  Files:      {}", stats.file_count)
        .expect("failed printing to stdout");
    writeln!(
        std::io::stdout(),
        "  Total size: {:.2} MB ({total_bytes} bytes)",
        stats.total_mb
    )
    .expect("failed printing to stdout");
    writeln!(
        std::io::stdout(),
        "  Best:       {:.1} ms",
        stats.best.as_secs_f64() * 1000.0
    )
    .expect("failed printing to stdout");
    writeln!(
        std::io::stdout(),
        "  Median:     {:.1} ms",
        median_secs * 1000.0
    )
    .expect("failed printing to stdout");
    writeln!(
        std::io::stdout(),
        "  Throughput: {:.1} MB/s  ({:.0} files/s)",
        per_sec(stats.total_mb, median_secs),
        per_sec(stats.file_count as f64, median_secs)
    )
    .expect("failed printing to stdout");
}

/// How many times faster `diet` is than `full`, by median: above 1.0 the diet parse wins.
pub fn diet_speedup(full: &BenchStats, diet: &BenchStats) -> f64 {
    per_sec(full.median.as_secs_f64(), diet.median.as_secs_f64())
}

fn print_comparison(full: &BenchStats, diet: &BenchStats) {
    writeln!(
        std::io::stdout(),
        "\n--- Comparison (median, diet vs full) ---"
    )
    .expect("failed printing to stdout");
    writeln!(
        std::io::stdout(),
        "  full: {:.1} ms  ({:.1} MB/s)",
        full.median.as_secs_f64() * 1000.0,
        per_sec(full.total_mb, full.median.as_secs_f64())
    )
    .expect("failed printing to stdout");
    writeln!(
        std::io::stdout(),
        "  diet: {:.1} ms  ({:.1} MB/s)",
        diet.median.as_secs_f64() * 1000.0,
        per_sec(diet.total_mb, diet.median.as_secs_f64())
    )
    .expect("failed printing to stdout");
    writeln!(
        std::io::stdout(),
        "  full / diet: {:.2}x",
        diet_speedup(full, diet)
    )
    .expect("failed printing to stdout");
}

pub fn run(args: ParseArgs) -> Result<()> {
    let root = probe::workspace_root()?;
    run_in(args, &root)?;
    Ok(())
}

pub fn run_in(args: ParseArgs, workspace_root: &Path) -> Result<PathBuf> {
    if args.iterations == 0 {
        bail!("--iterations must be at least 1");
    }
    let language = Language::from_name(&args.lang)?;

    let corpus_dir = args
        .dir
        .unwrap_or_else(|| language.default_dir(workspace_root));

    let conditions = Conditions::current(&probe::own_profile(), None, false);
    writeln!(std::io::stdout(), "{}", conditions.describe()).expect("failed printing to stdout");
    writeln!(
        std::io::stdout(),
        "Loading files from: {}",
        corpus_dir.display()
    )
    .expect("failed printing to stdout");
    let sources = SourceFiles::load(&corpus_dir, language.extensions())?;
    writeln!(
        std::io::stdout(),
        "Loaded {} files ({:.2} MB, {} bytes) into memory.",
        sources.len(),
        sources.total_mb(),
        sources.total_bytes
    )
    .expect("failed printing to stdout");

    if sources.len() == 0 {
        bail!("no source files found in {}", corpus_dir.display());
    }

    let modes = args.mode.parse_modes();
    writeln!(
        std::io::stdout(),
        "Running {} warmup + {} measured iterations ({:?})...\n",
        args.warmup,
        args.iterations,
        args.mode
    )
    .expect("failed printing to stdout");

    run_passes(&sources, &language, modes, args.warmup, "warmup");
    writeln!(std::io::stdout()).expect("failed printing to stdout");

    let mut durations = run_passes(&sources, &language, modes, args.iterations, "iter");
    let mut figures = Vec::with_capacity(modes.len() + 3);
    for (mode, mode_durations) in modes.iter().zip(&durations) {
        figures.push(Figure::new(
            mode_label(*mode),
            Unit::Seconds,
            mode_durations.iter().map(Duration::as_secs_f64).collect(),
        ));
    }
    figures.push(Figure::new(
        "iterations",
        Unit::Count,
        vec![args.iterations as f64],
    ));
    figures.push(Figure::new(
        "files",
        Unit::Count,
        vec![sources.len() as f64],
    ));
    figures.push(Figure::new(
        "bytes",
        Unit::Count,
        vec![sources.total_bytes as f64],
    ));

    let stats: Vec<BenchStats> = durations
        .iter_mut()
        .map(|d| compute_stats(d, &sources, language.display_name()))
        .collect();
    for (mode, stats) in modes.iter().zip(&stats) {
        writeln!(std::io::stdout(), "\n[{} parse]", mode_label(*mode))
            .expect("failed printing to stdout");
        print_summary(stats, sources.total_bytes);
    }
    if let [full, diet] = stats.as_slice() {
        print_comparison(full, diet);
    }

    let record = Record {
        kind: "parse".to_string(),
        label: args
            .label
            .unwrap_or_else(|| format!("parse-{}-{}", language.display_name(), args.mode.label())),
        gated: false,
        conditions,
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: format!("{} ({})", language.display_name(), args.mode.label()),
            figures,
        }],
    };
    let path = record.save(workspace_root)?;
    writeln!(std::io::stdout()).expect("failed printing to stdout");
    writeln!(std::io::stdout(), "saved {}", path.display()).expect("failed printing to stdout");
    Ok(path)
}
