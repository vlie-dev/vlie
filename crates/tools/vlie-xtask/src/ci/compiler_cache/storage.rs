// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local cache inventory, retention, archive validation and object publication.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
use zip::ZipArchive;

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

/// Filesystem and streaming operations for immutable compiler cache objects.
/// A staged object is published only once its complete contents have been read.
pub trait CacheIo {
    /// Metadata and filesystem operations for the cache.
    fn files(&mut self) -> &mut dyn FileSystem;

    /// Copies an immutable entry to an absent path, using a hard link if possible.
    ///
    /// # Errors
    /// Returns an error when the copy cannot be published without replacement.
    fn copy_new(&mut self, source: &Path, destination: &Path) -> Result<()>;

    /// Streams an object to a fresh staging file, returning its actual length.
    ///
    /// # Errors
    /// Returns an error when the input or staging file cannot be read or written.
    fn stage(&mut self, destination: &Path, input: &mut dyn Read) -> Result<u64>;

    /// Publishes a staged file without replacing an existing entry.
    ///
    /// # Errors
    /// Returns an error when the destination exists or publication fails.
    fn publish(&mut self, staged: &Path, destination: &Path) -> Result<()>;
}

impl CacheIo for OsFiles {
    fn files(&mut self) -> &mut dyn FileSystem {
        self
    }

    fn copy_new(&mut self, source: &Path, destination: &Path) -> Result<()> {
        // The build has stopped writing the immutable source object. Prefer a
        // link, and preserve its modification time across filesystems.
        if fs::hard_link(source, destination).is_ok() {
            return Ok(());
        }
        let mut input = File::open(source)?;
        let metadata = input.metadata()?;
        let mut temporary =
            tempfile::NamedTempFile::new_in(destination.parent().context("cache object parent")?)?;
        io::copy(&mut input, &mut temporary)?;
        temporary
            .as_file()
            .set_permissions(metadata.permissions())?;
        if let Ok(modified) = metadata.modified() {
            temporary.as_file().set_modified(modified)?;
        }
        temporary.persist_noclobber(destination)?;
        Ok(())
    }

    fn stage(&mut self, destination: &Path, input: &mut dyn Read) -> Result<u64> {
        let mut output = File::options()
            .write(true)
            .create_new(true)
            .open(destination)?;
        Ok(io::copy(input, &mut output)?)
    }

    fn publish(&mut self, staged: &Path, destination: &Path) -> Result<()> {
        self.copy_new(staged, destination)
    }
}

fn hex_directory(files: &dyn FileSystem, entry: &Path) -> Result<bool> {
    let named = entry
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.len() == 1
                && name
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        });
    Ok(named && files.entry_kind(entry)? == EntryKind::Directory)
}

fn entries(files: &dyn FileSystem, cache: &Path) -> Result<BTreeMap<String, Entry>> {
    let mut found = BTreeMap::new();
    match files.entry_kind(cache) {
        Ok(EntryKind::Directory) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(found),
        Ok(_) => anyhow::bail!("{} is not a cache directory", cache.display()),
        Err(error) => return Err(error.into()),
    }
    for first in files.children(cache)? {
        if !hex_directory(files, &first)? {
            continue;
        }
        for second in files.children(&first)? {
            if !hex_directory(files, &second)? {
                continue;
            }
            for file in files.children(&second)? {
                if files.entry_kind(&file)? != EntryKind::File {
                    continue;
                }
                let relative = format!(
                    "{}/{}/{}",
                    first
                        .file_name()
                        .context("cache shard name")?
                        .to_string_lossy(),
                    second
                        .file_name()
                        .context("cache shard name")?
                        .to_string_lossy(),
                    file.file_name()
                        .context("cache entry name")?
                        .to_string_lossy()
                );
                let Some(key) = entry_key(&relative) else {
                    continue;
                };
                let bytes = files.file_len(&file).context("cache entry size")?;
                if bytes > 0 {
                    found.insert(
                        key.to_owned(),
                        Entry {
                            bytes,
                            modified: files.modified(&file).unwrap_or(UNIX_EPOCH),
                        },
                    );
                }
            }
        }
    }
    Ok(found)
}

