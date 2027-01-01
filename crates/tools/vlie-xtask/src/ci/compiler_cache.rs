// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opportunistic exchange of compiler cache entries between jobs and main.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand, ValueEnum};
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;
use sha2::{Digest, Sha256};
use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;
use vlie_xtask_core::workspace::{git, workspace_root};
use zip::ZipArchive;

/// A ceiling for the local working set, further bounded by runner disk.
pub const LOCAL_LIMIT: u64 = 20 * 1024 * 1024 * 1024;
/// The default repository budget, leaving room below the 50 GB quota.
pub const REPOSITORY_LIMIT: u64 = 45_000_000_000;
const OLDEST: SignedDuration = SignedDuration::from_hours(24);
const MAIN: &str = "refs/heads/main";

/// Separate compiler configurations whose cache entries compete for space.
#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum Family {
    Debug,
    Coverage,
}

impl Family {
    /// Prefix shared by jobs and the adopter for a source tree.
    pub fn artifact_prefix(self, tree: &str) -> String {
        let family = match self {
            Self::Debug => "debug",
            Self::Coverage => "coverage",
        };
        format!("compiler-cache-delta-v1-{family}-{tree}-")
    }

    /// The family of immutable default-branch cache keys.
    pub const fn cache_prefix(self) -> &'static str {
        match self {
            Self::Debug => "debug-sccache-v1-",
            Self::Coverage => "coverage-sccache-v2-shared-",
        }
    }
}

#[derive(Args)]
pub struct CompilerCacheArgs {
    #[command(subcommand)]
    command: CacheCommand,
}

#[derive(Subcommand)]
enum CacheCommand {
    /// Find a main cache small enough for this runner.
    Lookup(LookupArgs),
    /// Import already published peer deltas and record the keys present.
    Prepare(PrepareArgs),
    /// Collect keys that appeared during a needed compilation.
    Delta(DeltaArgs),
    /// Consolidate the current main run and matching merge-group deltas.
    Adopt(AdoptArgs),
}

#[derive(Args)]
struct LookupArgs {
    #[arg(long)]
    family: Family,
    #[arg(long)]
    toolchain: String,
    #[arg(long)]
    limit: u64,
}

#[derive(Args)]
struct PrepareArgs {
    #[arg(long)]
    family: Family,
    #[arg(long)]
    cache: PathBuf,
    #[arg(long)]
    baseline: PathBuf,
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
    #[arg(long, default_value_t = LOCAL_LIMIT)]
    limit: u64,
}

#[derive(Args)]
struct DeltaArgs {
    #[arg(long)]
    family: Family,
    #[arg(long)]
    cache: PathBuf,
    #[arg(long)]
    baseline: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    subject: String,
    #[arg(long, env = "GITHUB_RUN_ATTEMPT")]
    attempt: u64,
    #[arg(long, default_value_t = LOCAL_LIMIT)]
    limit: u64,
}

#[derive(Args)]
struct AdoptArgs {
    #[arg(long)]
    family: Family,
    #[arg(long)]
    cache: PathBuf,
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
    #[arg(long, env = "GITHUB_REPOSITORY_ID")]
    repository: u64,
    #[arg(long, env = "GITHUB_EVENT_NAME")]
    event: String,
    #[arg(long, env = "GITHUB_REF")]
    reference: String,
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
    #[arg(long, default_value_t = REPOSITORY_LIMIT)]
    budget: u64,
    #[arg(long)]
    family_limit: Option<u64>,
    #[arg(long, default_value_t = LOCAL_LIMIT)]
    delta_limit: u64,
    #[arg(long)]
    restored_key: Option<String>,
}

pub(crate) fn run(args: &CompilerCacheArgs) -> Result<()> {
    match &args.command {
        CacheCommand::Lookup(args) => lookup(args),
        CacheCommand::Prepare(args) => prepare(args),
        CacheCommand::Delta(args) => delta(args),
        CacheCommand::Adopt(args) => adopt(args),
    }
}

/// A sccache key is stored under the first two hexadecimal digits, one
/// directory for each. Ignore tags, statistics, and incidental files.
fn entry_key(name: &str) -> Option<&str> {
    let mut parts = name.split('/');
    let (a, b, key) = (parts.next()?, parts.next()?, parts.next()?);
    (parts.next().is_none()
        && key.len() == 64
        && key
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && a == &key[..1]
        && b == &key[1..2])
        .then_some(key)
}

