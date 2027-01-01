// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File identification and content hashing types.
//!
//! These types are shared across all Vlie crates (VFS, def, base-db, cache).

use std::fmt;
use std::time::SystemTime;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

mod namespace;

pub use namespace::{SnapshotIdentityError, SnapshotIdentityNamespace};

/// Opaque file identifier, stable for the VFS session (REQ-8253).
/// A validated snapshot can supply preferred IDs for a new session.
/// Valid indices span `0..=FileId::MAX_INDEX` (`0..=2^31 - 1`), with
/// [`FileId::RESERVED_BIT`] reserved and [`FileId::INVALID`] inside the
/// reserved range.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct FileId(u32);

impl FileId {
    /// Reserved high bit excluded from valid file identities.
    pub const RESERVED_BIT: u32 = 1 << 31;

    /// Largest valid [`FileId`] index (`2^31 - 1`).
    pub const MAX_INDEX: u32 = Self::RESERVED_BIT - 1;

    /// Largest valid [`FileId`].
    pub const MAX: Self = Self(Self::MAX_INDEX);

    /// Sentinel representing an absent or invalid file identity.
    pub const INVALID: Self = Self(u32::MAX);

    /// Construct a [`FileId`] from a raw index.
    #[inline]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// Construct a [`FileId`] when `id` lies within the valid non-reserved
    /// namespace (`0..=FileId::MAX_INDEX`).
    #[inline]
    #[must_use]
    pub const fn try_new(id: u32) -> Option<Self> {
        if id <= Self::MAX_INDEX {
            Some(Self(id))
        } else {
            None
        }
    }

    /// Raw numeric index of this identifier.
    #[inline]
    pub const fn index(self) -> u32 {
        self.0
    }

    /// Whether this identifier lies in the reserved high-bit range (including
    /// [`Self::INVALID`]).
    #[inline]
    pub const fn is_reserved(self) -> bool {
        (self.0 & Self::RESERVED_BIT) != 0
    }

    /// Whether this identifier lies within the valid non-reserved range
    /// (`0..=FileId::MAX_INDEX`).
    #[inline]
    pub const fn is_valid(self) -> bool {
        !self.is_reserved()
    }
}

impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Default for FileId {
    fn default() -> Self {
        Self::INVALID
    }
}

/// 128-bit content hash (xxHash3). Non-cryptographic, ~10 GB/s throughput.
/// Used for: cache invalidation, change detection, deduplication.
///
/// Algorithm: xxHash3 128-bit (xxhash-rust crate, `xxh3_128`).
/// Input: the UTF-8 content string AFTER encoding conversion.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ContentHash([u8; 16]);

/// The length of a ZIP archive's end-of-central-directory record, without its comment.
const EOCD_LEN: u64 = 22;
/// ZIP64 locator immediately before the legacy end-of-directory record.
const ZIP64_LOCATOR_LEN: u64 = 20;
const ARCHIVE_TAIL_LEN: u64 = EOCD_LEN + u16::MAX as u64 + ZIP64_LOCATOR_LEN;

/// A runtime image can end in bytes shaped like a ZIP footer. Its magic
/// determines its format and its identity covers the whole file.
fn is_jimage_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(&0xCAFE_DADAu32.to_be_bytes())
        || bytes.starts_with(&0xCAFE_DADAu32.to_le_bytes())
}

/// Where the central directory of an archive of `len` bytes starts and how
/// many bytes it holds, given the archive's last bytes `tail`: the record
/// that ends the archive names the directory's size, and the directory
/// ends where the record begins. `None` for a file that has no such record,
/// or whose sizes sit in a ZIP64 record.
fn central_directory(tail: &[u8], len: u64) -> Option<(u64, u64)> {
    let record = tail.len().checked_sub(EOCD_LEN as usize)?;
    let at = (0..=record).rev().find(|&at| {
        tail[at..].starts_with(b"PK\x05\x06")
            && usize::from(u16::from_le_bytes([tail[at + 20], tail[at + 21]])) == record - at
    })?;
    // A ZIP64 end record and locator can be present even when every
    // legacy field fits. The central directory no longer ends at `at`.
    if at
        .checked_sub(ZIP64_LOCATOR_LEN as usize)
        .is_some_and(|locator| tail[locator..].starts_with(b"PK\x06\x07"))
    {
        return None;
    }
    let size = u32::from_le_bytes(tail[at + 12..at + 16].try_into().ok()?);
    let offset = u32::from_le_bytes(tail[at + 16..at + 20].try_into().ok()?);
    let entries = u16::from_le_bytes(tail[at + 10..at + 12].try_into().ok()?);
    if size == u32::MAX || offset == u32::MAX || entries == u16::MAX {
        return None;
    }
    let record_start = len - (tail.len() - at) as u64;
    let start = record_start.checked_sub(u64::from(size))?;
    Some((start, u64::from(size)))
}