/// The content-addressed entries and their sizes present after restoration.
///
/// # Errors
/// Returns an error when the cache inventory cannot be read.
pub fn inventory_with(files: &dyn FileSystem, cache: &Path) -> Result<BTreeMap<String, u64>> {
    Ok(entries(files, cache)?
        .into_iter()
        .map(|(key, entry)| (key, entry.bytes))
        .collect())
}

pub(super) fn inventory(cache: &Path) -> Result<BTreeMap<String, u64>> {
    inventory_with(&OsFiles, cache)
}

fn newest(entries: &BTreeMap<String, Entry>) -> Vec<(&str, &Entry)> {
    let mut ordered: Vec<_> = entries
        .iter()
        .map(|(key, entry)| (key.as_str(), entry))
        .collect();
    ordered.sort_by(|(a, x), (b, y)| y.modified.cmp(&x.modified).then(a.cmp(b)));
    ordered
}

/// Removes older regular cache entries past the size limit.
///
/// # Errors
/// Returns an error when inventory or removal fails.
pub fn trim_with(files: &mut dyn FileSystem, cache: &Path, limit: u64) -> Result<usize> {
    let found = entries(files, cache)?;
    let mut kept = 0;
    let mut removed = 0;
    for (key, entry) in newest(&found) {
        if entry.bytes <= limit - kept {
            kept += entry.bytes;
        } else {
            files.remove_file(&entry_path(cache, key))?;
            removed += 1;
        }
    }
    Ok(removed)
}

pub(super) fn trim(cache: &Path, limit: u64) -> Result<usize> {
    trim_with(&mut OsFiles, cache, limit)
}

