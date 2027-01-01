// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench parse`: parser throughput over a source corpus, with no
//! analysis around it. `--mode compare` times the full and the diet parse of the
//! same in-memory files in alternating, paired iterations.

use std::fs;
use std::hint::black_box;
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
enum BenchMode {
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
    fn parse_modes(self) -> &'static [ParseMode] {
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

fn mode_label(mode: ParseMode) -> &'static str {
    match mode {
        ParseMode::Full => "full",
        ParseMode::Diet => "diet",
    }
}

#[derive(Args)]
pub(crate) struct ParseArgs {
    #[arg(default_value = "kotlin")]
    lang: String,

    #[arg(long)]
    dir: Option<PathBuf>,

    #[arg(long, default_value = "20")]
    iterations: usize,

    #[arg(long, default_value = "5")]
    warmup: usize,

    /// Parse mode to time: `full`, `diet`, or `compare` (both, paired).
    #[arg(long, value_enum, default_value_t)]
    mode: BenchMode,

    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    label: Option<String>,
}

enum Language {
    Kotlin,
    Java,
}

impl Language {
    fn from_name(name: &str) -> Result<Self> {
        match name {
            "kotlin" | "kt" => Ok(Self::Kotlin),
            "java" => Ok(Self::Java),
            other => bail!("unsupported language: {other}. Use 'kotlin' or 'java'."),
        }
    }

    fn extensions(&self) -> &[&str] {
        match self {
            Self::Kotlin => &["kt", "kts"],
            Self::Java => &["java"],
        }
    }

    fn default_dir(&self, workspace_root: &Path) -> PathBuf {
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

struct SourceFiles {
    entries: Vec<(String, String)>,
    total_bytes: u64,
}

impl SourceFiles {
    fn load(dir: &Path, extensions: &[&str]) -> Result<Self> {
        if !dir.is_dir() {
            bail!(
                "corpus directory does not exist: {}. Download it with `cargo xtask corpus download`.",
                dir.display()
            );
        }
        let mut entries = Vec::new();
        let mut total_bytes: u64 = 0;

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
                    total_bytes += content.len() as u64;
                    let name = path
                        .strip_prefix(dir)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .to_string();
                    entries.push((name, content));
                }
                Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                    eprintln!("  warning: skipping non-UTF8 file: {}", path.display());
                }
                Err(error) => {
                    return Err(error).with_context(|| format!("reading {}", path.display()));
                }
            }
        }

        Ok(Self {
            entries,
            total_bytes,
        })
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn total_mb(&self) -> f64 {
        self.total_bytes as f64 / (1024.0 * 1024.0)
    }
}

struct BenchStats {
    median: Duration,
    best: Duration,
    total_mb: f64,
    file_count: usize,
    parser_name: String,
}

fn per_sec(amount: f64, secs: f64) -> f64 {
    if secs > 0.0 { amount / secs } else { 0.0 }
}

fn print_iteration(label: &str, i: usize, elapsed: Duration, total_mb: f64, file_count: usize) {
    let secs = elapsed.as_secs_f64();
    let ms = secs * 1000.0;
    let throughput = per_sec(total_mb, secs);
    let files_per_sec = per_sec(file_count as f64, secs);
    println!(
        "  {label} {i}: {ms:.1} ms  ({throughput:.1} MB/s, {files_per_sec:.0} files/s)",
        label = label,
        i = i,
        ms = ms,
        throughput = throughput,
        files_per_sec = files_per_sec,
    );
}

/// Times one pass of `mode` over every file.
fn time_pass(sources: &SourceFiles, language: &Language, mode: ParseMode) -> Duration {
    let start = Instant::now();
    language.parse_all(sources, mode);
    start.elapsed()
}

/// The modes of iteration `i`, in the order they run: a compare run swaps the order on
/// every other iteration, so neither mode always runs first on a warm or cold cache.
fn pass_order(modes: &[ParseMode], i: usize) -> Vec<ParseMode> {
    let mut order = modes.to_vec();
    if i % 2 == 1 {
        order.reverse();
    }
    order
}

