// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::*;

/// How many times [`fetch`] asks for a tarball before giving up.
const FETCH_ATTEMPTS: u32 = 3;

/// The body of `url`, asked for up to [`FETCH_ATTEMPTS`] times with a
/// growing pause between attempts, because one dropped connection or a
/// transient GitHub 5xx otherwise fails a whole nightly job.
fn fetch(url: &str) -> Result<Vec<u8>> {
    let mut attempt = 1;
    loop {
        let result = ureq::get(url)
            .call()
            .with_context(|| format!("failed to download tarball from {url}"))
            .and_then(|response| {
                let mut body = Vec::new();
                response
                    .into_body()
                    .as_reader()
                    .read_to_end(&mut body)
                    .context("failed to read response body")?;
                Ok(body)
            });
        match result {
            Ok(body) => return Ok(body),
            Err(error) if attempt < FETCH_ATTEMPTS => {
                eprintln!("Warning: attempt {attempt} of {FETCH_ATTEMPTS} failed: {error:#}");
                std::thread::sleep(std::time::Duration::from_secs(10 * u64::from(attempt)));
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

pub(crate) fn download(lang: &str) -> Result<()> {
    let sources = upstream_sources(lang)?;
    let cache = cache_dir(lang);

    for source in &sources {
        let name_label = if source.name.is_empty() {
            source.repo.to_string()
        } else {
            format!("{}/{}", source.repo, source.name)
        };

        // A record per source, written after its last file, so a finished
        // extraction at the same ref is not fetched again and an interrupted
        // one is.
        let record = cache.join(revision_record(source));
        if std::fs::read_to_string(&record).is_ok_and(|r| r.trim() == source.pin.name()) {
            println!("{name_label} is already at {}", source.pin.name());
            continue;
        }

        println!(
            "Downloading {} test files from {} @ {}",
            name_label,
            source.paths.join(", "),
            source.pin.name()
        );

        let url = source.pin.archive_url(source.repo);

        println!("Fetching {url}...");
        let body = fetch(&url)?;

        println!("Downloaded {} MB, extracting...", body.len() / 1_000_000);

        fs::create_dir_all(&cache)?;
        let extracted = install(&cache, source, &body)?;

        fs::write(&record, format!("{}\n", source.pin.name()))?;
        println!(
            "Extracted {extracted} .{} files from {name_label}",
            source.extension,
        );
    }

    Ok(())
}

/// The file in a language's cache directory naming the ref `source` was
/// extracted at.
pub(crate) fn revision_record(source: &UpstreamSource) -> String {
    format!(".vlie-corpus-ref-{}", source.repo.replace('/', "-"))
}

/// The directory where `source`'s archive is extracted before it replaces
/// the files in `cache`. It sits beside the language's cache directory, on the
/// same filesystem, so no scan of that directory sees a partial extraction.
fn staging_dir(cache: &Path, source: &UpstreamSource) -> PathBuf {
    let lang = cache.file_name().unwrap_or_default().to_string_lossy();
    cache.with_file_name(format!(
        ".vlie-corpus-staging-{lang}-{}",
        source.repo.replace('/', "-")
    ))
}

/// The top-level entries of the cache that hold exactly the files of
/// `source`: its `name` directory, or, for an unnamed source that shares the
/// cache root, the first component of each of its paths.
fn owned_roots(source: &UpstreamSource) -> Vec<&'static str> {
    if !source.name.is_empty() {
        return vec![source.name];
    }
    let mut roots: Vec<&'static str> = Vec::new();
    for path in source.paths {
        let root = path.split('/').next().unwrap_or(path);
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

/// Extracts the tarball `body` of `source` into a staging directory, then
/// replaces everything `source` owns in `cache` with it, so the cache holds
/// exactly the files of the pinned ref. The previous revision record is
/// removed before the first replacement, so an interrupted swap is fetched
/// again. Returns the number of extracted files.
fn install(cache: &Path, source: &UpstreamSource, body: &[u8]) -> Result<u32> {
    let staging = staging_dir(cache, source);
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    let extracted = match extract(body, source, &staging) {
        Ok(extracted) => extracted,
        Err(error) => {
            // Best effort: the failed extraction is the error to report.
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
    };

    match fs::remove_file(cache.join(revision_record(source))) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    for root in owned_roots(source) {
        let target = cache.join(root);
        if target.exists() {
            fs::remove_dir_all(&target)?;
        }
        let staged = staging.join(root);
        if staged.exists() {
            fs::rename(&staged, &target)?;
        }
    }
    fs::remove_dir_all(&staging)?;
    Ok(extracted)
}

/// Unpacks the in-scope files of the tarball `body` under `dest`, namespaced
/// by `source.name`.
fn extract(body: &[u8], source: &UpstreamSource, dest: &Path) -> Result<u32> {
    let decoder = flate2::read::GzDecoder::new(body);
    let mut archive = tar::Archive::new(decoder);
    let mut extracted = 0u32;

    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_path_buf();
        let path_str = path.to_string_lossy();

        // Tarball paths start with "{repo}-{ref}/" prefix — strip it
        let stripped = path_str
            .find('/')
            .map(|i| &path_str[i + 1..])
            .unwrap_or(&path_str);

        let in_scope = source.paths.iter().any(|p| stripped.starts_with(p));
        if !in_scope || !stripped.ends_with(&format!(".{}", source.extension)) {
            continue;
        }

        // Namespace under cache dir: empty name → root, non-empty → prefix directory
        let file = if source.name.is_empty() {
            dest.join(stripped)
        } else {
            dest.join(source.name).join(stripped)
        };
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        entry.unpack(&file)?;
        extracted += 1;
    }
    Ok(extracted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tarball(files: &[(&str, &str)]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (path, text) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, format!("repo-ref/{path}"), text.as_bytes())
                .unwrap();
        }
        let tar = builder.into_inner().unwrap();
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut encoder, &tar).unwrap();
        encoder.finish().unwrap()
    }

    fn source(name: &'static str) -> UpstreamSource {
        UpstreamSource {
            repo: "owner/repo",
            name,
            pin: Pin::Tag("t"),
            paths: &["tests/data"],
            extension: "kt",
        }
    }

    #[test]
    fn new_ref_drops_files_it_no_longer_has() {
        for name in ["", "named"] {
            let dir = tempfile::tempdir().unwrap();
            let cache = tempfile::tempdir_in(dir.path()).unwrap();
            let source = source(name);
            let first = tarball(&[("tests/data/a.kt", "a"), ("tests/data/b.kt", "b")]);
            let second = tarball(&[("tests/data/b.kt", "b2"), ("tests/data/c.kt", "c")]);
            assert_eq!(install(cache.path(), &source, &first).unwrap(), 2);
            let record = cache.path().join(revision_record(&source));
            fs::write(&record, "old\n").unwrap();
            assert_eq!(install(cache.path(), &source, &second).unwrap(), 2);

            let root = cache.path().join(name).join("tests/data");
            assert!(!root.join("a.kt").exists(), "source `{name}` kept a.kt");
            assert_eq!(fs::read_to_string(root.join("b.kt")).unwrap(), "b2");
            assert!(root.join("c.kt").exists());
            assert!(!record.exists(), "source `{name}` kept the old record");
            assert!(!staging_dir(cache.path(), &source).exists());
        }
    }

    #[test]
    fn failed_extraction_leaves_the_old_tree_and_no_staged_files() {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir_in(dir.path()).unwrap();
        let source = source("");
        let good = tarball(&[("tests/data/a.kt", "a")]);
        install(cache.path(), &source, &good).unwrap();
        let record = cache.path().join(revision_record(&source));
        fs::write(&record, "old\n").unwrap();

        let big = "x".repeat(1 << 16);
        let mut bad = tarball(&[("tests/data/new.kt", big.as_str())]);
        bad.truncate(bad.len() / 2);
        assert!(install(cache.path(), &source, &bad).is_err());

        assert!(cache.path().join("tests/data/a.kt").exists());
        assert!(!cache.path().join("tests/data/new.kt").exists());
        assert_eq!(fs::read_to_string(&record).unwrap(), "old\n");
        assert!(!staging_dir(cache.path(), &source).exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn replacing_one_source_keeps_its_neighbors() {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir_in(dir.path()).unwrap();
        let neighbor = cache.path().join("other/keep.kt");
        fs::create_dir_all(neighbor.parent().unwrap()).unwrap();
        fs::write(&neighbor, "x").unwrap();
        let body = tarball(&[("tests/data/a.kt", "a")]);
        install(cache.path(), &source(""), &body).unwrap();
        install(cache.path(), &source("named"), &body).unwrap();
        assert!(neighbor.exists());
        assert!(cache.path().join("tests/data/a.kt").exists());
    }
}