fn cache_directory(files: &mut dyn FileSystem, path: &Path) -> Result<()> {
    match files.entry_kind(path) {
        Ok(EntryKind::Directory) => {}
        Ok(_) => anyhow::bail!("{} is not a cache directory", path.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => files.create_dir(path)?,
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn destination(files: &mut dyn FileSystem, cache: &Path, key: &str) -> Result<PathBuf> {
    cache_directory(files, cache)?;
    let first = cache.join(&key[..1]);
    cache_directory(files, &first)?;
    cache_directory(files, &first.join(&key[1..2]))?;
    Ok(entry_path(cache, key))
}

/// Copies only new compiler keys into a fresh artifact directory.
///
/// # Errors
/// Refuses nonempty or nonregular output and returns filesystem failures.
pub fn collect_delta_with(
    io: &mut impl CacheIo,
    cache: &Path,
    before: &BTreeMap<String, u64>,
    out: &Path,
    limit: u64,
) -> Result<BTreeMap<String, u64>> {
    let found = entries(io.files(), cache)?;
    let mut bytes = 0;
    let mut copied = BTreeMap::new();
    // The calling workflow creates the empty directory. Refuse stale output
    // left by a prior invocation instead of uploading unrelated entries.
    match io.files().entry_kind(out) {
        Ok(EntryKind::Directory) => ensure!(
            io.files().children(out)?.is_empty(),
            "compiler cache delta directory is not empty"
        ),
        Ok(_) => anyhow::bail!("{} is not a cache directory", out.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    for (key, entry) in newest(&found) {
        if before.contains_key(key) || entry.bytes > limit - bytes {
            continue;
        }
        let source = entry_path(cache, key);
        let target = destination(io.files(), out, key)?;
        io.copy_new(&source, &target)?;
        bytes += entry.bytes;
        copied.insert(key.to_owned(), entry.bytes);
    }
    Ok(copied)
}

pub(super) fn collect_delta(
    cache: &Path,
    before: &BTreeMap<String, u64>,
    out: &Path,
    limit: u64,
) -> Result<BTreeMap<String, u64>> {
    collect_delta_with(&mut OsFiles, cache, before, out, limit)
}

struct ArchivedEntry {
    index: usize,
    key: String,
    bytes: u64,
    modified: Option<zip::DateTime>,
}

/// Merges a ZIP delta using an explicit filesystem and a fresh staging
/// directory on the same filesystem as the cache. Archive data is completely
/// validated before existing objects are evicted.
///
/// # Errors
/// Refuses malformed archives, aliased or conflicting paths, oversized
/// entries, and failed filesystem operations.
pub fn merge_archive_with<R: Read + Seek>(
    effects: &mut impl CacheIo,
    cache: &Path,
    staging: &Path,
    archive: R,
    limit: u64,
    delta_limit: u64,
    observed: &mut BTreeMap<String, u64>,
) -> Result<()> {
    let mut archive = ZipArchive::new(archive)?;
    let mut keys = BTreeSet::new();
    let mut total = 0_u64;
    let mut incoming = Vec::new();
    // Validate the entire central directory before reading object bodies.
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
    let mut selected = BTreeSet::new();
    let existing = entries(effects.files(), cache)?;
    for item in &incoming {
        let bytes = existing
            .get(&item.key)
            .map_or(item.bytes, |entry| entry.bytes);
        if bytes <= limit - kept {
            kept += bytes;
            retained.insert(item.key.as_str());
            if !existing.contains_key(&item.key) {
                selected.insert(item.index);
            }
        }
    }
    let mut evict = Vec::new();
    for (key, entry) in newest(&existing) {
        if retained.contains(key) {
            continue;
        }
        if entry.bytes <= limit - kept {
            kept += entry.bytes;
        } else {
            evict.push(entry_path(cache, key));
        }
    }

    // Read every entry (including skipped entries) to EOF to validate its CRC.
    // The selected bodies are streamed once into staging. This keeps memory
    // bounded and avoids replacing good cache objects with a corrupt delta.
    ensure!(
        effects.files().entry_kind(staging)? == EntryKind::Directory
            && effects.files().children(staging)?.is_empty(),
        "compiler cache staging directory is not empty"
    );
    for item in &incoming {
        let file = archive.by_index(item.index)?;
        let mut bounded = file.take(item.bytes.saturating_add(1));
        let actual = if selected.contains(&item.index) {
            effects.stage(&staging.join(&item.key), &mut bounded)?
        } else {
            io::copy(&mut bounded, &mut io::sink())?
        };
        ensure!(actual == item.bytes, "incomplete compiler cache entry");
    }

    // Validate every destination before publishing. The native operation
    // independently refuses replacement even if another writer races us.
    let mut installs = Vec::new();
    for item in incoming
        .iter()
        .filter(|item| selected.contains(&item.index))
    {
        let target = destination(effects.files(), cache, &item.key)?;
        match effects.files().entry_kind(&target) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
            Ok(_) => anyhow::bail!(
                "compiler cache object already exists at {}",
                target.display()
            ),
        }
        installs.push((staging.join(&item.key), target));
    }
    let mut published: Vec<PathBuf> = Vec::new();
    for (staged, target) in installs {
        if let Err(error) = effects.publish(&staged, &target) {
            for path in published {
                effects.files().remove_file(&path).with_context(|| {
                    format!("rolling back compiler cache publication: {error:#}")
                })?;
            }
            return Err(error);
        }
        published.push(target);
    }
    for path in evict {
        effects.files().remove_file(&path)?;
    }
    for item in incoming {
        observed.entry(item.key).or_insert(item.bytes);
    }
    Ok(())
}

pub(super) fn merge_archive(
    cache: &Path,
    archive: &Path,
    limit: u64,
    delta_limit: u64,
    observed: &mut BTreeMap<String, u64>,
) -> Result<()> {
    let parent = cache
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let staging = tempfile::Builder::new()
        .prefix("compiler-cache-stage-")
        .tempdir_in(parent)?;
    merge_archive_with(
        &mut OsFiles,
        cache,
        staging.path(),
        File::open(archive)?,
        limit,
        delta_limit,
        observed,
    )
}
