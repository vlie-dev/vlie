// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks each [`UpstreamSource`]'s pinned commit out of its repository and
//! keeps its in-scope files in `tests/.cache/<lang>/`.
//!
//! The commit hash is the pin, and Git verifies each object it receives
//! against the hash that names it, down from that commit, so the files are the
//! pinned ones whatever a tag or a server says. The checkout is sparse and
//! happens beside the cache: a failed or interrupted download never mixes with
//! the files in the cache, and the revision record is written last.

use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use vlie_real_project_corpus::checkout::git;

use super::check_common::collect_files;
use super::{UpstreamSource, cache_dir, upstream_sources};

/// How many times a source is asked for before the download gives up.
const FETCH_ATTEMPTS: u32 = 3;

/// Downloads each source of `lang` the cache doesn't hold at its pin.
pub(crate) fn download(lang: &str) -> Result<()> {
    let cache = cache_dir(lang);
    for source in &upstream_sources(lang)? {
        let UpstreamSource {
            repo,
            git_ref,
            commit,
            ..
        } = source;
        if is_current(&cache, source) {
            let _ = writeln!(
                std::io::stdout(),
                "{repo} is already at {git_ref} ({commit})"
            );
            continue;
        }
        let _ = writeln!(
            std::io::stdout(),
            "Fetching {} of {repo} at {git_ref} ({commit})...",
            source.paths.join(", ")
        );
        let installed = install_with_retries(&cache, source)?;
        let _ = writeln!(
            std::io::stdout(),
            "Installed {installed} .{} files of {repo}",
            source.extension
        );
    }
    Ok(())
}

/// [`install`] from GitHub, asked for up to [`FETCH_ATTEMPTS`] times with a
/// growing pause between attempts, because one dropped connection or a
/// transient GitHub 5xx otherwise fails a whole nightly job.
fn install_with_retries(cache: &Path, source: &UpstreamSource) -> Result<usize> {
    let repository = format!("https://github.com/{}", source.repo);
    let mut attempt = 1;
    loop {
        match install(cache, source, &repository) {
            Err(error) if attempt < FETCH_ATTEMPTS => {
                let _ = writeln!(
                    std::io::stderr(),
                    "Warning: attempt {attempt} of {FETCH_ATTEMPTS} failed: {error:#}"
                );
                std::thread::sleep(std::time::Duration::from_secs(10 * u64::from(attempt)));
                attempt += 1;
            }
            result => {
                return result.with_context(|| format!("failed to download {}", source.repo));
            }
        }
    }
}

/// Fails unless the cache of `lang` at `cache` holds every one of `sources` at
/// its pin, so a run never takes files of another revision, or of a partial
/// download, for the pinned corpus.
pub fn ensure_at_pins(cache: &Path, lang: &str, sources: &[UpstreamSource]) -> Result<()> {
    for source in sources {
        if !is_current(cache, source) {
            let record = fs::read_to_string(record_path(cache, source)).unwrap_or_default();
            bail!(
                "{} does not hold the pinned files of {} at {} ({}); its record names {}; \
                 run `cargo xtask corpus download {lang}` first",
                cache.display(),
                source.repo,
                source.git_ref,
                source.commit,
                record.lines().next().unwrap_or("no revision"),
            );
        }
    }
    Ok(())
}

/// Whether `cache` holds the pinned files of `source`: the record says so, and
/// no path the record names was deleted since.
pub fn is_current(cache: &Path, source: &UpstreamSource) -> bool {
    let root = cache.join(source.name);
    fs::read_to_string(record_path(cache, source)).is_ok_and(|held| held == record(source))
        && source.paths.iter().all(|path| root.join(path).is_dir())
}

/// The file in a language's cache directory naming what `source` was
/// installed from.
fn record_path(cache: &Path, source: &UpstreamSource) -> PathBuf {
    cache.join(format!(
        ".vlie-corpus-ref-{}",
        source.repo.replace('/', "-")
    ))
}

/// The record of `source`: its commit, then each path taken from it, so a
/// changed path list is fetched again too.
fn record(source: &UpstreamSource) -> String {
    format!("{}\n{}\n", source.commit, source.paths.join("\n"))
}

