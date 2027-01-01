// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One nextest archive for each crate that `cargo xtask test-jobs` tests.
//!
//! The archives are cut from the one build of the whole workspace, so its
//! unified features stay and nothing is compiled again. An archive holds the
//! test binaries of its crate, the crate's own programs, and the programs of
//! other crates that its manifest names under `[package.metadata.vlie]`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Deserialize;

use super::graph::WorkspaceGraph;
use super::jobs::{CrateTests, TestList};

/// Where nextest records in an archive which binaries it holds.
const METADATA: &str = "target/nextest/binaries-metadata.json";

#[derive(Deserialize)]
struct ArchiveMetadata {
    #[serde(rename = "rust-binaries")]
    binaries: BTreeMap<String, serde::de::IgnoredAny>,
}

/// Archives written at the same time. Each compresses on a thread of its own
/// and otherwise reads the build, so this many keep the four cores of a runner
/// busy.
const PARALLEL: usize = 4;

/// Writes `nextest-<crate>.tar.zst` for each of `crates` to `dir`.
pub(super) fn write(
    root: &Path,
    list: &TestList,
    graph: &WorkspaceGraph,
    crates: &[CrateTests],
    dir: &Path,
) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let next = AtomicUsize::new(0);
    let write = || -> Result<BTreeMap<String, BTreeSet<String>>> {
        let mut held = BTreeMap::new();
        while let Some(krate) = crates.get(next.fetch_add(1, Ordering::Relaxed)) {
            held.insert(
                krate.krate.clone(),
                write_one(root, list, graph, &krate.krate, dir)?,
            );
        }
        Ok(held)
    };
    let mut held = BTreeMap::new();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..PARALLEL.min(crates.len()))
            .map(|_| scope.spawn(write))
            .collect();
        for worker in workers {
            let result = worker
                .join()
                .map_err(|_| anyhow!("an archive thread panicked"))?;
            held.extend(result?);
        }
        anyhow::Ok(())
    })?;
    check(list, crates, &held)
}

/// Writes the archive of `krate`, and returns the test binaries it holds.
fn write_one(
    root: &Path,
    list: &TestList,
    graph: &WorkspaceGraph,
    krate: &str,
    dir: &Path,
) -> Result<BTreeSet<String>> {
    let file = dir.join(format!("nextest-{krate}.tar.zst"));
    let mut config = tempfile::NamedTempFile::new().context("creating a nextest config")?;
    config.write_all(include_config(list, graph, krate)?.as_bytes())?;
    let mut tool_config = std::ffi::OsString::from("vlie-xtask:");
    tool_config.push(config.path());
    let status = Command::new("cargo")
        .args(["nextest", "archive", "--locked", "--workspace"])
        .args(["--filterset", &format!("package(={krate})")])
        .arg("--archive-file")
        .arg(&file)
        .arg("--tool-config-file")
        .arg(tool_config)
        .current_dir(root)
        // The jobs go to standard output.
        .stdout(Stdio::null())
        .status()
        .context("running `cargo nextest archive`")?;
    ensure!(status.success(), "archiving the tests of {krate} failed");
    held_binaries(&file)
}

/// The nextest configuration that adds the programs of other crates that
/// `krate`'s tests start.
pub fn include_config(list: &TestList, graph: &WorkspaceGraph, krate: &str) -> Result<String> {
    let mut include = Vec::new();
    for name in graph.test_binaries.get(krate).into_iter().flatten() {
        let path = list
            .program(name)
            .with_context(|| format!("{krate} names {name}, which the build didn't make"))?;
        let entry = toml::Table::from_iter([
            ("path".to_owned(), path.into()),
            ("relative-to".to_owned(), "target".into()),
            ("on-missing".to_owned(), "error".into()),
        ]);
        include.push(toml::Value::Table(entry));
    }
    let archive = toml::Table::from_iter([("include".to_owned(), include.into())]);
    let default = toml::Table::from_iter([("archive".to_owned(), archive.into())]);
    let profile = toml::Table::from_iter([("default".to_owned(), default.into())]);
    let config = toml::Table::from_iter([("profile".to_owned(), profile.into())]);
    toml::to_string(&config).context("writing the nextest configuration")
}

/// The ids of the test binaries in the archive `file`.
fn held_binaries(file: &Path) -> Result<BTreeSet<String>> {
    let output = Command::new("tar")
        .args(["--zstd", "--occurrence=1", "-xOf"])
        .arg(file)
        .arg(METADATA)
        .stderr(Stdio::inherit())
        .output()
        .context("running tar")?;
    if !output.status.success() {
        bail!("{} has no {METADATA}", file.display());
    }
    let metadata: ArchiveMetadata = serde_json::from_slice(&output.stdout)
        .with_context(|| format!("parsing {METADATA} of {}", file.display()))?;
    Ok(metadata.binaries.into_keys().collect())
}

/// Fails unless each archive in `held` holds the test binaries of its crate
/// and no other, so that together they hold each binary of `jobs` once.
pub fn check(
    list: &TestList,
    jobs: &[CrateTests],
    held: &BTreeMap<String, BTreeSet<String>>,
) -> Result<()> {
    let crates: BTreeSet<&str> = jobs.iter().map(|job| job.krate.as_str()).collect();
    let archived: BTreeSet<&str> = held.keys().map(String::as_str).collect();
    ensure!(
        crates == archived && crates.len() == jobs.len(),
        "the jobs are those of {crates:?}, and the archives those of {archived:?}"
    );
    for (krate, held) in held {
        let expected = list.binaries(krate);
        let held: BTreeSet<&str> = held.iter().map(String::as_str).collect();
        ensure!(
            held == expected,
            "the archive of {krate} holds {held:?} instead of {expected:?}"
        );
    }
    Ok(())
}

