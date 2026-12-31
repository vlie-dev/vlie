// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The multilingual probe set, the binary that measures it and the stub
//! cache a cold run clears.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};

pub(crate) use vlie_corpus::projects::Language as ProbeLanguage;

/// The corpus catalog owns project language classification.
pub(crate) fn language_for(name: &str) -> Option<ProbeLanguage> {
    vlie_corpus::projects::all()
        .find(|project| project.name == name)
        .map(|project| project.language)
}

/// A probe project and the question it exists to answer.
pub(crate) struct Probe {
    pub name: &'static str,
    pub question: &'static str,
    /// Whether a change is expected to move this project. `false` marks a
    /// falsification probe: a gain there is a reason to distrust the result.
    pub expect_movement: bool,
}

/// The probe set every performance change is measured on. Each project
/// answers a different question; two of them are expected not to move, so a
/// change that improves every project is evidence the measurement is wrong.
pub(crate) const PROBES: &[Probe] = &[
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
pub(crate) struct Selected {
    pub name: String,
    pub language: Option<ProbeLanguage>,
    pub dir: PathBuf,
    pub question: &'static str,
    pub expect_movement: bool,
}

/// The projects a run measures: the probe set, or the one corpus project
/// `only` names. A project not downloaded is skipped with a note, since a
/// partial set is still worth measuring.
pub(crate) fn select(root: &Path, only: Option<&str>) -> Result<Vec<Selected>> {
    select_from(root, only, PROBES.iter())
}

pub(crate) fn select_from<'a>(
    root: &Path,
    only: Option<&str>,
    probes: impl Iterator<Item = &'a Probe>,
) -> Result<Vec<Selected>> {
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
    let present: Vec<Selected> = selected
        .into_iter()
        .filter(|s| {
            let found = s.dir.is_dir();
            if !found {
                eprintln!(
                    "skipping {} — not downloaded ({}). Run `mise run corpus-download`.",
                    s.name,
                    s.dir.display()
                );
            }
            found
        })
        .collect();
    if present.is_empty() {
        bail!("no corpus project to measure; download them with `mise run corpus-download`");
    }
    Ok(present)
}

/// The `release` build of `vlie`, which the nightly gates measure.
pub(crate) fn release_binary(root: &Path) -> Result<PathBuf> {
    let binary = root.join("target/release/vlie");
    binary.canonicalize().with_context(|| {
        format!(
            "no vlie binary at {}; build it with cargo build --release -p vlie -p vlied",
            binary.display()
        )
    })
}

/// The `vlie` binary to measure and its profile: the `dist` build, or
/// `release` with a warning, because `release` builds fast for the
/// development loop and runs 10 to 20% slower, so the two figures aren't
/// interchangeable.
pub(crate) fn benchmark_binary(root: &Path) -> Result<(PathBuf, &'static str)> {
    let dist = root.join("target/dist/vlie");
    if dist.exists() {
        return Ok((dist, "dist"));
    }
    let release = root.join("target/release/vlie");
    if release.exists() {
        eprintln!(
            "warning: measuring the `release` binary — it is built for fast \
             iteration, not for speed.\n         For a quotable figure: cargo build \
             --profile dist -p vlie -p vlied"
        );
        return Ok((release, "release"));
    }
    bail!(
        "no vlie binary found at {} or {}\nbuild one first: cargo build --profile dist -p vlie -p vlied",
        dist.display(),
        release.display()
    )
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

pub(crate) fn workspace_root() -> Result<PathBuf> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .context("locating workspace root from CARGO_MANIFEST_DIR")?
        .to_path_buf())
}

/// The shared stub cache `vlie check` reads and writes.
pub(crate) fn stub_cache_dir() -> PathBuf {
    vlie_stubs::default_cache_dir(None)
}

/// Clear the stub cache, for a cold run. A cold measurement clears it before
/// every run, not once per project, so the minimum of cold runs is never a
/// warm run (REQ-7061).
pub(crate) fn clear_stub_cache() -> Result<()> {
    clear_dir(&stub_cache_dir())
}