/// The directory where `source` is checked out before it replaces the files
/// in `cache`. It sits beside the language's cache directory, on the same
/// filesystem, so no scan of that directory sees a partial checkout.
fn staging_dir(cache: &Path, source: &UpstreamSource) -> PathBuf {
    let lang = cache.file_name().unwrap_or_default().to_string_lossy();
    cache.with_file_name(format!(
        ".vlie-corpus-staging-{lang}-{}",
        source.repo.replace('/', "-")
    ))
}

/// The top-level entries of an unnamed source, which shares the cache root:
/// the first component of each of its paths.
fn roots(source: &UpstreamSource) -> Vec<&'static str> {
    let mut roots: Vec<&'static str> = Vec::new();
    for path in source.paths {
        let root = path.split('/').next().unwrap_or(path);
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

/// Makes `cache` hold exactly the in-scope files of `source`'s pinned commit in
/// the Git repository at `repository`, and returns their number. A failure
/// before the swap leaves the cache as it was; the record is removed before the
/// first replacement, so an interrupted swap is fetched again.
pub fn install(cache: &Path, source: &UpstreamSource, repository: &str) -> Result<usize> {
    fs::create_dir_all(cache).with_context(|| format!("failed to create {}", cache.display()))?;
    let staging = staging_dir(cache, source);
    remove_dir(&staging)?;
    let installed = checkout(&staging, source, repository).and_then(|files| {
        swap(cache, source, &staging)?;
        Ok(files)
    });
    let removed = remove_dir(&staging);
    let files = installed?;
    removed?;
    Ok(files)
}

/// Checks the in-scope files of `source` out into the new directory `dir`, with
/// no repository beside them, and returns their number.
fn checkout(dir: &Path, source: &UpstreamSource, repository: &str) -> Result<usize> {
    fs::create_dir_all(dir).with_context(|| format!("failed to create {}", dir.display()))?;
    let patterns: Vec<String> = source
        .paths
        .iter()
        .map(|path| format!("/{path}/**/*.{}", source.extension))
        .collect();
    let mut sparse = vec!["sparse-checkout", "set", "--no-cone"];
    sparse.extend(patterns.iter().map(String::as_str));

    git(dir, &["init", "--quiet"])?;
    git(dir, &["remote", "add", "origin", repository])?;
    git(dir, &sparse)?;
    // Without `blob:none` the fetch holds the whole repository's content.
    let commit = source.commit;
    let fetch = ["fetch", "--quiet", "--depth=1", "--filter=blob:none"];
    git(dir, &[&fetch[..], &["origin", commit]].concat())?;
    git(dir, &["checkout", "--quiet", "--detach", commit])?;
    remove_dir(&dir.join(".git"))?;

    let mut files = 0;
    for path in source.paths {
        let tree = dir.join(path);
        let found = if tree.is_dir() {
            collect_files(&tree, &[source.extension])?.len()
        } else {
            0
        };
        if found == 0 {
            bail!(
                "{} has no .{} file under {path} at {commit}; correct its `paths`",
                source.repo,
                source.extension
            );
        }
        files += found;
    }
    Ok(files)
}

/// Replaces everything `source` owns in `cache` with the files in `staging`.
fn swap(cache: &Path, source: &UpstreamSource, staging: &Path) -> Result<()> {
    let record_path = record_path(cache, source);
    match fs::remove_file(&record_path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            return Err(error)
                .with_context(|| format!("failed to remove {}", record_path.display()));
        }
        _ => {}
    }
    let moves: Vec<(PathBuf, PathBuf)> = if source.name.is_empty() {
        roots(source)
            .into_iter()
            .map(|root| (staging.join(root), cache.join(root)))
            .collect()
    } else {
        vec![(staging.to_path_buf(), cache.join(source.name))]
    };
    for (staged, target) in moves {
        remove_dir(&target)?;
        fs::rename(&staged, &target)
            .with_context(|| format!("failed to move files to {}", target.display()))?;
    }
    fs::write(&record_path, record(source))
        .with_context(|| format!("failed to write {}", record_path.display()))
}

/// Removes the directory `dir` with everything in it, if it exists.
fn remove_dir(dir: &Path) -> Result<()> {
    match fs::remove_dir_all(dir) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("failed to remove {}", dir.display()))
        }
        _ => Ok(()),
    }
}
