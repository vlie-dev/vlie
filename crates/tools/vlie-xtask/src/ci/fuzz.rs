// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci fuzz`: the inputs of the fuzz targets.
//!
//! A target starts from its seeds, which are files of this repository, and from
//! the corpus that the nights before it found. `fuzz.yml` keeps that corpus.

use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
use zip::ZipArchive;

use vlie_xtask_core::workspace::workspace_root;

#[derive(Args)]
pub(crate) struct FuzzArgs {
    #[command(subcommand)]
    command: FuzzCommand,
}

#[derive(Subcommand)]
enum FuzzCommand {
    /// Collect the seeds of a target in `fuzz/target/seeds/<target>`.
    Seeds(SeedsArgs),
    /// Minimize the corpus of a target in `fuzz/corpus/<target>`.
    Cmin(CminArgs),
}

#[derive(Args)]
struct SeedsArgs {
    #[arg(env = "TARGET")]
    target: String,
}

#[derive(Args)]
struct CminArgs {
    #[arg(env = "TARGET")]
    target: String,
    /// The Rust release that builds the target.
    #[arg(long, env = "FUZZ_TOOLCHAIN")]
    toolchain: String,
    /// An option of `cargo fuzz` that selects the features of the target.
    #[arg(long, env = "FEATURES", default_value = "", allow_hyphen_values = true)]
    features: String,
    /// The limit of the process's resident memory, which holds the corpus.
    #[arg(long, env = "RSS_LIMIT_MB", default_value_t = 2048)]
    rss_limit_mb: u32,
}

/// What the names of the entries end in that `kotlin_library` reads, in the
/// order of the byte that selects each.
const LIBRARY_ENTRIES: [&str; 4] = [
    ".kotlin_module",
    ".kotlin_builtins",
    ".knm",
    "structure-metadata.json",
];

pub(crate) fn run(args: &FuzzArgs) -> Result<()> {
    let root = workspace_root()?;
    match &args.command {
        FuzzCommand::Seeds(args) => collect(&root, &args.target),
        FuzzCommand::Cmin(args) => minimize(&root, args),
    }
}

/// Writes each seed to a file named after its number, because seeds from two
/// folders can have the same name.
fn collect(root: &Path, target: &str) -> Result<()> {
    let seeds = seeds(root, target)?;
    ensure!(!seeds.is_empty(), "{target} has no seeds");
    let directory = root.join("fuzz/target/seeds").join(target);
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    for (index, seed) in seeds.iter().enumerate() {
        let path = directory.join(index.to_string());
        fs::write(&path, seed).with_context(|| format!("writing {}", path.display()))?;
    }
    println!("{target}: {} seeds", seeds.len());
    Ok(())
}

fn seeds(root: &Path, target: &str) -> Result<Vec<Vec<u8>>> {
    match target {
        "java_parser" => sources(root, "java", None),
        "kotlin_parser" => {
            let mut seeds = sources(root, "kt", None)?;
            seeds.extend(sources(root, "kts", None)?);
            Ok(seeds)
        }
        // The first byte of an input picks what the rest is read as, here and
        // in the targets below that give one.
        "full_pipeline" => {
            let mut seeds = Vec::new();
            for (selector, extension) in (0..).zip(["java", "kt", "kts"]) {
                seeds.extend(sources(root, extension, Some(selector))?);
            }
            Ok(seeds)
        }
        "class_reader" => {
            let mut seeds = Vec::new();
            for jar in archives(root)? {
                if has_extension(&jar, "jar") {
                    seeds.extend(entries(&jar, ".class", None)?);
                }
            }
            Ok(seeds)
        }
        "kotlin_library" => {
            let mut seeds = Vec::new();
            for archive in archives(root)? {
                for (selector, suffix) in (0..).zip(LIBRARY_ENTRIES) {
                    seeds.extend(entries(&archive, suffix, Some(selector))?);
                }
            }
            Ok(seeds)
        }
        "archive_reader" => archives(root)?.iter().map(|path| read(path)).collect(),
        "starlark_source" => of_extension(&root.join("extensions"), "star", None),
        "project_files" => {
            let mut seeds = Vec::new();
            for (selector, extension) in (0..).zip(["toml", "editorconfig", "json"]) {
                let folder = root.join("fuzz/seeds/project_files");
                seeds.extend(of_extension(&folder, extension, Some(selector))?);
            }
            Ok(seeds)
        }
        "extension_manifest" => files(&root.join("fuzz/seeds/extension_manifest"))?
            .iter()
            .map(|path| read(path))
            .collect(),
        _ => bail!("no seeds are defined for {target}"),
    }
}

