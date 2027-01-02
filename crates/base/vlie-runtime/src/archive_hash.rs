// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Disk-backed content hashing for files, archives, and class directories,
//! sharing a bounded settled-archive digest memo across classpath scans and
//! archive readers.

use std::io;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::SystemTime;

use vlie_core::{ContentHash, FileStamp, classpath_service_name};

use crate::archive_memo::ArchiveMemo;
use crate::cancellation;
use crate::filesystem::{self, DirectoryEntry, EntryKind};

/// Stream the file at `path` through xxHash3.
///
/// # Errors
///
/// Returns the error opening or reading the file.
pub fn hash_file(path: &Path) -> io::Result<ContentHash> {
    hash_open_file(&mut std::fs::File::open(path)?)
}

fn hash_open_file(file: &mut std::fs::File) -> io::Result<ContentHash> {
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    io::copy(file, &mut hasher)?;
    Ok(ContentHash::from_xxh3_128(hasher.digest128()))
}

/// Hash a classpath entry: an archive by its central directory, any other file
/// by its bytes, and a directory by its `.class` files and service descriptors
/// in sorted order. A file's fingerprint is used again when its status-change
/// stamp was settled before the original read.
///
/// # Errors
///
/// Returns an error reading the entry.
pub fn hash_classpath_entry_cached(path: &Path) -> io::Result<ContentHash> {
    cancellation::checkpoint();
    match std::fs::File::open(path) {
        Ok(mut file) if file.metadata()?.is_file() => hash_open_archive_cached(&mut file),
        Err(error) if !path.is_dir() => Err(error),
        _ => class_directory_snapshot(path).map(|(hash, _)| hash),
    }
}

/// Hash a request-derived classpath entry through authorized file and
/// directory handles, sharing the archive fingerprint cache.
///
/// # Errors
///
/// Returns an error when the entry or its contents cannot be opened.
pub fn hash_authorized_classpath_entry_cached(path: &Path) -> io::Result<ContentHash> {
    cancellation::checkpoint();
    match filesystem::open_read(path) {
        Ok(mut file) => hash_open_archive_cached(&mut file),
        Err(error) => {
            let is_directory = if filesystem::is_confined() {
                filesystem::read_metadata(path).is_ok_and(|metadata| metadata.is_dir())
            } else {
                path.is_dir()
            };
            if !is_directory {
                return Err(error);
            }
            walk_class_directory(path, filesystem::read_directory, filesystem::open_read)
                .map(|(hash, _)| hash)
        }
    }
}

/// Hash an open archive, reusing a digest only for a settled, reliable
/// file-status stamp.
///
/// # Errors
///
/// Returns an error reading the file or when its status changes during hashing.
pub fn hash_open_archive_cached(file: &mut std::fs::File) -> io::Result<ContentHash> {
    type Digest = Result<ContentHash, Arc<io::Error>>;
    static HASHES: LazyLock<ArchiveMemo<FileStamp, Digest>> =
        LazyLock::new(|| ArchiveMemo::new(1024));
    let started = SystemTime::now();
    let stamp = FileStamp::of(&file.metadata()?);
    let mut hash_file = || {
        let hash = ContentHash::of_archive_reader(file)?;
        if stamp != FileStamp::of(&file.metadata()?) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "archive changed while being hashed",
            ));
        }
        Ok(hash)
    };
    if let Some(key) = stamp.as_ref().filter(|stamp| stamp.settled_before(started)) {
        HASHES
            .get_or_init_if(key.clone(), || hash_file().map_err(Arc::new), Result::is_ok)
            .map_err(|error| io::Error::new(error.kind(), error))
    } else {
        hash_file()
    }
}

/// The content identity of a class directory and the hashes of its individual
/// classes and direct service descriptors in relative-path order.
///
/// # Errors
///
/// Returns an error when the tree or an indexed file cannot be read.
pub fn class_directory_snapshot(
    path: &Path,
) -> io::Result<(ContentHash, Vec<(String, ContentHash)>)> {
    walk_class_directory(path, filesystem::list_directory, |p| std::fs::File::open(p))
}

fn walk_class_directory(
    path: &Path,
    list: impl Fn(&Path) -> io::Result<Vec<DirectoryEntry>>,
    open: impl Fn(&Path) -> io::Result<std::fs::File>,
) -> io::Result<(ContentHash, Vec<(String, ContentHash)>)> {
    let mut entries = Vec::new();
    let mut stack = vec![(path.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        cancellation::checkpoint();
        for entry in list(&dir)? {
            cancellation::checkpoint();
            let name = entry.name.to_string_lossy();
            let relative = if prefix.is_empty() {
                name.into_owned()
            } else {
                format!("{prefix}/{name}")
            };
            let path = dir.join(entry.name);
            match entry.kind {
                EntryKind::Directory => stack.push((path, relative)),
                EntryKind::File
                    if relative.ends_with(".class")
                        || classpath_service_name(&relative).is_some() =>
                {
                    entries.push((relative, hash_open_file(&mut open(&path)?)?));
                }
                _ => {}
            }
        }
    }
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    for (name, hash) in &entries {
        hasher.update(&(name.len() as u64).to_le_bytes());
        hasher.update(name.as_bytes());
        hasher.update(hash.as_bytes());
    }
    Ok((ContentHash::from_xxh3_128(hasher.digest128()), entries))
}