/// The JVM service-provider configuration directory within an archive.
pub const SERVICE_DESCRIPTOR_PREFIX: &str = "META-INF/services/";

/// The service named by a direct provider configuration entry, or `None`
/// for any other archive path (including a directory or a nested entry).
pub fn classpath_service_name(path: &str) -> Option<&str> {
    path.strip_prefix(SERVICE_DESCRIPTOR_PREFIX)
        .filter(|name| !name.is_empty() && !name.contains('/'))
}

/// What tells a file on disk from any other content the file has had.
///
/// Size and modification time alone can be preserved across a replacement
/// (`touch -r`, an archive extractor, a build cache restoring timestamps).
/// On Unix the inode and the status-change time also take part: the kernel
/// sets the change time on every write, rename or timestamp update, and no
/// unprivileged call can set it back, so a file whose content differs never
/// shows the same stamp. Elsewhere no stamp is trusted and the
/// content is hashed on every lookup.
///
/// File systems record the change time from a coarse clock, so two writes
/// within one tick can share it. A stamp is therefore trusted only when the
/// file last changed at least one second before its hashing began; a file changed more
/// recently is hashed again on every lookup until it settles.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileStamp {
    size: u64,
    modified: SystemTime,
    device: u64,
    inode: u64,
    changed: (i64, i64),
}

impl FileStamp {
    /// The coarsest supported filesystem change-time granularity.
    pub const SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

    /// Return a file status stamp on platforms with a reliable change time.
    #[cfg(unix)]
    pub fn of(meta: &std::fs::Metadata) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            size: meta.len(),
            modified: meta.modified().ok()?,
            device: meta.dev(),
            inode: meta.ino(),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }

    /// No reliable status-change time is available on this platform.
    #[cfg(not(unix))]
    pub fn of(_: &std::fs::Metadata) -> Option<Self> {
        None
    }

    /// Whether the file last changed long enough before `instant` that any
    /// later change gets a different change time.
    pub fn settled_before(&self, instant: SystemTime) -> bool {
        let (secs, nanos) = self.changed;
        let (Ok(secs), Ok(nanos)) = (u64::try_from(secs), u32::try_from(nanos)) else {
            return false;
        };
        SystemTime::UNIX_EPOCH
            .checked_add(std::time::Duration::new(secs, nanos))
            .and_then(|changed| changed.checked_add(Self::SETTLE))
            .is_some_and(|settled| settled < instant)
    }
}