fn entry_path(cache: &Path, key: &str) -> PathBuf {
    cache.join(&key[..1]).join(&key[1..2]).join(key)
}

struct Entry {
    bytes: u64,
    modified: SystemTime,
}

fn hex_directory(entry: &fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_dir())
        && entry.file_name().to_str().is_some_and(|name| {
            name.len() == 1
                && name
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
}

fn entries(cache: &Path) -> Result<BTreeMap<String, Entry>> {
    let mut found = BTreeMap::new();
    if !cache.exists() {
        return Ok(found);
    }
    for first in fs::read_dir(cache)? {
        let first = first?;
        if !hex_directory(&first) {
            continue;
        }
        for second in fs::read_dir(first.path())? {
            let second = second?;
            if !hex_directory(&second) {
                continue;
            }
            for file in fs::read_dir(second.path())? {
                let file = file?;
                if !file.file_type()?.is_file() {
                    continue;
                }
                let relative = format!(
                    "{}/{}/{}",
                    first.file_name().to_string_lossy(),
                    second.file_name().to_string_lossy(),
                    file.file_name().to_string_lossy()
                );
                let Some(key) = entry_key(&relative) else {
                    continue;
                };
                let metadata = file.metadata()?;
                if metadata.len() > 0 {
                    found.insert(
                        key.to_owned(),
                        Entry {
                            bytes: metadata.len(),
                            modified: metadata.modified().unwrap_or(UNIX_EPOCH),
                        },
                    );
                }
            }
        }
    }
    Ok(found)
}

/// The content-addressed entries and their sizes present after restoration.
pub fn inventory(cache: &Path) -> Result<BTreeMap<String, u64>> {
    Ok(entries(cache)?
        .into_iter()
        .map(|(key, entry)| (key, entry.bytes))
        .collect())
}

fn newest(entries: &BTreeMap<String, Entry>) -> Vec<(&str, &Entry)> {
    let mut ordered: Vec<_> = entries
        .iter()
        .map(|(key, entry)| (key.as_str(), entry))
        .collect();
    ordered.sort_by(|(a, x), (b, y)| y.modified.cmp(&x.modified).then(a.cmp(b)));
    ordered
}

/// Remove older cache entries past the size limit. Only sccache keys are
/// candidates, and equal keys can never occupy space twice.
pub fn trim(cache: &Path, limit: u64) -> Result<usize> {
    let found = entries(cache)?;
    let mut kept = 0;
    let mut removed = 0;
    for (key, entry) in newest(&found) {
        if entry.bytes <= limit - kept {
            kept += entry.bytes;
        } else {
            fs::remove_file(entry_path(cache, key))?;
            removed += 1;
        }
    }
    Ok(removed)
}

fn cache_directory(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => ensure!(
            metadata.is_dir(),
            "{} is not a cache directory",
            path.display()
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::create_dir(path)?,
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn destination(cache: &Path, key: &str) -> Result<PathBuf> {
    cache_directory(cache)?;
    let first = cache.join(&key[..1]);
    cache_directory(&first)?;
    cache_directory(&first.join(&key[1..2]))?;
    Ok(entry_path(cache, key))
}

/// Copy only new compiler keys into a fresh artifact directory.
pub fn collect_delta(
    cache: &Path,
    before: &BTreeMap<String, u64>,
    out: &Path,
    limit: u64,
) -> Result<BTreeMap<String, u64>> {
    let found = entries(cache)?;
    let mut bytes = 0;
    let mut copied = BTreeMap::new();
    for (key, entry) in newest(&found) {
        if before.contains_key(key) || entry.bytes > limit - bytes {
            continue;
        }
        let source = entry_path(cache, key);
        let target = destination(out, key)?;
        if fs::hard_link(&source, &target).is_err() {
            fs::copy(&source, &target)?;
        }
        bytes += entry.bytes;
        copied.insert(key.to_owned(), entry.bytes);
    }
    Ok(copied)
}

struct ArchivedEntry {
    index: usize,
    key: String,
    bytes: u64,
    modified: Option<zip::DateTime>,
}

/// Merge regular content-addressed entries, prioritizing those from recent
/// deltas. Count distinct keys before the retention limit, including ones
/// that do not fit. Do not write a key that is already retained.
pub fn merge_archive(
    cache: &Path,
    archive: &Path,
    limit: u64,
    delta_limit: u64,
    observed: &mut BTreeMap<String, u64>,
) -> Result<()> {
    let mut archive = ZipArchive::new(File::open(archive)?)?;
    let mut keys = BTreeSet::new();
    let mut total = 0_u64;
    let mut incoming = Vec::new();
    // Validate the entire directory before evicting any retained objects.
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        if file.is_dir() {
            continue;
        }
        let name = file.name()?;
        let key = entry_key(&name)
            .context("invalid compiler cache entry path")?
            .to_owned();
        ensure!(keys.insert(key.clone()), "duplicate compiler cache key");
        ensure!(
            file.unix_mode()
                .is_none_or(|mode| matches!(mode & 0o170000, 0 | 0o100000)),
            "compiler cache entry is not a regular file"
        );
        let bytes = file.size();
        ensure!(
            bytes > 0 && bytes <= delta_limit - total,
            "compiler cache delta exceeds its size limit"
        );
        total += bytes;
        incoming.push(ArchivedEntry {
            index,
            key,
            bytes,
            modified: file.last_modified(),
        });
    }

    incoming.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.key.cmp(&b.key)));
    let mut kept = 0;
    let mut retained = BTreeSet::new();
    let mut selected = Vec::new();
    let existing = entries(cache)?;
    for item in incoming {
        observed.entry(item.key.clone()).or_insert(item.bytes);
        let bytes = existing
            .get(&item.key)
            .map_or(item.bytes, |entry| entry.bytes);
        if bytes <= limit - kept {
            kept += bytes;
            retained.insert(item.key.clone());
            if !existing.contains_key(&item.key) {
                selected.push(item);
            }
        }
    }
    for (key, entry) in newest(&existing) {
        if retained.contains(key) {
            continue;
        }
        if entry.bytes <= limit - kept {
            kept += entry.bytes;
        } else {
            fs::remove_file(entry_path(cache, key))?;
        }
    }
    for item in selected {
        let target = destination(cache, &item.key)?;
        let directory = target
            .parent()
            .context("missing compiler cache directory")?;
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        let mut file = archive.by_index(item.index)?;
        ensure!(
            io::copy(&mut file, &mut temporary)? == item.bytes,
            "incomplete compiler cache entry"
        );
        temporary.persist_noclobber(&target)?;
    }
    Ok(())
}

