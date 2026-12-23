// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};
use std::fs;
use std::io::Read;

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
        if std::fs::read_to_string(&record).is_ok_and(|r| r.trim() == source.git_ref) {
            println!("{name_label} is already at {}", source.git_ref);
            continue;
        }

        println!(
            "Downloading {} test files from {} @ {}",
            name_label,
            source.paths.join(", "),
            source.git_ref
        );

        let url = format!(
            "https://github.com/{}/archive/{}.tar.gz",
            source.repo, source.git_ref
        );

        println!("Fetching {url}...");
        let body = fetch(&url)?;

        println!("Downloaded {} MB, extracting...", body.len() / 1_000_000);

        let decoder = flate2::read::GzDecoder::new(body.as_slice());
        let mut archive = tar::Archive::new(decoder);

        fs::create_dir_all(&cache)?;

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
            if !in_scope {
                continue;
            }

            let has_ext = stripped.ends_with(&format!(".{}", source.extension));
            if !has_ext {
                continue;
            }

            // Namespace under cache dir: empty name → root, non-empty → prefix directory
            let dest = if source.name.is_empty() {
                cache.join(stripped)
            } else {
                cache.join(source.name).join(stripped)
            };
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            entry.unpack(&dest)?;
            extracted += 1;
        }

        fs::write(&record, format!("{}\n", source.git_ref))?;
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
