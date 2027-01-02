// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The multilingual probe set, the binary that measures it and the stub
//! cache a cold run clears.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};

pub use vlie_bench_harness::record::{
    ProbeLanguage, benchmark_binary, release_binary, workspace_root,
};

/// The corpus catalog owns project language classification.
pub fn language_for(name: &str) -> Option<ProbeLanguage> {
    vlie_real_project_corpus::projects::all()
        .find(|project| project.name == name)
        .map(|project| match project.language {
            vlie_real_project_corpus::projects::Language::Java => ProbeLanguage::Java,
            vlie_real_project_corpus::projects::Language::Kotlin => ProbeLanguage::Kotlin,
            vlie_real_project_corpus::projects::Language::Mixed => ProbeLanguage::Mixed,
        })
}

/// A probe project and the question it exists to answer.
pub struct Probe {
    pub name: &'static str,
    pub question: &'static str,
    /// Whether a change is expected to move this project. `false` marks a
    /// falsification probe: a gain there is a reason to distrust the result.
    pub expect_movement: bool,
}

/// The probe set every performance change is measured on. Each project
/// answers a different question; two of them are expected not to move, so a
/// change that improves every project is evidence the measurement is wrong.
pub const PROBES: &[Probe] = &[
    Probe {
        name: "disruptor",
        question: "overhead floor — so little work a thread pool may not pay for itself",
        expect_movement: false,
    },
    Probe {
        name: "hikaricp",
        question: "classpath-heavy analysis — tiny source, 91-jar classpath",
        expect_movement: false,
    },
    Probe {
        name: "vavr",
        question: "few files, large bodies, heavy generics",
        expect_movement: true,
    },
    Probe {
        name: "jackson-databind",
        question: "the reference — typical enterprise shape, real classpath",
        expect_movement: true,
    },
    Probe {
        name: "pmd",
        question: "the tail — one 78,148-line file; makespan lower bound",
        expect_movement: true,
    },
    Probe {
        name: "hamkrest",
        question: "small Kotlin matcher library — generics and higher-order functions",
        expect_movement: true,
    },
    Probe {
        name: "ktlint",
        question: "large Kotlin codebase — rule implementations and lambda-heavy traversal",
        expect_movement: true,
    },
    Probe {
        name: "retrofit",
        question: "mixed HTTP client — generic call adapters, lambdas and Java/Kotlin interop",
        expect_movement: true,
    },
];

/// A project chosen for a run.
pub struct Selected {
    pub name: String,
    pub language: Option<ProbeLanguage>,
    pub dir: PathBuf,
    pub question: &'static str,
    pub expect_movement: bool,
}

/// The projects a run measures: the probe set, or the one corpus project
/// `only` names. A project not downloaded is skipped with a note, since a
/// partial set is still worth measuring.
pub fn select(root: &Path, only: Option<&str>) -> Result<Vec<Selected>> {
    select_from(root, only, PROBES.iter())
}

pub(crate) fn select_from<'a>(
    root: &Path,
    only: Option<&str>,
    probes: impl Iterator<Item = &'a Probe>,
) -> Result<Vec<Selected>> {
    let (present, skipped) = select_with(root, only, probes, |dir| dir.is_dir());
    for note in skipped {
        writeln!(std::io::stderr(), "{note}").expect("failed printing to stderr");
    }
    if present.is_empty() {
        bail!("no corpus project to measure; download them with `mise run corpus-prepare`");
    }
    Ok(present)
}