/// A completed delta described by the artifact API.
pub struct Artifact {
    pub id: u64,
    pub name: String,
    pub created: String,
    pub bytes: u64,
}

/// List only the named family and tree's complete, nonexpired peer deltas.
pub fn deltas(artifacts: &[Value], prefix: &str, time: Timestamp) -> Vec<Artifact> {
    let mut found: Vec<_> = artifacts
        .iter()
        .filter_map(|artifact| {
            let name = artifact["name"].as_str()?;
            if !name.starts_with(prefix)
                || !crate::ci::exact_build::is_fresh(artifact, time, OLDEST)
            {
                return None;
            }
            Some(Artifact {
                id: artifact["id"].as_u64()?,
                name: name.to_owned(),
                created: artifact["created_at"].as_str()?.to_owned(),
                bytes: artifact["size_in_bytes"].as_u64()?,
            })
        })
        .collect();
    found.sort_by(|a, b| a.created.cmp(&b.created).then(a.id.cmp(&b.id)));
    found
}

fn artifacts(github: &GitHub, run: u64, prefix: &str) -> Result<Vec<Artifact>> {
    let endpoint = format!("actions/runs/{run}/artifacts?per_page=100");
    let values = github.list(&endpoint, Some("artifacts"))?;
    Ok(deltas(&values, prefix, Timestamp::now()))
}

/// A peer job takes a few recent deltas once, within its download budget.
pub fn peer_deltas(mut artifacts: Vec<Artifact>, budget: u64) -> Vec<Artifact> {
    artifacts.sort_by(|a, b| b.created.cmp(&a.created).then(b.id.cmp(&a.id)));
    let mut remaining = budget;
    artifacts
        .into_iter()
        .filter(|artifact| {
            if artifact.bytes > remaining {
                return false;
            }
            remaining -= artifact.bytes;
            true
        })
        .take(3)
        .collect()
}

fn recent_artifacts(github: &GitHub, run: u64, prefix: &str) -> Result<Vec<Artifact>> {
    let endpoint = format!("actions/runs/{run}/artifacts?per_page=100");
    let values = github.get(&endpoint)?;
    let items = values["artifacts"]
        .as_array()
        .context("missing run artifacts")?;
    Ok(deltas(items, prefix, Timestamp::now()))
}

