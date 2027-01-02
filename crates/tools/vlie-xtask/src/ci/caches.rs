// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci retire-caches`: keep the caches of `main` within the
//! repository's quota.
//!
//! A cache key never changes its content, so each new key leaves its old one
//! behind until GitHub evicts something, which may be a cache in use. Each
//! family of keys has a quota here, and a family without one is a mistake that
//! the run reports.

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::Deserialize;
use std::io::Write as _;

use vlie_xtask_core::actions;
use vlie_xtask_core::github::{GitHub, Transport};

use super::compiler_cache::{Family, LEGACY_COVERAGE, REPOSITORY_LIMIT};

pub const MAIN: &str = "refs/heads/main";

/// The families of keys that the workflows save on `main`, by prefix, and how
/// many of the newest of each stay. Keys that differ by system, lock file, or
/// crate are current at the same time.
pub const FAMILIES: &[(&str, usize)] = &[
    // The compiler cache of the debug build holds what the ones before did.
    (Family::Debug.cache_prefix(), 1),
    // The merged compiler objects of instrumented test subjects.
    (Family::Coverage.cache_prefix(), 1),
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

/// Configuration of one retirement run.
#[derive(Args)]
pub struct RetireCachesArgs {
    /// The commit of the checkout, whose families the run goes by. A checkout
    /// that `main` has left behind deletes nothing.
    #[arg(long, env = "GITHUB_SHA")]
    pub commit: String,
    /// List what a run would delete.
    #[arg(long)]
    pub dry_run: bool,
    /// Keep a margin below the repository's cache quota.
    #[arg(long, env = "VLIE_CACHE_BUDGET_BYTES", default_value_t = REPOSITORY_LIMIT)]
    pub budget: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Cache {
    pub id: u64,
    pub key: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub created_at: String,
    pub size_in_bytes: u64,
}

pub(crate) fn run(args: &RetireCachesArgs) -> Result<()> {
    retire_caches(
        &GitHub::from_env()?,
        args,
        |line| Ok(writeln!(std::io::stdout(), "{line}")?),
        actions::summary,
    )
}

/// Retires obsolete cache keys only while the checkout is current on main.
/// Dry runs report the proposed retirement without deleting anything.
///
/// # Errors
///
/// The API response, deletion, or reporting operation fails.
pub fn retire_caches(
    github: &GitHub<impl Transport>,
    args: &RetireCachesArgs,
    mut log: impl FnMut(&str) -> Result<()>,
    summarize: impl FnOnce(&str) -> Result<()>,
) -> Result<()> {
    let current = || -> Result<bool> {
        Ok(github.get("git/ref/heads/main")?["object"]["sha"] == args.commit.as_str())
    };
    let moved = || format!("`main` has moved past {}.", args.commit);
    if !current()? {
        log(&moved())?;
        return Ok(());
    }
    let caches = github
        .list("actions/caches?per_page=100", Some("actions_caches"))?
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<Vec<Cache>, _>>()
        .context("reading the caches")?;
    let mut used = checked_usage(&caches)?;
    let mut count = 0;
    for cache in retired(&caches) {
        if !args.dry_run && !current()? {
            log(&moved())?;
            break;
        }
        log(&format!(
            "retiring {} ({} bytes)",
            cache.key, cache.size_in_bytes
        ))?;
        if !args.dry_run {
            github.delete(&format!("actions/caches/{}", cache.id))?;
        }
        used -= cache.size_in_bytes;
        count += 1;
    }
    let budget = args.budget;
    summarize(&format!(
        "Repository caches: {used} of {budget} bytes, after retiring {count} of them."
    ))?;
    if used > budget {
        log(&format!(
            "::warning::the repository caches exceed the budget of {budget} bytes"
        ))?;
    }
    Ok(())
}

/// Counts one complete repository listing, rejecting duplicate cache IDs and
/// an unrepresentable usage total before any retirement decision.
pub(crate) fn checked_usage(caches: &[Cache]) -> Result<u64> {
    let mut ids = std::collections::BTreeSet::new();
    let mut used = 0_u64;
    for cache in caches {
        ensure!(ids.insert(cache.id), "duplicate cache ID {}", cache.id);
        used = used
            .checked_add(cache.size_in_bytes)
            .context("cache usage exceeds u64")?;
    }
    Ok(used)
}

/// The caches of `main` past the quota of their family, or of no family: no
/// workflow restores those any more.
pub fn retired(caches: &[Cache]) -> Vec<&Cache> {
    let mut on_main: Vec<&Cache> = caches
        .iter()
        .filter(|cache| cache.reference == MAIN)
        .collect();
    // The API's timestamps sort as text. The newest comes first.
    on_main.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
    let coverage_prefix = Family::Coverage.cache_prefix();
    let has_coverage = on_main
        .iter()
        .any(|cache| cache.key.starts_with(coverage_prefix));
    let mut kept = vec![0; FAMILIES.len()];
    on_main.retain(|cache| {
        let legacy_coverage = cache.key.starts_with(LEGACY_COVERAGE);
        if legacy_coverage && has_coverage {
            return true;
        }
        let family = FAMILIES.iter().position(|(prefix, _)| {
            cache.key.starts_with(prefix) || legacy_coverage && *prefix == coverage_prefix
        });
        let Some(family) = family else { return true };
        kept[family] += 1;
        kept[family] > FAMILIES[family].1
    });
    on_main
}