/// The gold test sources of one language, each after the byte `selector`.
fn sources(root: &Path, extension: &str, selector: Option<u8>) -> Result<Vec<Vec<u8>>> {
    of_extension(&root.join("tests/diagnostics"), extension, selector)
}

/// The files below `directory` with one extension, each after `selector`.
fn of_extension(directory: &Path, extension: &str, selector: Option<u8>) -> Result<Vec<Vec<u8>>> {
    files(directory)?
        .iter()
        .filter(|path| has_extension(path, extension))
        .map(|path| {
            let mut seed = Vec::from_iter(selector);
            seed.extend(read(path)?);
            Ok(seed)
        })
        .collect()
}

/// The libraries that the tests of the stub reader open.
fn archives(root: &Path) -> Result<Vec<PathBuf>> {
    let mut archives = files(&root.join("tests/crates/vlie-binary-library-tests/tests/fixtures"))?;
    archives.retain(|path| has_extension(path, "jar") || has_extension(path, "klib"));
    Ok(archives)
}

/// The entries of `archive` whose name ends in `suffix`, each after `selector`.
fn entries(archive: &Path, suffix: &str, selector: Option<u8>) -> Result<Vec<Vec<u8>>> {
    let read = || -> Result<Vec<Vec<u8>>> {
        let mut found = Vec::new();
        let mut zip = ZipArchive::new(File::open(archive)?)?;
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index)?;
            if entry.name()?.ends_with(suffix) {
                let mut seed = Vec::from_iter(selector);
                entry.read_to_end(&mut seed)?;
                found.push(seed);
            }
        }
        Ok(found)
    };
    read().with_context(|| format!("reading {}", archive.display()))
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|found| found == extension)
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("reading {}", path.display()))
}

/// Every file below `directory`, in a fixed order.
fn files(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_owned()];
    while let Some(directory) = pending.pop() {
        let entries =
            fs::read_dir(&directory).with_context(|| format!("listing {}", directory.display()))?;
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                pending.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// `cargo fuzz cmin` replaces the corpus only when it succeeds. A failure exits
/// with 0 too, so its message decides.
fn minimize(root: &Path, args: &CminArgs) -> Result<()> {
    let output = Command::new("mise")
        .args(["exec", "cargo:cargo-fuzz", "--"])
        .args(["rustup", "run", &args.toolchain, "cargo", "fuzz", "cmin"])
        .args(Some(&args.features).filter(|features| !features.is_empty()))
        .arg(&args.target)
        .arg(format!("fuzz/corpus/{}", args.target))
        .args(["--", "-timeout=60"])
        .arg(format!("-rss_limit_mb={}", args.rss_limit_mb))
        .arg("-malloc_limit_mb=2048")
        .current_dir(root)
        .output()
        .context("running mise")?;
    io::stdout().write_all(&output.stdout)?;
    io::stderr().write_all(&output.stderr)?;
    ensure!(
        output.status.success(),
        "cargo fuzz cmin failed: {}",
        output.status
    );
    ensure!(
        ![&output.stdout, &output.stderr]
            .into_iter()
            .any(|text| reports_failure(text)),
        "cargo fuzz cmin failed, and the corpus isn't minimized"
    );
    Ok(())
}

fn reports_failure(output: &[u8]) -> bool {
    String::from_utf8_lossy(output)
        .lines()
        .any(|line| line.starts_with("Failed to minimize corpus"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_message_of_cargo_fuzz_is_a_failure() {
        assert!(reports_failure(
            b"MERGE-OUTER: 3 files\nFailed to minimize corpus: exit status: 77\n"
        ));
        assert!(!reports_failure(
            b"MERGE-OUTER: 3 files\nINFO: Failed to minimize corpus is a message\n"
        ));
        assert!(!reports_failure(b""));
    }

    /// A target without seeds would start each night from nothing.
    #[test]
    fn every_target_finds_its_seeds_in_this_repository() {
        let root = workspace_root().unwrap();
        for target in [
            "java_parser",
            "kotlin_parser",
            "class_reader",
            "kotlin_library",
            "archive_reader",
            "starlark_source",
            "project_files",
            "full_pipeline",
            "extension_manifest",
        ] {
            assert!(!seeds(&root, target).unwrap().is_empty(), "{target}");
        }
        assert!(seeds(&root, "unknown").is_err());
    }
}