#[cfg(test)]
thread_local! {
    static ARCHIVE_HASH_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl ContentHash {
    /// Hash a classpath entry, reusing a file fingerprint only when its
    /// status-change stamp was settled before the original read. Class
    /// directories always hash their classes and service descriptors.
    ///
    /// # Errors
    /// Returns an error reading the entry.
    pub fn of_classpath_entry_cached(path: &std::path::Path) -> std::io::Result<Self> {
        crate::cancellation::checkpoint();
        match std::fs::File::open(path) {
            Ok(mut file) if file.metadata()?.is_file() => Self::of_open_archive_cached(&mut file),
            Ok(_) => Self::of_unconfined_class_directory(path),
            Err(_) if path.is_dir() => Self::of_unconfined_class_directory(path),
            Err(error) => Err(error),
        }
    }

    /// Hash a request-derived classpath entry through authorized file and
    /// directory handles, sharing the archive fingerprint cache.
    ///
    /// # Errors
    /// Returns an error when the entry or its contents cannot be opened.
    pub fn of_authorized_classpath_entry_cached(path: &std::path::Path) -> std::io::Result<Self> {
        use crate::filesystem;
        crate::cancellation::checkpoint();
        match filesystem::open_read(path) {
            Ok(mut file) => Self::of_open_archive_cached(&mut file),
            Err(error) => {
                let is_directory = if filesystem::is_confined() {
                    filesystem::read_metadata(path).is_ok_and(|metadata| metadata.is_dir())
                } else {
                    path.is_dir()
                };
                if !is_directory {
                    return Err(error);
                }
                Self::walk_class_directory(path, filesystem::read_directory, filesystem::open_read)
                    .map(|(hash, _)| hash)
            }
        }
    }

    /// Hash an open archive, reusing a digest only for a settled, reliable
    /// file-status stamp. The classpath scan and binary readers share this
    /// bounded memo, keyed by the actual open file's identity.
    ///
    /// # Errors
    /// Returns an error reading the file or when its status changes during
    /// hashing.
    pub fn of_open_archive_cached(file: &mut std::fs::File) -> std::io::Result<Self> {
        use crate::archive_memo::ArchiveMemo;
        use std::{
            io,
            sync::{Arc, LazyLock},
        };
        type Digest = Result<ContentHash, Arc<io::Error>>;
        static HASHES: LazyLock<ArchiveMemo<FileStamp, Digest>> =
            LazyLock::new(|| ArchiveMemo::new(1024));
        let started = SystemTime::now();
        let stamp = FileStamp::of(&file.metadata()?);
        let mut hash_file = || {
            #[cfg(test)]
            ARCHIVE_HASH_READS.set(ARCHIVE_HASH_READS.get() + 1);
            let hash = Self::of_archive_reader(file)?;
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

    pub const UNKNOWN: Self = Self([0; 16]);

    #[inline]
    pub fn is_unknown(self) -> bool {
        self.0 == [0; 16]
    }

    pub fn of(content: &str) -> Self {
        Self::of_bytes(content.as_bytes())
    }

    /// The hash of `bytes`, which [`Self::of`] gives a text's UTF-8 bytes.
    pub fn of_bytes(bytes: &[u8]) -> Self {
        Self::from_xxh3_128(xxhash_rust::xxh3::xxh3_128(bytes))
    }

    /// Construct a content hash from an already streamed xxHash3 digest.
    pub const fn from_xxh3_128(digest: u128) -> Self {
        Self(digest.to_le_bytes())
    }

    /// Stream a file through the same hash as [Self::of_bytes].
    ///
    /// # Errors
    /// Returns the error opening or reading the file.
    pub fn of_file(path: &std::path::Path) -> std::io::Result<Self> {
        Self::of_open_file(&mut std::fs::File::open(path)?)
    }

    fn of_open_file(file: &mut std::fs::File) -> std::io::Result<Self> {
        let mut hasher = xxhash_rust::xxh3::Xxh3::new();
        std::io::copy(file, &mut hasher)?;
        Ok(Self::from_xxh3_128(hasher.digest128()))
    }

    /// The content hash of a classpath entry: an archive's, as
    /// [`Self::of_archive`] gives it, or for a directory of `.class` files
    /// each class and service descriptor's relative path and content hash
    /// in sorted order.
    ///
    /// A directory's own mtime moves only when an entry is added or removed,
    /// and its listing order differs between file systems, so neither can
    /// stand in for the classes it holds.
    ///
    /// # Errors
    /// Returns the error opening or reading the file or a class file.
    pub fn of_classpath_entry(path: &std::path::Path) -> std::io::Result<Self> {
        crate::cancellation::checkpoint();
        // A file is the common case, so it is read first with no `stat`: a
        // directory fails to open (Windows) or to read (`EISDIR`), and only
        // that failure asks the path whether it is a directory.
        match Self::of_archive(path) {
            Err(_) if path.is_dir() => Self::of_unconfined_class_directory(path),
            result => result,
        }
    }

    /// [`Self::of_archive`] for an archive already in memory as `bytes`.
    pub fn of_archive_bytes(bytes: &[u8]) -> Self {
        if is_jimage_magic(bytes) {
            return Self::of_bytes(bytes);
        }
        let tail = &bytes[bytes.len().saturating_sub(ARCHIVE_TAIL_LEN as usize)..];
        match central_directory(tail, bytes.len() as u64) {
            Some((start, size)) => Self::of_bytes(&bytes[start as usize..(start + size) as usize]),
            None => Self::of_bytes(bytes),
        }
    }

    /// The content hash of the file at `path`: for a ZIP archive the hash of
    /// its central directory, which names every entry with its size and CRC-32
    /// and so moves with any entry's content while reading a few kilobytes
    /// where the archive holds megabytes, and for any other file, such as a
    /// runtime image, the hash [`Self::of_file`] streams. A ZIP64 archive,
    /// whose central directory this does not locate, hashes as a whole file.
    ///
    /// # Errors
    /// Returns the error opening or reading the file.
    pub fn of_archive(path: &std::path::Path) -> std::io::Result<Self> {
        Self::of_archive_reader(&mut std::fs::File::open(path)?)
    }

    /// Hash an already opened archive, using the same identity as
    /// `of_archive`. The central directory is streamed so a claimed size
    /// never directly determines an allocation. The reader remains open.
    ///
    /// # Errors
    /// Returns a seek/read error or an unexpectedly truncated directory.
    pub fn of_archive_reader(
        reader: &mut (impl std::io::Read + std::io::Seek),
    ) -> std::io::Result<Self> {
        use std::io::{Read, SeekFrom};
        let range = Self::archive_byte_range(reader)?;
        let size = range.end - range.start;
        reader.seek(SeekFrom::Start(range.start))?;
        let mut hasher = xxhash_rust::xxh3::Xxh3::new();
        if std::io::copy(&mut reader.take(size), &mut hasher)? != size {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "archive changed while its content was hashed",
            ));
        }
        Ok(Self::from_xxh3_128(hasher.digest128()))
    }

    /// The bytes that identify an archive, including the entire file
    /// for ZIP64 or when there is no ordinary ZIP directory.
    ///
    /// # Errors
    /// Returns an error when the header or end record cannot be read.
    pub fn archive_byte_range(
        reader: &mut (impl std::io::Read + std::io::Seek),
    ) -> std::io::Result<std::ops::Range<u64>> {
        use std::io::SeekFrom;
        let len = reader.seek(SeekFrom::End(0))?;
        let mut magic = [0; 4];
        reader.seek(SeekFrom::Start(0))?;
        let jimage = if len >= magic.len() as u64 {
            reader.read_exact(&mut magic)?;
            is_jimage_magic(&magic)
        } else {
            false
        };
        let (start, size) = if jimage {
            (0, len)
        } else {
            let tail_len = len.min(ARCHIVE_TAIL_LEN);
            reader.seek(SeekFrom::Start(len - tail_len))?;
            let mut tail = vec![0; tail_len as usize];
            reader.read_exact(&mut tail)?;
            central_directory(&tail, len).unwrap_or((0, len))
        };
        Ok(start..start + size)
    }

    fn of_unconfined_class_directory(path: &std::path::Path) -> std::io::Result<Self> {
        Self::class_directory_snapshot(path).map(|(hash, _)| hash)
    }

    /// The content identity of a class directory and the hashes of its
    /// individual classes and direct service descriptors in relative-path
    /// order. A reader can verify a class against this snapshot without
    /// hashing the entire tree again.
    ///
    /// # Errors
    /// Returns an error when the tree or an indexed file cannot be read.
    pub fn class_directory_snapshot(
        path: &std::path::Path,
    ) -> std::io::Result<(Self, Vec<(String, Self)>)> {
        Self::walk_class_directory(path, Self::ordinary_class_entries, |path| {
            std::fs::File::open(path)
        })
    }

    /// The entries of `path`, listed outside a confined worker's grants.
    fn ordinary_class_entries(
        path: &std::path::Path,
    ) -> std::io::Result<Vec<crate::filesystem::DirectoryEntry>> {
        use crate::filesystem::{DirectoryEntry, EntryKind};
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

    /// Hash the classes and direct service descriptors under `path`, which
    /// `list` and `open` read. A directory that can't be listed fails the
    /// walk, so part of a tree never gets a content identity.
    fn walk_class_directory(
        path: &std::path::Path,
        list: impl Fn(&std::path::Path) -> std::io::Result<Vec<crate::filesystem::DirectoryEntry>>,
        open: impl Fn(&std::path::Path) -> std::io::Result<std::fs::File>,
    ) -> std::io::Result<(Self, Vec<(String, Self)>)> {
        use crate::filesystem::EntryKind;
        let mut entries = Vec::new();
        let mut stack = vec![(path.to_path_buf(), String::new())];
        while let Some((dir, prefix)) = stack.pop() {
            crate::cancellation::checkpoint();
            for entry in list(&dir)? {
                crate::cancellation::checkpoint();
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
                        entries.push((relative, Self::of_open_file(&mut open(&path)?)?));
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
        Ok((Self(hasher.digest128().to_le_bytes()), entries))
    }

    /// The hash its hexadecimal [`Display`](fmt::Display) form writes, or
    /// `None` for text that isn't 32 hexadecimal digits.
    pub fn from_hex(hex: &str) -> Option<Self> {
        if hex.len() != 32 {
            return None;
        }
        let mut bytes = [0u8; 16];
        for (i, byte) in bytes.iter_mut().enumerate() {
            let digits = hex.get(2 * i..2 * i + 2)?;
            // The number parser also takes a sign.
            if digits.starts_with('+') {
                return None;
            }
            *byte = u8::from_str_radix(digits, 16).ok()?;
        }
        Some(Self(bytes))
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0 {
            write!(f, "{:02x}", byte)?;
        }
        Ok(())
    }
}

impl Default for ContentHash {
    fn default() -> Self {
        Self::UNKNOWN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An archive of `entries` bytes of local data, then the central
    /// directory `directory` and the record that ends the archive, with
    /// `comment`.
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

    #[test]
    fn runtime_image_hash_includes_bytes_before_a_zip_like_tail() {
        for magic in [0xCAFE_DADAu32.to_be_bytes(), 0xCAFE_DADAu32.to_le_bytes()] {
            let mut prefix = magic.to_vec();
            prefix.extend(b"runtime image data");
            let bytes = archive(&prefix, b"directory", b"");
            let expected = ContentHash::of_bytes(&bytes);
            assert_eq!(ContentHash::of_archive_bytes(&bytes), expected);
            assert_eq!(
                ContentHash::of_archive_reader(&mut std::io::Cursor::new(bytes)).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn zip64_locator_requires_a_whole_file_hash_even_with_small_legacy_fields() {
        let local = b"local bytes";
        let directory = b"directory";
        for comment in [Vec::new(), vec![b'x'; usize::from(u16::MAX)]] {
            let mut bytes = archive(local, directory, &comment);
            let end = local.len() + directory.len();
            let mut extended = b"PK\x06\x06".to_vec();
            extended.extend(44u64.to_le_bytes());
            extended.extend(45u16.to_le_bytes());
            extended.extend(45u16.to_le_bytes());
            extended.extend([0; 8]); // disk numbers
            extended.extend(1u64.to_le_bytes());
            extended.extend(1u64.to_le_bytes());
            extended.extend((directory.len() as u64).to_le_bytes());
            extended.extend((local.len() as u64).to_le_bytes());
            extended.extend(b"PK\x06\x07");
            extended.extend(0u32.to_le_bytes());
            extended.extend((end as u64).to_le_bytes());
            extended.extend(1u32.to_le_bytes());
            bytes.splice(end..end, extended);
            let expected = ContentHash::of_bytes(&bytes);
            assert_eq!(ContentHash::of_archive_bytes(&bytes), expected);
            assert_eq!(
                ContentHash::of_archive_reader(&mut std::io::Cursor::new(bytes)).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn hashing_an_open_archive_matches_its_bytes() {
        let bytes = archive(b"entry", b"directory", b"comment");
        let expected = ContentHash::of_archive_bytes(&bytes);
        let mut open = std::io::Cursor::new(bytes);
        assert_eq!(ContentHash::of_archive_reader(&mut open).unwrap(), expected);
        let mut plain = std::io::Cursor::new(b"runtime image");
        assert_eq!(
            ContentHash::of_archive_reader(&mut plain).unwrap(),
            ContentHash::of_bytes(b"runtime image")
        );
    }

    #[cfg(unix)]
    #[test]
    fn settled_archive_digest_is_shared_by_the_scan_and_open_readers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settled.jar");
        std::fs::write(&path, b"a settled archive").unwrap();
        // A newly written file cannot yet use the settled-stamp cache.
        std::thread::sleep(FileStamp::SETTLE + std::time::Duration::from_millis(100));
        ARCHIVE_HASH_READS.set(0);
        let scanned = ContentHash::of_classpath_entry_cached(&path).unwrap();
        let mut open = std::fs::File::open(&path).unwrap();
        assert_eq!(
            ContentHash::of_open_archive_cached(&mut open).unwrap(),
            scanned
        );
        assert_eq!(
            ContentHash::of_classpath_entry_cached(&path).unwrap(),
            scanned
        );
        assert_eq!(ARCHIVE_HASH_READS.get(), 1);
    }

    #[test]
    fn cached_open_archive_hash_belongs_to_the_open_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib.jar");
        std::fs::write(&path, b"original").unwrap();
        let mut file = std::fs::File::open(&path).unwrap();
        let original = ContentHash::of_open_archive_cached(&mut file).unwrap();
        std::fs::rename(&path, dir.path().join("old.jar")).unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        assert_eq!(
            ContentHash::of_open_archive_cached(&mut file).unwrap(),
            original
        );
        assert_ne!(
            ContentHash::of_classpath_entry_cached(&path).unwrap(),
            original
        );
    }

    fn archive_hash(bytes: &[u8]) -> ContentHash {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib.jar");
        std::fs::write(&path, bytes).unwrap();
        ContentHash::of_classpath_entry(&path).unwrap()
    }

    /// An archive's key is its central directory, which holds each entry's
    /// size and CRC-32: the same directory under other local data, or a
    /// comment, keeps it, and another directory changes it.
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

    /// A file with no end-of-central-directory record, a runtime image for
    /// one, and an archive with a ZIP64 marker hash as whole files.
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

    #[test]
    fn file_id_construction() {
        let id = FileId::new(42);
        assert_eq!(id.index(), 42);
        assert!(id.is_valid());
    }

    #[test]
    fn file_id_invalid() {
        let id = FileId::INVALID;
        assert!(!id.is_valid());
        assert!(id.is_reserved());
        assert!(FileId::new(FileId::RESERVED_BIT).is_reserved());
        assert!(!FileId::new(FileId::RESERVED_BIT).is_valid());
        assert_eq!(FileId::try_new(FileId::RESERVED_BIT), None);
        assert_eq!(FileId::try_new(u32::MAX), None);
        assert_eq!(FileId::try_new(FileId::MAX_INDEX), Some(FileId::MAX));
        assert!(FileId::MAX.is_valid());
        assert!(!FileId::MAX.is_reserved());
    }

    #[test]
    fn content_hash_of() {
        let hash = ContentHash::of("hello world");
        assert!(!hash.is_unknown());
        assert_eq!(hash, ContentHash::of("hello world"));
        assert_ne!(hash, ContentHash::of("different"));
    }

    #[test]
    fn content_hash_unknown() {
        let hash = ContentHash::UNKNOWN;
        assert!(hash.is_unknown());
        assert_eq!(hash, ContentHash::default());
    }

    #[test]
    fn content_hash_different_strings() {
        let h1 = ContentHash::of("a");
        let h2 = ContentHash::of("b");
        assert_ne!(h1, h2);
    }

    #[test]
    fn a_hash_reads_back_from_hexadecimal_digits_alone() {
        let hash = ContentHash::of("hello world");
        assert_eq!(ContentHash::from_hex(&hash.to_string()), Some(hash));
        for text in ["+f".repeat(16), "0".repeat(31), "g".repeat(32)] {
            assert_eq!(ContentHash::from_hex(&text), None, "{text}");
        }
    }

    /// A change time past what a clock can hold has not settled.
    #[test]
    fn a_change_time_out_of_range_never_settles() {
        let stamp = |changed| FileStamp {
            size: 0,
            modified: SystemTime::UNIX_EPOCH,
            device: 0,
            inode: 0,
            changed,
        };
        let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(10);
        assert!(stamp((8, 0)).settled_before(now));
        assert!(!stamp((9, 0)).settled_before(now));
        assert!(!stamp((-1, 0)).settled_before(now));
        assert!(!stamp((i64::MAX, 0)).settled_before(now));
    }

    #[test]
    fn content_hash_empty_string() {
        let hash = ContentHash::of("");
        assert!(!hash.is_unknown());
    }
}
