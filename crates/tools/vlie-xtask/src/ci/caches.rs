// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci retire-caches`: keep the caches of `main` within the
//! repository's quota.
//!
//! A cache key never changes its content, so each new key leaves its old one
//! behind until GitHub evicts something, which may be a cache in use. Each
//! family of keys has a quota here, and a family without one is a mistake that
//! the run reports.

use anyhow::{Context, Result};
use clap::Args;
use serde::Deserialize;

use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;

/// The budget of all caches together, which GitHub sets.
const BUDGET: u64 = 10_000_000_000;

const MAIN: &str = "refs/heads/main";

/// The families of keys that the workflows save on `main`, by prefix, and how
/// many of the newest of each stay. Keys that differ by system, lock file, or
/// crate are current at the same time.
const FAMILIES: &[(&str, usize)] = &[
    // The compiler cache of the debug build holds what the ones before did.
    ("debug-sccache-v1-", 1),
    // The compiler caches of the instrumented builds.
    ("coverage-sccache-v1-unit-", 1),
    ("coverage-sccache-v1-gold-", 1),
    // Each system keeps its own binary. The one of Linux, which every pull
    // request needs, is saved before those that only run at night.
    ("xtask-v1-Linux-ARM64-", 1),
    ("xtask-v1-Linux-X64-", 1),
    ("xtask-v1-Windows-ARM64-", 1),
    ("xtask-v1-Windows-X64-", 1),
    ("xtask-v1-macOS-ARM64-", 1),
    ("xtask-v1-macOS-X64-", 1),
    ("test-env-v1-", 4),
    ("editor-v1-", 8),
    ("npm-v1-", 6),
    // `Swatinem/rust-cache`: a job each of the code checks and the editors.
    ("v0-rust-", 10),
    ("maven-sync-tests-v1-", 1),
    ("bazel-sync-tests-v1-", 1),
    ("bazel-android-disk-cache-v1-", 1),
    ("hikaricp-corpus-v1-", 1),
    ("editor-e2e-maven-v1-", 1),
    // Each target keeps its own corpus. When the minimization of one fails
    // night after night, those of the others must not push its last one out.
    ("fuzz-corpus-v1-archive_reader-", 1),
    ("fuzz-corpus-v1-class_reader-", 1),
    ("fuzz-corpus-v1-extension_manifest-", 1),
    ("fuzz-corpus-v1-full_pipeline-", 1),
    ("fuzz-corpus-v1-java_parser-", 1),
    ("fuzz-corpus-v1-kotlin_library-", 1),
    ("fuzz-corpus-v1-kotlin_parser-", 1),
    ("fuzz-corpus-v1-project_files-", 1),
    ("fuzz-corpus-v1-starlark_source-", 1),
];

#[derive(Args)]
pub(crate) struct RetireCachesArgs {
    /// The commit of the checkout, whose families the run goes by. A checkout
    /// that `main` has left behind deletes nothing.
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
    /// List what a run would delete.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct Cache {
    id: u64,
    key: String,
    #[serde(rename = "ref")]
    reference: String,
    created_at: String,
    size_in_bytes: u64,
}

pub(crate) fn run(args: &RetireCachesArgs) -> Result<()> {
    let github = GitHub::from_env()?;
    let main = github.get("git/ref/heads/main")?;
    if main["object"]["sha"] != args.commit.as_str() {
        println!("`main` has moved past {}.", args.commit);
        return Ok(());
    }
    let caches = github
        .list("actions/caches?per_page=100", Some("actions_caches"))?
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<Vec<Cache>, _>>()
        .context("reading the caches")?;
    let retired = retired(&caches);
    for cache in &retired {
        println!("retiring {} ({} bytes)", cache.key, cache.size_in_bytes);
        if !args.dry_run {
            github.delete(&format!("actions/caches/{}", cache.id))?;
        }
    }
    let freed: u64 = retired.iter().map(|cache| cache.size_in_bytes).sum();
    let used = caches.iter().map(|cache| cache.size_in_bytes).sum::<u64>() - freed;
    actions::summary(&format!(
        "Repository caches: {used} of {BUDGET} bytes, after retiring {} of them.",
        retired.len()
    ))?;
    if used > BUDGET {
        println!("::warning::the repository caches exceed the budget of {BUDGET} bytes");
    }
    Ok(())
}

