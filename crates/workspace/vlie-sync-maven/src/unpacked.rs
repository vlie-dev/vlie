// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filtered `.jar` materialization for Maven pre-compile unpacked archives.

use std::path::Path;

use xxhash_rust::xxh3::xxh3_64;

use super::ant::UnpackedArchive;
use super::toolchain::LocalRepository;

/// Resolve unpacked archives for `(compile, test)` classpaths, materializing
/// filtered stored `.jar` archives under `cache_dir` whenever an `<unzip>` /
/// `unpack` filters entries or `process-classes` cleans unpacked directories.
pub fn resolve_unpacked_archives(
    items: &[UnpackedArchive],
    repository: &LocalRepository,
    cache_dir: &Path,
) -> (Vec<String>, Vec<String>) {
    if items.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let repo = repository.path();
    let mut compile_out = Vec::new();
    let mut test_out = Vec::new();
    for item in items {
        let repo_path = item.jar.path_in(repo);
        let source = if repo_path.is_file() {
            repo_path
        } else if let Some(copied) = item.copied_path.as_ref().filter(|p| p.is_file()) {
            copied.clone()
        } else {
            continue;
        };
        let compile_entry = if item.is_unfiltered_for_compile() {
            Some(source.to_string_lossy().into_owned())
        } else {
            materialize_filtered_jar(&source, item, cache_dir, "main", |rel| {
                item.matches_compile(rel)
            })
        };
        let test_entry = if item.cleaned_before_test.is_empty() {
            compile_entry.clone()
        } else {
            materialize_filtered_jar(&source, item, cache_dir, "test", |rel| {
                item.matches_test(rel)
            })
        };
        if let Some(path) = compile_entry
            && !compile_out.contains(&path)
        {
            compile_out.push(path);
        }
        if let Some(path) = test_entry
            && !test_out.contains(&path)
        {
            test_out.push(path);
        }
    }
    (compile_out, test_out)
}

fn materialize_filtered_jar(
    source: &Path,
    item: &UnpackedArchive,
    cache_dir: &Path,
    slot: &str,
    keep: impl Fn(&Path) -> bool,
) -> Option<String> {
    let file = std::fs::File::open(source).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut kept_indices = Vec::new();
    for idx in 0..archive.len() {
        let Ok(entry) = archive.by_index(idx) else {
            continue;
        };
        let Ok(name) = entry.name() else {
            continue;
        };
        if name.ends_with('/') {
            continue;
        }
        let rel = Path::new(name.trim_start_matches('/'));
        if keep(rel) {
            kept_indices.push(idx);
        }
    }
    if kept_indices.is_empty() {
        return None;
    }
    let key = format!(
        "{slot}:{}:{:?}:{:?}",
        source.display(),
        item.filters,
        item.cleaned_before_test
    );
    let digest = xxh3_64(key.as_bytes());
    let safe = |s: &str| {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>()
    };
    let file_name = format!(
        "{}__{}__{digest:016x}-{}.jar",
        safe(&item.jar.group),
        safe(&item.jar.artifact),
        safe(&item.jar.version),
    );
    let dest = cache_dir.join(file_name);
    if let Err(err) = vlie_runtime::fs::write_atomic(&dest, |file| -> zip::result::ZipResult<()> {
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for idx in kept_indices {
            let mut entry = archive.by_index(idx)?;
            let name = entry.name()?.trim_start_matches('/').to_string();
            writer.start_file(name, options)?;
            std::io::copy(&mut entry, &mut writer)?;
        }
        writer.finish()?;
        Ok(())
    }) {
        tracing::warn!(
            source = %source.display(),
            dest = %dest.display(),
            error = %err,
            "failed to materialize filtered Maven archive"
        );
        return None;
    }
    Some(dest.to_string_lossy().into_owned())
}