/// Runs `count` passes of every mode, printing each, and returns the durations per mode
/// in `modes` order.
fn run_passes(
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

fn compute_stats(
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
    println!("\n--- Summary (vlie {} parser) ---", stats.parser_name);
    println!("  Files:      {}", stats.file_count);
    println!(
        "  Total size: {:.2} MB ({total_bytes} bytes)",
        stats.total_mb
    );
    println!("  Best:       {:.1} ms", stats.best.as_secs_f64() * 1000.0);
    println!("  Median:     {:.1} ms", median_secs * 1000.0);
    println!(
        "  Throughput: {:.1} MB/s  ({:.0} files/s)",
        per_sec(stats.total_mb, median_secs),
        per_sec(stats.file_count as f64, median_secs)
    );
}

/// How many times faster `diet` is than `full`, by median: above 1.0 the diet parse wins.
fn diet_speedup(full: &BenchStats, diet: &BenchStats) -> f64 {
    per_sec(full.median.as_secs_f64(), diet.median.as_secs_f64())
}

fn print_comparison(full: &BenchStats, diet: &BenchStats) {
    println!("\n--- Comparison (median, diet vs full) ---");
    println!(
        "  full: {:.1} ms  ({:.1} MB/s)",
        full.median.as_secs_f64() * 1000.0,
        per_sec(full.total_mb, full.median.as_secs_f64())
    );
    println!(
        "  diet: {:.1} ms  ({:.1} MB/s)",
        diet.median.as_secs_f64() * 1000.0,
        per_sec(diet.total_mb, diet.median.as_secs_f64())
    );
    println!("  full / diet: {:.2}x", diet_speedup(full, diet));
}

pub(crate) fn run(args: ParseArgs) -> Result<()> {
    let root = probe::workspace_root()?;
    run_in(args, &root)?;
    Ok(())
}

fn run_in(args: ParseArgs, workspace_root: &Path) -> Result<PathBuf> {
    if args.iterations == 0 {
        bail!("--iterations must be at least 1");
    }
    let language = Language::from_name(&args.lang)?;

    let corpus_dir = args
        .dir
        .unwrap_or_else(|| language.default_dir(workspace_root));

    let conditions = Conditions::current(&probe::own_profile(), None, false);
    println!("{}", conditions.describe());
    println!("Loading files from: {}", corpus_dir.display());
    let sources = SourceFiles::load(&corpus_dir, language.extensions())?;
    println!(
        "Loaded {} files ({:.2} MB, {} bytes) into memory.",
        sources.len(),
        sources.total_mb(),
        sources.total_bytes
    );

    if sources.len() == 0 {
        bail!("no source files found in {}", corpus_dir.display());
    }

    let modes = args.mode.parse_modes();
    println!(
        "Running {} warmup + {} measured iterations ({:?})...\n",
        args.warmup, args.iterations, args.mode
    );

    run_passes(&sources, &language, modes, args.warmup, "warmup");
    println!();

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
        println!("\n[{} parse]", mode_label(*mode));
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
    println!();
    println!("saved {}", path.display());
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn language_from_name_parses_correctly() {
        assert!(Language::from_name("kotlin").is_ok());
        assert!(Language::from_name("kt").is_ok());
        assert!(Language::from_name("java").is_ok());
        assert!(Language::from_name("rust").is_err());
    }

    #[test]
    fn language_extensions_match_expected() {
        assert_eq!(Language::Kotlin.extensions(), &["kt", "kts"]);
        assert_eq!(Language::Java.extensions(), &["java"]);
    }

    #[test]
    fn compute_stats_with_single_sample() {
        let mut d = vec![Duration::from_millis(100)];
        let stats = compute_stats(
            &mut d,
            &SourceFiles {
                entries: vec![("a".into(), "x".into())],
                total_bytes: 1,
            },
            "test",
        );
        assert_eq!(stats.best, Duration::from_millis(100));
        assert_eq!(stats.median, Duration::from_millis(100));
        assert_eq!(stats.file_count, 1);
    }

    #[test]
    fn compute_stats_with_odd_count() {
        let mut d = vec![
            Duration::from_millis(300),
            Duration::from_millis(100),
            Duration::from_millis(200),
        ];
        let stats = compute_stats(
            &mut d,
            &SourceFiles {
                entries: vec![("a".into(), "x".into()); 3],
                total_bytes: 3,
            },
            "test",
        );
        assert_eq!(stats.best, Duration::from_millis(100));
        assert_eq!(stats.median, Duration::from_millis(200));
    }

    #[test]
    fn compute_stats_with_even_count() {
        let mut d = vec![
            Duration::from_millis(400),
            Duration::from_millis(100),
            Duration::from_millis(300),
            Duration::from_millis(200),
        ];
        let stats = compute_stats(
            &mut d,
            &SourceFiles {
                entries: vec![("a".into(), "x".into()); 4],
                total_bytes: 4,
            },
            "test",
        );
        assert_eq!(stats.best, Duration::from_millis(100));
        assert_eq!(stats.median, Duration::from_millis(300));
    }

    #[test]
    fn source_files_total_mb_sums_correctly() {
        let sf = SourceFiles {
            entries: vec![("a".into(), "hello".into())],
            total_bytes: 5,
        };
        assert!((sf.total_mb() - 4.768e-6).abs() < 1e-8);
    }

    fn stats(median_ms: u64) -> BenchStats {
        BenchStats {
            median: Duration::from_millis(median_ms),
            best: Duration::from_millis(median_ms),
            total_mb: 1.0,
            file_count: 1,
            parser_name: "test".into(),
        }
    }

    #[test]
    fn mode_defaults_to_full_and_expands_to_parse_modes() {
        assert_eq!(BenchMode::default(), BenchMode::Full);
        assert_eq!(BenchMode::Full.parse_modes(), [ParseMode::Full]);
        assert_eq!(BenchMode::Diet.parse_modes(), [ParseMode::Diet]);
        assert_eq!(
            BenchMode::Compare.parse_modes(),
            [ParseMode::Full, ParseMode::Diet]
        );
        assert_eq!(mode_label(ParseMode::Full), "full");
        assert_eq!(mode_label(ParseMode::Diet), "diet");
    }

    #[test]
    fn compare_alternates_which_mode_runs_first() {
        let modes = BenchMode::Compare.parse_modes();
        assert_eq!(pass_order(modes, 0), [ParseMode::Full, ParseMode::Diet]);
        assert_eq!(pass_order(modes, 1), [ParseMode::Diet, ParseMode::Full]);
        assert_eq!(pass_order(modes, 2), [ParseMode::Full, ParseMode::Diet]);
    }

    #[test]
    fn diet_speedup_is_full_over_diet() {
        assert!((diet_speedup(&stats(300), &stats(100)) - 3.0).abs() < 1e-9);
        assert!(diet_speedup(&stats(100), &stats(200)) < 1.0);
    }

    #[test]
    fn run_passes_records_one_duration_per_mode_and_iteration() {
        let sources = SourceFiles {
            entries: vec![("A.java".into(), "class A { void f() { } }".into())],
            total_bytes: 24,
        };
        let modes = BenchMode::Compare.parse_modes();
        let durations = run_passes(&sources, &Language::Java, modes, 3, "iter");
        assert_eq!(durations.len(), 2);
        assert!(durations.iter().all(|d| d.len() == 3));
    }

    #[test]
    fn run_rejects_zero_iterations() {
        let args = ParseArgs {
            lang: "java".into(),
            dir: Some(PathBuf::from(".")),
            iterations: 0,
            warmup: 0,
            mode: BenchMode::Compare,
            label: None,
        };
        let error = run(args).expect_err("zero iterations");
        assert!(error.to_string().contains("--iterations"));
    }

    #[test]
    fn default_corpus_dir_matches_corpus_download_layout() {
        let root = Path::new("/workspace");
        assert_eq!(
            Language::Kotlin.default_dir(root),
            root.join("tests/.cache/kotlin")
        );
        assert_eq!(
            Language::Java.default_dir(root),
            root.join("tests/.cache/java")
        );
    }

    #[test]
    fn run_in_writes_record_with_mode_iterations_and_conditions() {
        let root = tempfile::tempdir().unwrap();
        let corpus = root.path().join("tests/.cache/kotlin");
        fs::create_dir_all(&corpus).unwrap();
        let source = "class A { fun f(): Int = 1 }\n";
        let script = "println(1)\n";
        fs::write(corpus.join("A.kt"), source).unwrap();
        fs::write(corpus.join("build.gradle.kts"), script).unwrap();

        let args = ParseArgs {
            lang: "kotlin".into(),
            dir: None,
            iterations: 3,
            warmup: 1,
            mode: BenchMode::Compare,
            label: Some("parse-test".into()),
        };
        let saved = run_in(args, root.path()).unwrap();
        assert!(saved.is_file());

        let record = Record::load(root.path(), saved.to_str().unwrap()).unwrap();
        assert_eq!(record.kind, "parse");
        assert_eq!(record.label, "parse-test");
        assert!(!record.conditions.machine.is_empty());
        assert!(!record.conditions.profile.is_empty());
        assert_eq!(record.projects.len(), 1);
        let project = &record.projects[0];
        assert_eq!(project.name, "kotlin (compare)");
        assert_eq!(project.figure("full").unwrap().samples.len(), 3);
        assert_eq!(project.figure("diet").unwrap().samples.len(), 3);
        assert_eq!(project.figure("iterations").unwrap().samples, [3.0]);
        assert_eq!(project.figure("files").unwrap().samples, [2.0]);
        let bytes = project.figure("bytes").unwrap();
        assert_eq!(bytes.unit, Unit::Count);
        assert_eq!(bytes.samples, [(source.len() + script.len()) as f64]);
    }

    #[test]
    fn run_in_fails_when_corpus_directory_is_missing() {
        let root = tempfile::tempdir().unwrap();
        let args = ParseArgs {
            lang: "kotlin".into(),
            dir: None,
            iterations: 1,
            warmup: 0,
            mode: BenchMode::Full,
            label: None,
        };
        let error = run_in(args, root.path()).unwrap_err();
        assert!(error.to_string().contains("does not exist"), "{error}");
    }

    #[test]
    fn diet_speedup_handles_zero_duration() {
        assert_eq!(diet_speedup(&stats(10), &stats(0)), 0.0);
    }
}