struct Retention<'a> {
    cache: &'a Path,
    limit: u64,
    delta_limit: u64,
    observed: BTreeMap<String, u64>,
}

impl Retention<'_> {
    fn download(&mut self, github: &GitHub, artifact: &Artifact) -> Result<()> {
        ensure!(
            artifact.bytes <= self.delta_limit.saturating_add(self.delta_limit / 20),
            "compiler cache download is too large"
        );
        let archive = tempfile::NamedTempFile::new()?;
        let endpoint = format!(
            "repos/{}/actions/artifacts/{}/zip",
            github.repository(),
            artifact.id
        );
        let status = Command::new("gh")
            .args(["api", "--method", "GET", &endpoint])
            .stdout(Stdio::from(archive.reopen()?))
            .status()
            .context("downloading compiler cache delta")?;
        ensure!(
            status.success(),
            "GitHub refused compiler cache artifact {}",
            artifact.name
        );
        merge_archive(
            self.cache,
            archive.path(),
            self.limit,
            self.delta_limit,
            &mut self.observed,
        )
    }

    fn import(&mut self, github: &GitHub, mut artifacts: Vec<Artifact>) {
        artifacts.sort_by(|a, b| a.created.cmp(&b.created).then(a.id.cmp(&b.id)));
        for artifact in artifacts {
            if let Err(error) = self.download(github, &artifact) {
                warning(&error);
            }
        }
    }
}

fn warning(error: &anyhow::Error) {
    // Cache availability has no bearing on the compilation.
    let _ = writeln!(io::stdout(), "::warning::compiler cache: {error:#}");
}

fn checkout() -> Result<(String, String)> {
    let output = String::from_utf8(git(
        &workspace_root()?,
        ["rev-parse", "HEAD", "HEAD^{tree}"],
    )?)?;
    let mut lines = output.lines().map(str::to_owned);
    let commit = lines.next().context("missing checkout commit")?;
    let tree = lines.next().context("missing checkout tree")?;
    Ok((commit, tree))
}

fn prepare(args: &PrepareArgs) -> Result<()> {
    fs::create_dir_all(&args.cache)?;
    let (_, tree) = checkout()?;
    let prefix = args.family.artifact_prefix(&tree);
    let mut retained = Retention {
        cache: &args.cache,
        limit: args.limit,
        delta_limit: args.limit,
        observed: inventory(&args.cache)?,
    };
    let imported = (|| {
        let github = GitHub::from_env()?;
        let peers = recent_artifacts(&github, args.run, &prefix)?;
        retained.import(&github, peer_deltas(peers, args.limit / 2));
        Ok(())
    })();
    if let Err(error) = imported {
        warning(&error);
    }
    trim(&args.cache, args.limit)?;
    // The peers' keys are included in this inventory, so the build will
    // not publish them a second time.
    fs::write(&args.baseline, serde_json::to_vec(&retained.observed)?)?;
    Ok(())
}

fn target() -> String {
    if let Ok(target) = std::env::var("CARGO_BUILD_TARGET") {
        return target;
    }
    Command::new("rustc")
        .arg("-vV")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|version| {
            version
                .lines()
                .find_map(|line| line.strip_prefix("host: ").map(str::to_owned))
        })
        .unwrap_or_else(|| std::env::var("RUNNER_ARCH").unwrap_or_default())
}

fn delta(args: &DeltaArgs) -> Result<()> {
    let before: BTreeMap<String, u64> = serde_json::from_slice(&fs::read(&args.baseline)?)?;
    let added = collect_delta(&args.cache, &before, &args.out, args.limit)?;
    if !added.is_empty() {
        let (_, tree) = checkout()?;
        let digest = format!("{:x}", Sha256::digest(args.subject.as_bytes()));
        let name = format!(
            "{}{}-{}",
            args.family.artifact_prefix(&tree),
            args.attempt,
            &digest[..16]
        );
        actions::output("name", &name)?;
    }
    let working = inventory(&args.cache)?;
    let configuration = match args.family {
        Family::Debug => "debug, -D warnings",
        Family::Coverage => "debug, llvm-cov instrument-coverage, coverage cfg, remap-path-prefix",
    };
    actions::summary(&format!(
        "Compiler cache {:?}, {} (target {}, {}): {} new entries, {} new bytes; {} cached entries, {} cached bytes.",
        args.family,
        args.subject,
        target(),
        configuration,
        added.len(),
        added.values().sum::<u64>(),
        working.len(),
        working.values().sum::<u64>(),
    ))?;
    actions::output("entries", &added.len().to_string())
}

