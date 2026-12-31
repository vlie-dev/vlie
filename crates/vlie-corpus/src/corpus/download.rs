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
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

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
            println!("{repo} is already at {git_ref} ({commit})");
            continue;
        }
        println!(
            "Fetching {} of {repo} at {git_ref} ({commit})...",
            source.paths.join(", ")
        );
        let installed = install_with_retries(&cache, source)?;
        println!(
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
                eprintln!("Warning: attempt {attempt} of {FETCH_ATTEMPTS} failed: {error:#}");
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
pub(crate) fn ensure_at_pins(cache: &Path, lang: &str, sources: &[UpstreamSource]) -> Result<()> {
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
fn is_current(cache: &Path, source: &UpstreamSource) -> bool {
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
fn install(cache: &Path, source: &UpstreamSource, repository: &str) -> Result<usize> {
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

/// Runs `git` with `args` on the repository in `dir`, failing with its error
/// output.
///
/// The variables Git sets for a hook would point the command at the caller's
/// repository, so they are cleared. A stalled transfer or a prompt for
/// credentials is an error instead of a wait without end, and the caller's
/// `core.autocrlf` doesn't rewrite the files.
pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<()> {
    let output = Command::new("git")
        .args(["-c", "core.autocrlf=false"])
        .args(["-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=300"])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .context("failed to run `git`; is it installed?")?;
    if !output.status.success() {
        bail!(
            "git {} failed with {}: {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Git repository that stands for the upstream one.
    struct Upstream(tempfile::TempDir);

    impl Upstream {
        fn new() -> Self {
            let upstream = Self(tempfile::tempdir().unwrap());
            upstream.git(&["init", "--quiet"]);
            upstream
        }

        fn git(&self, args: &[&str]) -> String {
            let output = Command::new("git")
                .args([
                    "-c",
                    "user.name=corpus",
                    "-c",
                    "user.email=corpus@example.org",
                ])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(self.0.path())
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_string()
        }

        /// Commits a tree of exactly `files` and returns the commit's hash.
        fn commit(&self, files: &[(&str, &str)]) -> &'static str {
            self.git(&["rm", "-r", "--quiet", "--ignore-unmatch", "."]);
            for (path, text) in files {
                let path = self.0.path().join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            self.git(&["add", "--all"]);
            self.git(&["commit", "--quiet", "-m", "pinned"]);
            self.git(&["rev-parse", "HEAD"]).leak()
        }

        fn url(&self) -> String {
            format!("file://{}", self.0.path().display())
        }
    }

    fn source(name: &'static str, commit: &'static str) -> UpstreamSource {
        UpstreamSource {
            repo: "owner/repo",
            name,
            git_ref: "v1",
            commit,
            paths: &["tests/data"],
            extension: "kt",
        }
    }

    /// The files under `dir`, relative to it, sorted.
    fn files(dir: &Path) -> Vec<String> {
        let mut files: Vec<String> = walkdir::WalkDir::new(dir)
            .into_iter()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.file_type().is_file())
            .map(|entry| {
                let relative = entry.path().strip_prefix(dir).unwrap();
                relative.to_string_lossy().replace('\\', "/")
            })
            .collect();
        files.sort();
        files
    }

    /// A cache directory in a directory of its own, for the staging beside it.
    fn cache() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("kotlin");
        (dir, cache)
    }

    const RECORD: &str = ".vlie-corpus-ref-owner-repo";

    /// REQ-8120: a new pin replaces every file of the old one.
    #[test]
    fn a_new_pin_drops_the_files_it_no_longer_has() {
        for name in ["", "named"] {
            let upstream = Upstream::new();
            let first = upstream.commit(&[("tests/data/a.kt", "a"), ("tests/data/b.kt", "b")]);
            let second = upstream.commit(&[("tests/data/b.kt", "b2"), ("tests/data/d/c.kt", "c")]);
            let (dir, cache) = cache();
            for commit in [first, second] {
                let source = source(name, commit);
                assert_eq!(install(&cache, &source, &upstream.url()).unwrap(), 2);
                assert!(is_current(&cache, &source));
            }

            assert!(!is_current(&cache, &source(name, first)));
            let root = cache.join(name).join("tests/data");
            assert_eq!(files(&root), ["b.kt", "d/c.kt"]);
            assert_eq!(fs::read_to_string(root.join("b.kt")).unwrap(), "b2");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    /// Only files of the declared extension under the declared paths come in,
    /// not those of a sibling whose name starts like a path.
    #[test]
    fn only_the_declared_paths_are_installed() {
        let upstream = Upstream::new();
        let commit = upstream.commit(&[
            ("tests/data/a.kt", "a"),
            ("tests/data/a.txt", ""),
            ("tests/data2/b.kt", "b"),
            ("other/tests/data/c.kt", "c"),
        ]);
        let (_dir, cache) = cache();
        assert_eq!(
            install(&cache, &source("", commit), &upstream.url()).unwrap(),
            1
        );
        assert_eq!(files(&cache), [RECORD, "tests/data/a.kt"]);
    }

    /// A commit the repository can't prove, a path the commit lacks and a
    /// damaged object each fail and leave the cache as it was.
    #[test]
    fn a_failed_download_leaves_the_cache_as_it_was() {
        let upstream = Upstream::new();
        let good = upstream.commit(&[("tests/data/a.kt", "a")]);
        let (dir, cache) = cache();
        install(&cache, &source("", good), &upstream.url()).unwrap();

        let moved = upstream.commit(&[("tests/moved/a.kt", "a")]);
        let damaged = upstream.commit(&[("tests/data/a.kt", "damaged")]);
        let blob = upstream.git(&["rev-parse", "HEAD:tests/data/a.kt"]);
        let object = upstream.0.path().join(".git/objects");
        let object = object.join(&blob[..2]).join(&blob[2..]);
        fs::remove_file(&object).unwrap();
        fs::write(&object, "not an object").unwrap();

        let absent = "0123456789012345678901234567890123456789";
        for commit in [absent, moved, damaged] {
            assert!(
                install(&cache, &source("", commit), &upstream.url()).is_err(),
                "{commit}"
            );
            assert!(is_current(&cache, &source("", good)));
            assert_eq!(files(&cache), [RECORD, "tests/data/a.kt"]);
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn replacing_one_source_keeps_its_neighbors() {
        let upstream = Upstream::new();
        let commit = upstream.commit(&[("tests/data/a.kt", "a")]);
        let (_dir, cache) = cache();
        fs::create_dir_all(cache.join("other")).unwrap();
        fs::write(cache.join("other/keep.kt"), "x").unwrap();
        install(&cache, &source("", commit), &upstream.url()).unwrap();
        install(&cache, &source("named", commit), &upstream.url()).unwrap();
        assert_eq!(
            files(&cache),
            [
                RECORD,
                "named/tests/data/a.kt",
                "other/keep.kt",
                "tests/data/a.kt"
            ]
        );
    }

    #[test]
    fn a_cache_without_the_pinned_files_is_refused() {
        let upstream = Upstream::new();
        let commit = upstream.commit(&[("tests/data/a.kt", "a")]);
        let (_dir, cache) = cache();
        let refusal = |source: UpstreamSource| {
            ensure_at_pins(&cache, "kotlin", &[source])
                .unwrap_err()
                .to_string()
        };
        let missing = refusal(source("", commit));
        assert!(missing.contains("names no revision"), "{missing}");
        assert!(missing.contains("corpus download kotlin"), "{missing}");

        install(&cache, &source("", commit), &upstream.url()).unwrap();
        ensure_at_pins(&cache, "kotlin", &[source("", commit)]).unwrap();
        let other = "0123456789012345678901234567890123456789";
        assert!(refusal(source("", other)).contains(&format!("names {commit}")));
        let paths = UpstreamSource {
            paths: &["tests/data", "tests/more"],
            ..source("", commit)
        };
        refusal(paths);

        fs::remove_dir_all(cache.join("tests/data")).unwrap();
        refusal(source("", commit));
    }
}
