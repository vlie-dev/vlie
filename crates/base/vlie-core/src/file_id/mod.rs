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

impl ContentHash {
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

    /// [`Self::of_archive_bytes`] for an archive already in memory as `bytes`.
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

    /// Hash an already opened archive. The central directory is streamed so a
    /// claimed size never directly determines an allocation. The reader
    /// remains open.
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