/// Authorize only merge-queue work of this repository for the exact commit
/// that landed. An identical tree in another commit is not sufficient.
pub fn trusted_group(run: &Value, repository: u64, commit: &str) -> bool {
    run["event"] == "merge_group"
        && run["head_repository"]["id"].as_u64() == Some(repository)
        && run["head_sha"] == commit
}

fn matching_groups(
    github: &GitHub,
    args: &AdoptArgs,
    commit: &str,
    prefix: &str,
) -> Result<Vec<Artifact>> {
    let endpoint =
        format!("actions/workflows/ci.yml/runs?event=merge_group&head_sha={commit}&per_page=100");
    for run in github.list(&endpoint, Some("workflow_runs"))? {
        if trusted_group(&run, args.repository, commit)
            && let Some(id) = run["id"].as_u64()
        {
            let found = artifacts(github, id, prefix)?;
            if !found.is_empty() {
                return Ok(found);
            }
        }
    }
    Ok(Vec::new())
}

fn is_main(github: &GitHub, args: &AdoptArgs, commit: &str) -> Result<bool> {
    Ok(args.event == "workflow_run"
        && args.reference == MAIN
        && args.commit == commit
        && github.get("git/ref/heads/main")?["object"]["sha"] == commit)
}

/// Divide the space left by all other caches between the two compiler
/// families. A configured limit is a ceiling, not a reservation.
pub fn family_capacity(budget: u64, used: u64, compiler_bytes: u64, ceiling: Option<u64>) -> u64 {
    let other = used.saturating_sub(compiler_bytes);
    let room = budget.saturating_sub(other) / 2;
    ceiling.map_or(room, |ceiling| ceiling.min(room))
}

/// Older instrumented cache prefix, superseded by shared coverage.
pub const LEGACY_COVERAGE: &str = "coverage-sccache-v1-unit-";

/// Whether a cache key belongs to a compiler family, including its legacy key.
pub fn belongs_to_family(key: &str, family: Family) -> bool {
    key.starts_with(family.cache_prefix())
        || (family == Family::Coverage && key.starts_with(LEGACY_COVERAGE))
}

fn compiler_family(key: &str) -> bool {
    [Family::Debug, Family::Coverage]
        .iter()
        .any(|&family| belongs_to_family(key, family))
}

/// Select the newest compatible main cache that fits the runner's bound.
/// The older coverage prefix was used before sharing its instrumented build.
pub fn restore_key<'a>(
    caches: &'a [crate::ci::caches::Cache],
    family: Family,
    toolchain: &str,
    limit: u64,
) -> Option<&'a str> {
    let matching = |prefix| {
        let prefix = format!("{prefix}{toolchain}-");
        caches
            .iter()
            .filter(|cache| {
                cache.reference == MAIN
                    && cache.key.starts_with(&prefix)
                    && cache.size_in_bytes <= limit
            })
            .max_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)))
            .map(|cache| cache.key.as_str())
    };
    matching(family.cache_prefix()).or_else(|| {
        (family == Family::Coverage)
            .then(|| matching(LEGACY_COVERAGE))
            .flatten()
    })
}

fn lookup(args: &LookupArgs) -> Result<()> {
    let github = GitHub::from_env()?;
    let caches = github
        .list(
            "actions/caches?ref=refs%2Fheads%2Fmain&per_page=100",
            Some("actions_caches"),
        )?
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<Vec<crate::ci::caches::Cache>, _>>()?;
    if let Some(key) = restore_key(&caches, args.family, &args.toolchain, args.limit) {
        actions::output("key", key)?;
    }
    Ok(())
}

struct Quota {
    used: u64,
    main: Vec<crate::ci::caches::Cache>,
}

impl Quota {
    fn read(github: &GitHub) -> Result<Self> {
        // The aggregate usage endpoint may lag a recently saved cache. Count
        // all entries, including pull-request caches, from the same listing.
        let all = github
            .list("actions/caches?per_page=100", Some("actions_caches"))?
            .into_iter()
            .map(serde_json::from_value)
            .collect::<Result<Vec<crate::ci::caches::Cache>, _>>()?;
        let used = all.iter().map(|cache| cache.size_in_bytes).sum();
        let main = all
            .into_iter()
            .filter(|cache| cache.reference == MAIN)
            .collect();
        Ok(Self { used, main })
    }