/// The caches of `main` past the quota of their family, or of no family: no
/// workflow restores those any more.
fn retired(caches: &[Cache]) -> Vec<&Cache> {
    let mut on_main: Vec<&Cache> = caches
        .iter()
        .filter(|cache| cache.reference == MAIN)
        .collect();
    // The API's timestamps sort as text. The newest comes first.
    on_main.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
    let mut kept = vec![0; FAMILIES.len()];
    on_main.retain(|cache| {
        let family = FAMILIES
            .iter()
            .position(|(prefix, _)| cache.key.starts_with(prefix));
        let Some(family) = family else { return true };
        kept[family] += 1;
        kept[family] > FAMILIES[family].1
    });
    on_main
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use regex::Regex;

    use super::*;
    use vlie_xtask_core::workspace::workspace_root;

    fn cache(id: u64, key: &str, reference: &str, day: u32) -> Cache {
        Cache {
            id,
            key: key.to_owned(),
            reference: reference.to_owned(),
            created_at: format!("2026-12-{day:02}T00:00:00Z"),
            size_in_bytes: 1,
        }
    }

    fn ids(caches: &[Cache]) -> Vec<u64> {
        let mut ids: Vec<_> = retired(caches).iter().map(|cache| cache.id).collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn each_family_keeps_its_newest_caches() {
        let caches = [
            cache(1, "debug-sccache-v1-a-1", MAIN, 1),
            cache(2, "debug-sccache-v1-a-2", MAIN, 3),
            cache(3, "debug-sccache-v1-b-3", MAIN, 2),
            cache(4, "test-env-v1-a", MAIN, 1),
            cache(5, "test-env-v1-b", MAIN, 2),
        ];
        assert_eq!(ids(&caches), [1, 3]);
    }

    /// The systems that run at night save their `xtask` after Linux has.
    #[test]
    fn each_system_keeps_its_newest_xtask() {
        let caches = [
            cache(1, "xtask-v1-Linux-X64-a", MAIN, 1),
            cache(2, "xtask-v1-Linux-X64-b", MAIN, 2),
            cache(3, "xtask-v1-Linux-ARM64-b", MAIN, 3),
            cache(4, "xtask-v1-macOS-ARM64-b", MAIN, 3),
            cache(5, "xtask-v1-macOS-X64-b", MAIN, 3),
            cache(6, "xtask-v1-Windows-ARM64-b", MAIN, 3),
            cache(7, "xtask-v1-Windows-X64-b", MAIN, 3),
        ];
        assert_eq!(ids(&caches), [1]);
    }

    #[test]
    fn a_cache_that_no_workflow_restores_is_retired() {
        let caches = [
            cache(1, "node-cache-Linux-x64-npm-1", MAIN, 1),
            cache(2, "npm-v1-1", MAIN, 1),
        ];
        assert_eq!(ids(&caches), [1]);
    }

    /// A workflow's key of no family would be deleted by the next push, and a
    /// family that no workflow saves is left over.
    #[test]
    fn every_key_of_a_workflow_has_a_family() -> Result<()> {
        fn yaml(directory: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
            for entry in fs::read_dir(directory)? {
                let path = entry?.path();
                if path.is_dir() {
                    yaml(&path, found)?;
                } else if path.extension().is_some_and(|extension| extension == "yml") {
                    found.push(path);
                }
            }
            Ok(())
        }
        let root = workspace_root()?;
        let mut files = Vec::new();
        yaml(&root.join(".github/workflows"), &mut files)?;
        yaml(&root.join(".github/actions"), &mut files)?;
        // A key that another step computed was found where it is written.
        let key = Regex::new(r#"(?:key: |restore-keys: |echo "key=)([a-z0-9][^\s]*)"#)?;
        let mut unused: Vec<_> = FAMILIES.iter().map(|(prefix, _)| *prefix).collect();
        for file in files {
            let text = fs::read_to_string(&file)?;
            if text.contains("uses: Swatinem/rust-cache@") {
                unused.retain(|family| *family != "v0-rust-");
            }
            // `rust-cache` puts its own prefix before the keys it gets.
            let blocks = text.split("      - ");
            for block in blocks.filter(|block| !block.contains("uses: Swatinem/rust-cache@")) {
                for found in key.captures_iter(block) {
                    let key = &found[1];
                    let (fixed, _) = key.split_once("$").unwrap_or((key, ""));
                    let mut known = false;
                    unused.retain(|family| {
                        let matches = fixed.starts_with(family) || family.starts_with(fixed);
                        known |= matches;
                        !matches
                    });
                    known |= FAMILIES
                        .iter()
                        .any(|(family, _)| fixed.starts_with(family) || family.starts_with(fixed));
                    assert!(known, "{}: {key}", file.display());
                }
            }
        }
        assert_eq!(unused, [""; 0]);
        Ok(())
    }

    /// The families of the corpora are those of the fuzz workspace.
    #[test]
    fn every_fuzz_target_keeps_its_corpus() -> Result<()> {
        let manifest = fs::read_to_string(workspace_root()?.join("fuzz/Cargo.toml"))?;
        let manifest: toml::Table = toml::from_str(&manifest)?;
        let mut expected: Vec<_> = manifest["bin"]
            .as_array()
            .context("the fuzz targets")?
            .iter()
            .filter_map(|target| target["name"].as_str())
            .map(|target| format!("fuzz-corpus-v1-{target}-"))
            .collect();
        expected.sort();
        let families: Vec<_> = FAMILIES
            .iter()
            .map(|(prefix, _)| *prefix)
            .filter(|prefix| prefix.starts_with("fuzz-corpus-"))
            .collect();
        assert_eq!(families, expected);
        Ok(())
    }

    /// A pull request and the queue own their caches, which GitHub drops with
    /// their branch.
    #[test]
    fn only_caches_of_main_are_retired() {
        let caches = [
            cache(1, "debug-sccache-v1-a-1", "refs/pull/1/merge", 1),
            cache(2, "node-cache-1", "refs/pull/1/merge", 1),
            cache(3, "debug-sccache-v1-a-2", MAIN, 2),
        ];
        assert!(ids(&caches).is_empty());
    }
}