fn clear_dir(dir: &Path) -> Result<()> {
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
fn dir_bytes(dir: &Path) -> Result<u64> {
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
pub(crate) fn parse_secs(rest: &str) -> Option<Duration> {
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
pub(crate) fn parse_peak_rss(stderr: &str) -> Option<u64> {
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

/// Bytes as megabytes, or a dash for an absent figure.
pub(crate) fn format_mb(bytes: Option<f64>) -> String {
    match bytes {
        Some(b) if b > 0.0 => format!("{:.0} MB", b / (1024.0 * 1024.0)),
        _ => "-".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_includes_kotlin_and_mixed_probes_with_languages() {
        let root = tempfile::tempdir().unwrap();
        for probe in PROBES {
            std::fs::create_dir_all(
                root.path()
                    .join("tests/.cache/check-corpus")
                    .join(probe.name),
            )
            .unwrap();
        }
        let selected = select(root.path(), None).unwrap();
        assert_eq!(selected.len(), PROBES.len());
        for (project, probe) in selected.iter().zip(PROBES) {
            let catalog = vlie_corpus::projects::all()
                .find(|entry| entry.name == probe.name)
                .unwrap_or_else(|| panic!("{} is missing from the corpus catalog", probe.name));
            assert_eq!(project.name, probe.name);
            assert_eq!(project.language, Some(catalog.language), "{}", probe.name);
        }
        for (name, language) in [
            ("pmd", ProbeLanguage::Mixed),
            ("hamkrest", ProbeLanguage::Kotlin),
            ("disruptor", ProbeLanguage::Java),
        ] {
            let single = select(root.path(), Some(name)).unwrap();
            assert_eq!(single[0].language, Some(language), "{name}");
        }
    }

    #[test]
    fn cache_removal_handles_missing_and_invalid_directories() {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("stubs");
        assert!(clear_dir(&cache).is_ok());
        std::fs::write(&cache, "not a directory").unwrap();
        assert!(clear_dir(&cache).is_err());
        std::fs::remove_file(&cache).unwrap();
        std::fs::create_dir(&cache).unwrap();
        assert!(clear_dir(&cache).is_ok());
        assert!(!cache.exists());
    }

    /// A cache that can't be read isn't an empty one.
    #[test]
    fn a_directory_s_size_is_its_files_and_an_unreadable_one_fails() {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("stubs");
        assert_eq!(dir_bytes(&cache).unwrap(), 0);
        std::fs::create_dir_all(cache.join("nested")).unwrap();
        std::fs::write(cache.join("a"), "12345").unwrap();
        std::fs::write(cache.join("nested/b"), "678").unwrap();
        assert_eq!(dir_bytes(&cache).unwrap(), 8);
        // Windows reports a path through a file as one that doesn't exist.
        #[cfg(unix)]
        assert!(dir_bytes(&cache.join("a/nested")).is_err());
    }

    #[test]
    fn peak_rss_reads_bsd_bytes_and_gnu_kbytes() {
        assert_eq!(
            parse_peak_rss("  104857600  maximum resident set size\n"),
            Some(104_857_600)
        );
        assert_eq!(
            parse_peak_rss("\tMaximum resident set size (kbytes): 2048\n"),
            Some(2048 * 1024)
        );
        assert_eq!(parse_peak_rss("nothing here"), None);
        assert_eq!(
            parse_peak_rss(&format!(
                "\tMaximum resident set size (kbytes): {}\n",
                u64::MAX
            )),
            None
        );
    }

    #[test]
    fn parse_secs_rejects_overflowing_durations() {
        assert_eq!(parse_secs("1.250s"), Some(Duration::from_millis(1250)));
        assert_eq!(parse_secs(&"9".repeat(400)), None);
        assert_eq!(parse_secs("abc"), None);
    }

    #[test]
    fn clear_dir_ignores_missing_and_removes_existing() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("stubs");
        assert!(clear_dir(&cache).is_ok());
        std::fs::create_dir(&cache).unwrap();
        std::fs::write(cache.join("entry"), "data").unwrap();
        assert!(clear_dir(&cache).is_ok());
        assert!(!cache.exists());

        // A regular file is not a directory, so remove_dir_all returns a
        // non-NotFound IO error that must be propagated.
        let file = tmp.path().join("not-a-dir");
        std::fs::write(&file, "data").unwrap();
        let error = clear_dir(&file).unwrap_err();
        assert!(
            format!("{error:#}").contains("clearing stub cache"),
            "{error:#}"
        );
    }

    #[test]
    fn select_fails_on_missing_input_and_allows_partial_default_probe_set() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(select(tmp.path(), None).is_err());
        assert!(select(tmp.path(), Some("disruptor")).is_err());

        let disruptor = tmp.path().join("tests/.cache/check-corpus/disruptor");
        std::fs::create_dir_all(&disruptor).unwrap();
        let partial = select(tmp.path(), None).unwrap();
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].name, "disruptor");
        assert!(select(tmp.path(), Some("hikaricp")).is_err());
    }
}
