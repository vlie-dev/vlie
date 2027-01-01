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

#[cfg(test)]
thread_local! {
    static ARCHIVE_HASH_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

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

/// The content hash of the archive at `path`: for a ZIP archive the hash of
/// its central directory, and for any other file the whole-file hash.
///
/// # Errors
///
/// Returns the error opening or reading the file.
pub fn hash_archive(path: &Path) -> io::Result<ContentHash> {
    ContentHash::of_archive_reader(&mut std::fs::File::open(path)?)
}

/// Hash a classpath entry without caching: an archive or a directory of
/// `.class` files and service descriptors in sorted order.
///
/// # Errors
///
/// Returns the error opening or reading the entry.
pub fn hash_classpath_entry(path: &Path) -> io::Result<ContentHash> {
    cancellation::checkpoint();
    match hash_archive(path) {
        Err(_) if path.is_dir() => hash_unconfined_class_directory(path),
        result => result,
    }
}

/// Hash a classpath entry, reusing a file fingerprint when its status-change
/// stamp was settled before the original read.
///
/// # Errors
///
/// Returns an error reading the entry.
pub fn hash_classpath_entry_cached(path: &Path) -> io::Result<ContentHash> {
    cancellation::checkpoint();
    match std::fs::File::open(path) {
        Ok(mut file) if file.metadata()?.is_file() => hash_open_archive_cached(&mut file),
        Ok(_) => hash_unconfined_class_directory(path),
        Err(_) if path.is_dir() => hash_unconfined_class_directory(path),
        Err(error) => Err(error),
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
        #[cfg(test)]
        ARCHIVE_HASH_READS.set(ARCHIVE_HASH_READS.get() + 1);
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
            .map_err(io::Error::other)
    } else {
        hash_file()
    }
}

fn hash_unconfined_class_directory(path: &Path) -> io::Result<ContentHash> {
    class_directory_snapshot(path).map(|(hash, _)| hash)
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
    walk_class_directory(path, ordinary_class_entries, |p| std::fs::File::open(p))
}

fn ordinary_class_entries(path: &Path) -> io::Result<Vec<DirectoryEntry>> {
    std::fs::read_dir(path)?
        .map(|entry| {
            let entry = entry?;
            let meta = entry.metadata()?;
            let kind = if meta.is_dir() {
                EntryKind::Directory
            } else if meta.is_file() {
                EntryKind::File
            } else {
                EntryKind::Other
            };
            Ok(DirectoryEntry {
                name: entry.file_name(),
                kind,
            })
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(entries: &[u8], directory: &[u8], comment: &[u8]) -> Vec<u8> {
        let mut bytes = entries.to_vec();
        bytes.extend(directory);
        bytes.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
        bytes.extend((directory.len() as u32).to_le_bytes());
        bytes.extend((entries.len() as u32).to_le_bytes());
        bytes.extend((comment.len() as u16).to_le_bytes());
        bytes.extend(comment);
        bytes
    }

    #[cfg(unix)]
    #[test]
    fn settled_archive_digest_is_shared_by_the_scan_and_open_readers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settled.jar");
        std::fs::write(&path, b"a settled archive").unwrap();
        std::thread::sleep(FileStamp::SETTLE + std::time::Duration::from_millis(100));
        ARCHIVE_HASH_READS.set(0);
        let scanned = hash_classpath_entry_cached(&path).unwrap();
        let mut open = std::fs::File::open(&path).unwrap();
        assert_eq!(hash_open_archive_cached(&mut open).unwrap(), scanned);
        assert_eq!(hash_classpath_entry_cached(&path).unwrap(), scanned);
        assert_eq!(ARCHIVE_HASH_READS.get(), 1);
    }

    #[test]
    fn cached_open_archive_hash_belongs_to_the_open_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib.jar");
        std::fs::write(&path, b"original").unwrap();
        let mut file = std::fs::File::open(&path).unwrap();
        let original = hash_open_archive_cached(&mut file).unwrap();
        std::fs::rename(&path, dir.path().join("old.jar")).unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        assert_eq!(hash_open_archive_cached(&mut file).unwrap(), original);
        assert_ne!(hash_classpath_entry_cached(&path).unwrap(), original);
    }

    fn archive_hash(bytes: &[u8]) -> ContentHash {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib.jar");
        std::fs::write(&path, bytes).unwrap();
        hash_classpath_entry(&path).unwrap()
    }

    #[test]
    fn an_archive_hashes_its_central_directory() {
        let directory = b"PK\x01\x02 entry a crc 1 PK\x01\x02 entry b crc 2";
        let hash = archive_hash(&archive(b"local data", directory, b""));
        assert_eq!(hash, ContentHash::of_bytes(directory));
        assert_eq!(hash, archive_hash(&archive(b"other local", directory, b"")));
        assert_eq!(
            hash,
            archive_hash(&archive(b"local data", directory, b"a comment"))
        );
        assert_ne!(
            hash,
            archive_hash(&archive(b"local data", b"PK\x01\x02 entry a crc 9", b""))
        );
    }

    #[test]
    fn other_files_hash_as_a_whole() {
        for bytes in [b"jimage bytes".to_vec(), b"x".to_vec(), Vec::new()] {
            assert_eq!(archive_hash(&bytes), ContentHash::of_bytes(&bytes));
        }
        let mut zip64 = archive(b"local", b"directory", b"");
        let size_at = zip64.len() - 10;
        zip64[size_at..size_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(archive_hash(&zip64), ContentHash::of_bytes(&zip64));
    }
}