    fn capacity(&self, args: &AdoptArgs) -> u64 {
        let compiler_bytes = self
            .main
            .iter()
            .filter(|cache| cache.reference == MAIN && compiler_family(&cache.key))
            .map(|cache| cache.size_in_bytes)
            .sum();
        family_capacity(args.budget, self.used, compiler_bytes, args.family_limit)
    }
}

/// Which obsolete caches a replacement may retire before it saves. Return
/// none if it still would not fit without evicting an unrelated cache.
pub fn replacement_keys(
    caches: &[crate::ci::caches::Cache],
    mut used: u64,
    family: Family,
    budget: u64,
    incoming: u64,
) -> Option<Vec<u64>> {
    if used.saturating_add(incoming) <= budget {
        return Some(Vec::new());
    }
    let mut candidates: Vec<_> = caches
        .iter()
        .filter(|cache| cache.reference == MAIN && belongs_to_family(&cache.key, family))
        .collect();
    candidates.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
    let mut retired = Vec::new();
    for cache in candidates {
        used = used.saturating_sub(cache.size_in_bytes);
        retired.push(cache.id);
        if used.saturating_add(incoming) <= budget {
            return Some(retired);
        }
    }
    None
}

fn adopt(args: &AdoptArgs) -> Result<()> {
    let github = GitHub::from_env()?;
    let (commit, tree) = checkout()?;
    if !is_main(&github, args, &commit)? {
        return Ok(());
    }
    // The maintenance run has write access. Only the completed CI run of
    // this repository's main push may supply its own compiler objects.
    let source = github.get(&format!("actions/runs/{}", args.run))?;
    if source["event"] != "push"
        || source["head_branch"] != "main"
        || source["head_repository"]["id"].as_u64() != Some(args.repository)
        || source["head_sha"] != commit
        || source["path"] != ".github/workflows/ci.yml"
        || source["status"] != "completed"
        || source["conclusion"] == "cancelled"
    {
        return Ok(());
    }
    fs::create_dir_all(&args.cache)?;
    let before = inventory(&args.cache)?;
    let prefix = args.family.artifact_prefix(&tree);
    let quota = Quota::read(&github)?;
    // Archive overhead is modest, but leave one MB plus 2 KiB per object
    // when deciding whether a new immutable cache fits the GitHub quota.
    let capacity = quota.capacity(args);
    let mut retained = Retention {
        cache: &args.cache,
        limit: capacity.saturating_sub(1024 * 1024),
        delta_limit: args.delta_limit,
        observed: before.clone(),
    };
    let mut available = artifacts(&github, args.run, &prefix).unwrap_or_else(|error| {
        warning(&error);
        Vec::new()
    });
    match matching_groups(&github, args, &commit, &prefix) {
        Ok(groups) => available.extend(groups),
        Err(error) => warning(&error),
    }
    retained.import(&github, available);
    trim(&args.cache, retained.limit)?;
    let after = inventory(&args.cache)?;
    let retained_bytes = after.values().sum::<u64>();
    actions::summary(&format!(
        "Compiler cache {:?}: {} distinct observed entries, {} distinct observed bytes; {} retained entries, {} retained bytes (family capacity {}).",
        args.family,
        retained.observed.len(),
        retained.observed.values().sum::<u64>(),
        after.len(),
        retained_bytes,
        capacity,
    ))?;
    if after.is_empty() || before == after || !is_main(&github, args, &commit)? {
        return Ok(());
    }
    let incoming = retained_bytes
        .saturating_add(1024 * 1024)
        .saturating_add((after.len() as u64).saturating_mul(2048));
    let quota = Quota::read(&github)?;
    let Some(retired) =
        replacement_keys(&quota.main, quota.used, args.family, args.budget, incoming)
    else {
        warning(&anyhow::anyhow!(
            "the replacement would evict unrelated repository caches"
        ));
        return Ok(());
    };
    if !retired.is_empty()
        && !quota.main.iter().any(|cache| {
            cache.reference == MAIN
                && belongs_to_family(&cache.key, args.family)
                && args.restored_key.as_deref() == Some(cache.key.as_str())
        })
    {
        return Ok(());
    }
    for id in retired {
        if !is_main(&github, args, &commit)? {
            return Ok(());
        }
        github.delete(&format!("actions/caches/{id}"))?;
    }
    if is_main(&github, args, &commit)? {
        actions::output("changed", "true")?;
    }
    Ok(())
}
