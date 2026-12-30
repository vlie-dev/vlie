// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One nextest archive for each crate job of `cargo xtask test-jobs`.
//!
//! The archives are cut from the one build of the whole workspace, so its
//! unified features stay and nothing is compiled again. An archive holds the
//! test binaries of its crate, the crate's own programs, and the programs of
//! other crates that its manifest names under `[package.metadata.vlie]`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use super::WorkspaceGraph;
use super::jobs::{CrateJob, TestList};

/// Where nextest records in an archive which binaries it holds.
const METADATA: &str = "target/nextest/binaries-metadata.json";

#[derive(Deserialize)]
struct ArchiveMetadata {
    #[serde(rename = "rust-binaries")]
    binaries: BTreeMap<String, serde::de::IgnoredAny>,
}

/// Writes `nextest-<crate>.tar.zst` for each of `jobs` to `dir`.
pub(super) fn write(
    root: &Path,
    list: &TestList,
    graph: &WorkspaceGraph,
    jobs: &[CrateJob],
    dir: &Path,
) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut held = BTreeMap::new();
    for job in jobs {
        let file = dir.join(format!("nextest-{}.tar.zst", job.krate));
        let mut config = tempfile::NamedTempFile::new().context("creating a nextest config")?;
        config.write_all(include_config(list, graph, &job.krate)?.as_bytes())?;
        let mut tool_config = std::ffi::OsString::from("vlie-xtask:");
        tool_config.push(config.path());
        let status = Command::new("cargo")
            .args(["nextest", "archive", "--locked", "--workspace"])
            .args(["--filterset", &format!("package(={})", job.krate)])
            .arg("--archive-file")
            .arg(&file)
            .arg("--tool-config-file")
            .arg(tool_config)
            .current_dir(root)
            // The jobs go to standard output.
            .stdout(Stdio::null())
            .status()
            .context("running `cargo nextest archive`")?;
        ensure!(
            status.success(),
            "archiving the tests of {} failed",
            job.krate
        );
        held.insert(job.krate.clone(), held_binaries(&file)?);
    }
    check(list, jobs, &held)
}

/// The nextest configuration that adds the programs of other crates that
/// `krate`'s tests start.
fn include_config(list: &TestList, graph: &WorkspaceGraph, krate: &str) -> Result<String> {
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
fn held_binaries(file: &PathBuf) -> Result<BTreeSet<String>> {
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
fn check(
    list: &TestList,
    jobs: &[CrateJob],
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

#[cfg(test)]
mod tests {
    use super::super::jobs::crate_jobs;
    use super::super::jobs::tests::{listing, workspace};
    use super::*;

    /// What `nextest` puts in each archive for `package(=<crate>)`.
    fn filtered(list: &TestList, jobs: &[CrateJob]) -> BTreeMap<String, BTreeSet<String>> {
        jobs.iter()
            .map(|job| {
                let held = list.binaries(&job.krate).into_iter().map(str::to_owned);
                (job.krate.clone(), held.collect())
            })
            .collect()
    }

    #[test]
    fn the_archives_of_a_full_run_hold_every_test_binary_once() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let jobs = crate_jobs(&list, &graph, None);
        let held = filtered(&list, &jobs);
        check(&list, &jobs, &held).expect("complete archives");
        let mut all: Vec<_> = held.values().flatten().map(String::as_str).collect();
        all.sort_unstable();
        let expected: Vec<_> = list.suites().collect();
        assert_eq!(all, expected);
    }

    #[test]
    fn only_a_crate_with_a_job_has_an_archive() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let selected = BTreeSet::from(["vlie-cfg".to_owned(), "vlie-config".to_owned()]);
        let jobs = crate_jobs(&list, &graph, Some(&selected));
        let mut held = filtered(&list, &jobs);
        assert_eq!(held.keys().collect::<Vec<_>>(), ["vlie-cfg", "vlie-config"]);
        check(&list, &jobs, &held).expect("complete archives");
        held.insert(
            "vlie-ipc".to_owned(),
            BTreeSet::from(["vlie-ipc".to_owned()]),
        );
        assert!(check(&list, &jobs, &held).is_err());
    }

    #[test]
    fn a_missing_or_repeated_binary_fails() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let jobs = crate_jobs(&list, &graph, None);
        let whole = filtered(&list, &jobs);
        let mut missing = whole.clone();
        missing.get_mut("vlie-cfg").expect("an archive").pop_first();
        assert!(check(&list, &jobs, &missing).is_err());
        let mut repeated = whole.clone();
        let other = repeated["vlie-config"].first().expect("a binary").clone();
        repeated
            .get_mut("vlie-cfg")
            .expect("an archive")
            .insert(other);
        assert!(check(&list, &jobs, &repeated).is_err());
        let mut absent = whole;
        absent.remove("vlie-cfg");
        assert!(check(&list, &jobs, &absent).is_err());
    }

    /// The client starts the engine beside it, and the oracle starts both.
    #[test]
    fn an_archive_adds_the_programs_its_tests_start() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let paths = |krate: &str| -> Vec<String> {
            let config = include_config(&list, &graph, krate).expect("a configuration");
            let config: toml::Table = toml::from_str(&config).expect("valid TOML");
            let include = config["profile"]["default"]["archive"]["include"].as_array();
            let entries = include.expect("the included paths").iter();
            entries
                .map(|entry| {
                    assert_eq!(entry["relative-to"].as_str(), Some("target"));
                    assert_eq!(entry["on-missing"].as_str(), Some("error"));
                    entry["path"].as_str().expect("a path").to_owned()
                })
                .collect()
        };
        assert_eq!(paths("vlie"), ["debug/vlied"]);
        assert_eq!(paths("vlie-oracle"), ["debug/vlie", "debug/vlied"]);
        assert!(paths("vlie-config").is_empty());

        let empty = serde_json::from_str(r#"{"rust-suites": {}}"#).expect("a test list");
        assert!(include_config(&empty, &graph, "vlie").is_err());
    }
}
