// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench parse`: parser throughput over a source corpus, with no
//! analysis around it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use clap::Args;
use walkdir::WalkDir;

use vlie_parser::{ParseMode, parse_java, parse_kotlin};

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

    fn default_dir(&self) -> &str {
        match self {
            Self::Kotlin => "../../tests/.cache/kotlin-psi-full",
            Self::Java => "../../tests/.cache/java",
        }
    }

    fn display_name(&self) -> &str {
        match self {
            Self::Kotlin => "kotlin",
            Self::Java => "java",
        }
    }

    fn parse_all(&self, sources: &SourceFiles) {
        match self {
            Self::Kotlin => {
                for (_, src) in &sources.entries {
                    let _ = parse_kotlin(src, ParseMode::Full);
                }
            }
            Self::Java => {
                for (_, src) in &sources.entries {
                    let _ = parse_java(src, ParseMode::Full);
                }
            }
        }
    }
}

struct SourceFiles {
    entries: Vec<(String, String)>,
    total_bytes: u64,
}

impl SourceFiles {
    fn load(dir: &Path, extensions: &[&str]) -> Self {
        let mut entries = Vec::new();
        let mut total_bytes: u64 = 0;

        for entry in WalkDir::new(dir).into_iter().filter_map(|e| e.ok()) {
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
                Err(_) => {
                    eprintln!("  warning: skipping non-UTF8 file: {}", path.display());
                }
            }
        }

        Self {
            entries,
            total_bytes,
        }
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

fn print_iteration(label: &str, i: usize, elapsed: Duration, total_mb: f64, file_count: usize) {
    let ms = elapsed.as_secs_f64() * 1000.0;
    let throughput = total_mb / elapsed.as_secs_f64();
    let files_per_sec = file_count as f64 / elapsed.as_secs_f64();
    println!(
        "  {label} {i}: {ms:.1} ms  ({throughput:.1} MB/s, {files_per_sec:.0} files/s)",
        label = label,
        i = i,
        ms = ms,
        throughput = throughput,
        files_per_sec = files_per_sec,
    );
}

fn run_warmup(sources: &SourceFiles, language: &Language, count: usize) {
    let total_mb = sources.total_mb();
    let file_count = sources.len();
    for i in 0..count {
        let start = Instant::now();
        language.parse_all(sources);
        let elapsed = start.elapsed();
        print_iteration("warmup", i + 1, elapsed, total_mb, file_count);
    }
}

fn run_measured(sources: &SourceFiles, language: &Language, count: usize) -> Vec<Duration> {
    let total_mb = sources.total_mb();
    let file_count = sources.len();
    let mut durations = Vec::with_capacity(count);

    for i in 0..count {
        let start = Instant::now();
        language.parse_all(sources);
        let elapsed = start.elapsed();
        print_iteration("iter", i + 1, elapsed, total_mb, file_count);
        durations.push(elapsed);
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

fn print_summary(stats: &BenchStats) {
    let median_secs = stats.median.as_secs_f64();
    println!("\n--- Summary (vlie {} parser) ---", stats.parser_name);
    println!("  Files:      {}", stats.file_count);
    println!("  Total size: {:.2} MB", stats.total_mb);
    println!("  Best:       {:.1} ms", stats.best.as_secs_f64() * 1000.0);
    println!("  Median:     {:.1} ms", median_secs * 1000.0);
    println!(
        "  Throughput: {:.1} MB/s  ({:.0} files/s)",
        stats.total_mb / median_secs,
        stats.file_count as f64 / median_secs
    );
}

pub(crate) fn run(args: ParseArgs) -> Result<()> {
    let language = Language::from_name(&args.lang)?;

    let corpus_dir = args
        .dir
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(language.default_dir()));

    println!("Loading files from: {}", corpus_dir.display());
    let sources = SourceFiles::load(&corpus_dir, language.extensions());
    println!(
        "Loaded {} files ({:.2} MB) into memory.",
        sources.len(),
        sources.total_mb()
    );

    if sources.len() == 0 {
        bail!("no source files found in {}", corpus_dir.display());
    }

    println!(
        "Running {} warmup + {} measured iterations...\n",
        args.warmup, args.iterations
    );

    run_warmup(&sources, &language, args.warmup);
    println!();

    let mut durations = run_measured(&sources, &language, args.iterations);
    let stats = compute_stats(&mut durations, &sources, language.display_name());
    print_summary(&stats);

    Ok(())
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
}
