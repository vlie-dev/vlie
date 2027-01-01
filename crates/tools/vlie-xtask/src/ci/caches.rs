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
use std::io::Write as _;

use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;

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

#[derive(Args)]
pub(crate) struct RetireCachesArgs {
    /// The commit of the checkout, whose families the run goes by. A checkout
    /// that `main` has left behind deletes nothing.
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
    /// List what a run would delete.
    #[arg(long)]
    dry_run: bool,
    /// Keep a margin below the repository's cache quota.
    #[arg(long, env = "VLIE_CACHE_BUDGET_BYTES", default_value_t = REPOSITORY_LIMIT)]
    budget: u64,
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
    let github = GitHub::from_env()?;
    let main = github.get("git/ref/heads/main")?;
    if main["object"]["sha"] != args.commit.as_str() {
        writeln!(std::io::stdout(), "`main` has moved past {}.", args.commit)
            .expect("writing task output");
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
        writeln!(
            std::io::stdout(),
            "retiring {} ({} bytes)",
            cache.key,
            cache.size_in_bytes
        )
        .expect("writing task output");
        if !args.dry_run {
            github.delete(&format!("actions/caches/{}", cache.id))?;
        }
    }
    let freed: u64 = retired.iter().map(|cache| cache.size_in_bytes).sum();
    let used = caches.iter().map(|cache| cache.size_in_bytes).sum::<u64>() - freed;
    let budget = args.budget;
    actions::summary(&format!(
        "Repository caches: {used} of {budget} bytes, after retiring {} of them.",
        retired.len()
    ))?;
    if used > budget {
        writeln!(
            std::io::stdout(),
            "::warning::the repository caches exceed the budget of {budget} bytes"
        )
        .expect("writing task output");
    }
    Ok(())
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