/// The projects of [`select`] that `downloaded` says are present, and a note
/// for each one that isn't.
pub fn select_with<'a>(
    root: &Path,
    only: Option<&str>,
    probes: impl Iterator<Item = &'a Probe>,
    downloaded: impl Fn(&Path) -> bool,
) -> (Vec<Selected>, Vec<String>) {
    let corpus = root.join("tests/.cache/check-corpus");
    let selected: Vec<Selected> = match only {
        Some(name) => {
            let probe = PROBES.iter().find(|p| p.name == name);
            vec![Selected {
                name: name.to_string(),
                language: language_for(name),
                dir: corpus.join(name),
                question: probe.map_or("outside the probe set", |p| p.question),
                expect_movement: probe.is_none_or(|p| p.expect_movement),
            }]
        }
        None => probes
            .map(|p| Selected {
                name: p.name.to_string(),
                language: language_for(p.name),
                dir: corpus.join(p.name),
                question: p.question,
                expect_movement: p.expect_movement,
            })
            .collect(),
    };
    let mut skipped = Vec::new();
    let present = selected
        .into_iter()
        .filter(|s| {
            let found = downloaded(&s.dir);
            if !found {
                skipped.push(format!(
                    "skipping {} — not downloaded ({}). Run `mise run corpus-prepare`.",
                    s.name,
                    s.dir.display()
                ));
            }
            found
        })
        .collect();
    (present, skipped)
}

/// The build profile this benchmark binary was compiled with, read from the
/// directory it runs from (`target/<profile>/vlie-bench`). `bench edit` measures
/// the analyzer linked into this binary and the `vlie` binary of the same
/// profile, so one run measures one build.
pub(crate) fn own_profile() -> String {
    std::env::current_exe().map_or_else(|_| "unknown".to_string(), |exe| profile_of(&exe))
}

/// The build profile of the binary at `path`, a `target/<profile>/` path.
pub(crate) fn profile_of(path: &Path) -> String {
    path.parent().and_then(Path::file_name).map_or_else(
        || "unknown".to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The shared stub cache `vlie check` reads and writes.
pub(crate) fn stub_cache_dir() -> PathBuf {
    vlie_library_index::default_cache_dir(None)
}

/// Clear the stub cache, for a cold run. A cold measurement clears it before
/// every run, not once per project, so the minimum of cold runs is never a
/// warm run (REQ-7061).
pub(crate) fn clear_stub_cache() -> Result<()> {
    clear_dir(&stub_cache_dir())
}

pub fn clear_dir(dir: &Path) -> Result<()> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("clearing stub cache {}", dir.display())),
    }
}

/// The stub cache's size on disk, in bytes (REQ-3914).
pub(crate) fn stub_cache_bytes() -> Result<u64> {
    dir_bytes(&stub_cache_dir())
}

/// The size of the files under `dir`, zero when it's absent.
pub fn dir_bytes(dir: &Path) -> Result<u64> {
    let mut bytes = 0;
    for entry in walkdir::WalkDir::new(dir) {
        let measured = entry.and_then(|entry| {
            if entry.file_type().is_file() {
                entry.metadata().map(|meta| meta.len())
            } else {
                Ok(0)
            }
        });
        match measured {
            Ok(size) => bytes += size,
            Err(error)
                if error.depth() == 0
                    && error
                        .io_error()
                        .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound) => {}
            Err(error) => {
                return Err(error).with_context(|| format!("sizing {}", dir.display()));
            }
        }
    }
    Ok(bytes)
}

/// The text after `marker` in `line`.
pub(crate) fn after<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    line.split_once(marker).map(|(_, rest)| rest)
}

/// The leading decimal number of `rest`, as seconds.
pub fn parse_secs(rest: &str) -> Option<Duration> {
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let secs = num.parse::<f64>().ok()?;
    Duration::try_from_secs_f64(secs).ok()
}

/// Peak resident set size, in bytes, from `/usr/bin/time`'s report.
///
/// BSD `time -l` prints "maximum resident set size" in bytes; GNU `time -v`
/// prints "Maximum resident set size (kbytes)". `None` when neither appears,
/// so a platform without either reports no memory figure rather than failing.
pub fn parse_peak_rss(stderr: &str) -> Option<u64> {
    for line in stderr.lines() {
        let lower = line.to_ascii_lowercase();
        if !lower.contains("maximum resident set size") {
            continue;
        }
        let kbytes = lower.contains("kbytes");
        let value = line
            .split_whitespace()
            .find_map(|token| token.trim_end_matches(':').parse::<u64>().ok())?;
        return if kbytes {
            value.checked_mul(1024)
        } else {
            Some(value)
        };
    }
    None
}

pub(crate) use vlie_bench_harness::compare::format_mb;
