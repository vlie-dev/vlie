// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A JDK runtime image, `lib/modules`, in jimage format 1.0 or 1.1
//! (ADR-0792, REQ-9470).
//!
//! An image starts with a header of seven 32-bit words in the byte order of
//! the platform that wrote it: the magic `0xCAFEDADA`, the version as
//! `major << 16 | minor`, flags, the resource count, the table length, and
//! the sizes of the location and string sections. The redirect and offset
//! tables follow, a word per table slot each, then the locations, then the
//! strings, and the resource data starts where the strings end.
//!
//! A location is a stream of attributes, each a byte holding the kind in its
//! top five bits and the value's length less one in its low three, then the
//! value in big-endian order; a byte below 8 ends the stream. The module,
//! parent, base and extension attributes are offsets into the strings, and
//! the full name is `/<module>/<parent>/<base>.<extension>`. Format 1.1 adds
//! a preview-flags attribute and places the preview version of a class under
//! `/<module>/META-INF/preview/`, which javac reads only under
//! `--enable-preview`, so this reader lists none of those resources.
//!
//! The reader reads the index once per image file and keeps each resource's
//! location by name, so a lookup needs neither the redirect table nor the
//! name hash, and reads a resource's bytes from the file at its offset.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

#[cfg(test)]
use crate::verified::IO_CHUNK_BYTES;
use crate::verified::{BlockDigests, read_resource};
use parking_lot::Mutex;
use vlie_core::{ContentHash, FileStamp};

const MAGIC: u32 = 0xCAFE_DADA;
const MAJOR_VERSION: u16 = 1;
/// The newest minor version of [`MAJOR_VERSION`] this reader knows: 1.1,
/// which JDK 27 writes (JDK-8377070).
const MAX_MINOR_VERSION: u16 = 1;
const HEADER_SIZE: u64 = 7 * 4;
/// Bound memory even for sparse images with huge declared index sections.
const MAX_INDEX_BYTES: u64 = 64 << 20;
const MAX_RESOURCES: u64 = 1 << 20;
/// Bound the expanded names even when many locations share long strings.
const MAX_NAME_BYTES: usize = 64 << 20;
const MAX_RESOURCE_BYTES: u64 = 64 << 20;
const OPENED_LIMIT: usize = 16;
const ATTRIBUTE_MODULE: u8 = 1;
const ATTRIBUTE_PARENT: u8 = 2;
const ATTRIBUTE_BASE: u8 = 3;
const ATTRIBUTE_EXTENSION: u8 = 4;
const ATTRIBUTE_OFFSET: u8 = 5;
const ATTRIBUTE_COMPRESSED: u8 = 6;
const ATTRIBUTE_UNCOMPRESSED: u8 = 7;
const ATTRIBUTE_PREVIEW_FLAGS: u8 = 8;
const ATTRIBUTE_COUNT: usize = 9;

/// Preview-flags bits that mark a location in the preview namespace, or
/// one that only preview resources create.
const PREVIEW_VERSION_OR_ONLY: u64 = 0x2 | 0x4;
const PREVIEW_PARENT: &str = "META-INF/preview";

/// Why a runtime image, or one of its resources, can't be read.
#[derive(Debug, thiserror::Error)]
pub enum JImageError {
    /// The file couldn't be opened or read.
    #[error("the runtime image can't be read")]
    Io(#[from] std::io::Error),
    /// The file doesn't start with the jimage magic.
    #[error("the file isn't a jimage runtime image")]
    NotAnImage,
    /// The image is in a format version this reader doesn't know.
    #[error("the runtime image is in jimage format {major}.{minor}, which Vlie doesn't read")]
    UnsupportedVersion {
        /// The major version the header states.
        major: u16,
        /// The minor version the header states.
        minor: u16,
    },
    /// The header or the index contradicts itself or the file's size.
    #[error("the runtime image's index is malformed: {0}")]
    Malformed(&'static str),
    /// The image stores the resource compressed, as `jlink --compress`
    /// writes it.
    #[error("the runtime image stores `{0}` compressed, which Vlie doesn't read")]
    Compressed(Box<str>),
    /// The image holds no resource of that name outside the preview
    /// namespace.
    #[error("the runtime image holds no resource `{0}`")]
    NotFound(Box<str>),
}

/// Where one resource's bytes lie, relative to the start of the data.
#[derive(Clone, Copy, Debug)]
struct Location {
    offset: u64,
    compressed: u64,
    uncompressed: u64,
}

/// A runtime image's index: every resource outside the preview namespace,
/// by full name.
#[derive(Debug)]
pub(crate) struct JImage {
    file: File,
    stamp: Stamp,
    identity: ContentHash,
    // Repeated reads by the same stale session may use the observed
    // image. Only the actual identity can authorize cache writes.
    requested: [u8; 16],
    /// Present when the open file had no settled, reliable change stamp.
    block_digests: Option<BlockDigests>,
    /// The file offset where the resource data starts.
    data_start: u64,
    file_len: u64,
    /// Sorted by name, for a binary search.
    resources: Vec<(Box<str>, Location)>,
}

/// The open file's length, modification time and reliable change stamp,
/// if the platform supplies one.
type Stamp = (u64, Option<SystemTime>, Option<FileStamp>);

#[cfg(test)]
thread_local! {
    static FORCE_UNRELIABLE_STAMP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn stamp(meta: &std::fs::Metadata) -> Stamp {
    #[cfg(test)]
    if FORCE_UNRELIABLE_STAMP.get() {
        return (meta.len(), meta.modified().ok(), None);
    }
    (meta.len(), meta.modified().ok(), FileStamp::of(meta))
}

/// The recently read images, by path and stamp, most recent first.
#[derive(Default)]
struct Opened {
    entries: Vec<(PathBuf, Stamp, Arc<JImage>)>,
}

impl Opened {
    fn get(&mut self, path: &Path, stamp: &Stamp) -> Option<Arc<JImage>> {
        let at = self
            .entries
            .iter()
            .position(|(p, seen, _)| p == path && seen == stamp)?;
        let entry = self.entries.remove(at);
        let image = Arc::clone(&entry.2);
        self.entries.insert(0, entry);
        Some(image)
    }

    fn insert(&mut self, path: PathBuf, stamp: Stamp, image: Arc<JImage>) {
        self.entries.retain(|(p, _, _)| *p != path);
        self.entries.insert(0, (path, stamp, image));
        self.entries.truncate(OPENED_LIMIT);
    }
}

/// Shared by analysis threads. Only cache lookup and publication hold the
/// lock; reading the index is independent of every other image.
static OPENED: Mutex<Opened> = Mutex::new(Opened {
    entries: Vec::new(),
});

impl JImage {
    /// The index of the image at `path`, shared while its version is cached.
    pub(crate) fn open(path: &Path) -> Result<Arc<Self>, JImageError> {
        Self::open_for_hash(path, [0; 16])
    }

    /// Select an image by the requested classpath identity and the path stamp.
    /// A caller with no digest needs a current read unless the cached image
    /// was opened under a settled, reliable stamp.
    pub(crate) fn open_for_hash(path: &Path, expected: [u8; 16]) -> Result<Arc<Self>, JImageError> {
        let seen = stamp(&std::fs::metadata(path)?);
        if let Some(image) = OPENED.lock().get(path, &seen)
            && (if expected == [0; 16] {
                // An unsettled or unreliable stamp can never certify a
                // fresh path lookup, even after time has passed.
                image.block_digests.is_none()
            } else {
                image.identity.as_bytes() == &expected
                    || image.requested == expected
                    || image.block_digests.is_none()
            })
        {
            return Ok(image);
        }
        let image = Arc::new(Self::read_index(File::open(path)?, expected)?);
        OPENED
            .lock()
            .insert(path.to_path_buf(), image.stamp.clone(), image.clone());
        Ok(image)
    }

    /// The digest of the image whose open handle supplies its resources.
    pub(crate) fn identity(&self) -> ContentHash {
        self.identity
    }

    fn read_index(mut file: File, requested: [u8; 16]) -> Result<Self, JImageError> {
        let started = SystemTime::now();
        let seen = stamp(&file.metadata()?);
        let file_len = seen.0;
        let mut header = [0u8; HEADER_SIZE as usize];
        read_resource(&file, 0, &mut header).map_err(|_| JImageError::NotAnImage)?;
        let word = |i: usize, big_endian: bool| {
            let bytes = [
                header[i * 4],
                header[i * 4 + 1],
                header[i * 4 + 2],
                header[i * 4 + 3],
            ];
            if big_endian {
                u32::from_be_bytes(bytes)
            } else {
                u32::from_le_bytes(bytes)
            }
        };
        let big_endian = if word(0, false) == MAGIC {
            false
        } else if word(0, true) == MAGIC {
            true
        } else {
            return Err(JImageError::NotAnImage);
        };
        let version = word(1, big_endian);
        let (major, minor) = ((version >> 16) as u16, (version & 0xFFFF) as u16);
        if major != MAJOR_VERSION || minor > MAX_MINOR_VERSION {
            return Err(JImageError::UnsupportedVersion { major, minor });
        }
        let resource_count = u64::from(word(3, big_endian));
        let table_length = u64::from(word(4, big_endian));
        if resource_count > table_length || table_length > MAX_RESOURCES {
            return Err(JImageError::Malformed(
                "the resource table exceeds its bounds",
            ));
        }
        let locations_size = u64::from(word(5, big_endian));
        let strings_size = u64::from(word(6, big_endian));
        let index_size = HEADER_SIZE + table_length * 8 + locations_size + strings_size;
        if index_size > MAX_INDEX_BYTES {
            return Err(JImageError::Malformed("the index exceeds the size limit"));
        }
        if index_size > file_len {
            return Err(JImageError::Malformed(
                "the index runs past the end of the file",
            ));
        }
        let index_len = usize::try_from(index_size - HEADER_SIZE)
            .map_err(|_| JImageError::Malformed("the index doesn't fit in memory"))?;
        let (identity, block_digests) =
            if seen.2.as_ref().is_some_and(|s| s.settled_before(started)) {
                (vlie_runtime::hash_open_archive_cached(&mut file)?, None)
            } else {
                let (identity, digests) = BlockDigests::capture(&file, file_len, 0..file_len)?;
                // The sizes above were checked before the potentially long hash.
                // Verify those header bytes against the same content snapshot.
                let mut verified_header = [0; HEADER_SIZE as usize];
                digests.read(&file, 0, &mut verified_header)?;
                if verified_header != header {
                    return Err(JImageError::Malformed(
                        "the image changed while its header was read",
                    ));
                }
                (identity, Some(digests))
            };
        let mut index = vec![0u8; index_len];
        read_image_bytes(&file, block_digests.as_ref(), HEADER_SIZE, &mut index)?;

        let table_length = usize::try_from(table_length)
            .map_err(|_| JImageError::Malformed("the table doesn't fit in memory"))?;
        let offsets_start = table_length * 4;
        let locations_start = offsets_start + table_length * 4;
        let strings_start = locations_start + locations_size as usize;
        let offsets = &index[offsets_start..locations_start];
        let locations = &index[locations_start..strings_start];
        let strings = &index[strings_start..];

        let mut resources = Vec::with_capacity(resource_count as usize);
        let mut remaining_resources = resource_count;
        let mut remaining_names = MAX_NAME_BYTES;
        for &slot in offsets.as_chunks::<4>().0 {
            let at = if big_endian {
                u32::from_be_bytes(slot)
            } else {
                u32::from_le_bytes(slot)
            };
            // Zero is the unused slot in a jimage offset table.
            if at == 0 {
                continue;
            }
            remaining_resources =
                remaining_resources
                    .checked_sub(1)
                    .ok_or(JImageError::Malformed(
                        "the resource count disagrees with the offset table",
                    ))?;
            let attributes = decode_location(locations, at as usize)?;
            if attributes[usize::from(ATTRIBUTE_PREVIEW_FLAGS)] & PREVIEW_VERSION_OR_ONLY != 0 {
                continue;
            }
            let module = string(
                strings,
                attributes[usize::from(ATTRIBUTE_MODULE)],
                &mut remaining_names,
            )?;
            let parent = string(
                strings,
                attributes[usize::from(ATTRIBUTE_PARENT)],
                &mut remaining_names,
            )?;
            if !module.is_empty()
                && (parent == PREVIEW_PARENT
                    || parent
                        .strip_prefix(PREVIEW_PARENT)
                        .is_some_and(|rest| rest.starts_with('/')))
            {
                continue;
            }
            let base = string(
                strings,
                attributes[usize::from(ATTRIBUTE_BASE)],
                &mut remaining_names,
            )?;
            let extension = string(
                strings,
                attributes[usize::from(ATTRIBUTE_EXTENSION)],
                &mut remaining_names,
            )?;
            let mut name = String::with_capacity(
                module.len() + parent.len() + base.len() + extension.len() + 4,
            );
            if !module.is_empty() {
                name.push('/');
                name.push_str(module);
                name.push('/');
            }
            if !parent.is_empty() {
                name.push_str(parent);
                name.push('/');
            }
            name.push_str(base);
            if !extension.is_empty() {
                name.push('.');
                name.push_str(extension);
            }
            resources.push((
                name.into_boxed_str(),
                Location {
                    offset: attributes[usize::from(ATTRIBUTE_OFFSET)],
                    compressed: attributes[usize::from(ATTRIBUTE_COMPRESSED)],
                    uncompressed: attributes[usize::from(ATTRIBUTE_UNCOMPRESSED)],
                },
            ));
        }
        if remaining_resources != 0 {
            return Err(JImageError::Malformed(
                "the resource count disagrees with the offset table",
            ));
        }
        resources.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        if resources.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(JImageError::Malformed("the image repeats a resource name"));
        }
        if stamp(&file.metadata()?) != seen {
            return Err(JImageError::Malformed(
                "the image changed while its index was read",
            ));
        }
        Ok(Self {
            file,
            stamp: seen,
            identity,
            requested,
            block_digests,
            data_start: index_size,
            file_len,
            resources,
        })
    }

    /// The full name of every resource outside the preview namespace, such
    /// as `/java.base/java/lang/Object.class`, in name order.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.resources.iter().map(|(name, _)| &**name)
    }

    /// The bytes of the resource whose full name is `name`.
    pub(crate) fn read(&self, name: &str) -> Result<Vec<u8>, JImageError> {
        let location = self
            .resources
            .binary_search_by(|(n, _)| (**n).cmp(name))
            .map(|i| self.resources[i].1)
            .map_err(|_| JImageError::NotFound(name.into()))?;
        if location.compressed != 0 {
            return Err(JImageError::Compressed(name.into()));
        }
        let start = self
            .data_start
            .checked_add(location.offset)
            .filter(|start| {
                start
                    .checked_add(location.uncompressed)
                    .is_some_and(|end| end <= self.file_len)
            })
            .ok_or(JImageError::Malformed(
                "a resource runs past the end of the file",
            ))?;
        if location.uncompressed > MAX_RESOURCE_BYTES {
            return Err(JImageError::Malformed("a resource exceeds the size limit"));
        }
        let len = usize::try_from(location.uncompressed)
            .map_err(|_| JImageError::Malformed("a resource doesn't fit in memory"))?;
        let mut bytes = vec![0u8; len];
        if stamp(&self.file.metadata()?) != self.stamp {
            return Err(JImageError::Malformed("the open image changed"));
        }
        read_image_bytes(&self.file, self.block_digests.as_ref(), start, &mut bytes)?;
        if stamp(&self.file.metadata()?) != self.stamp {
            return Err(JImageError::Malformed("the open image changed"));
        }
        Ok(bytes)
    }
}

fn read_image_bytes(
    file: &File,
    block_digests: Option<&BlockDigests>,
    offset: u64,
    bytes: &mut [u8],
) -> Result<(), JImageError> {
    match block_digests {
        Some(digests) => Ok(digests.read(file, offset, bytes)?),
        None => Ok(read_resource(file, offset, bytes)?),
    }
}

/// The attribute values of the location at `at`, by kind, 0 where absent.
fn decode_location(locations: &[u8], at: usize) -> Result<[u64; ATTRIBUTE_COUNT], JImageError> {
    let mut attributes = [0u64; ATTRIBUTE_COUNT];
    let mut i = at;
    let mut seen = [false; ATTRIBUTE_COUNT];
    loop {
        let Some(&byte) = locations.get(i) else {
            return Err(JImageError::Malformed("a location runs past its section"));
        };
        i += 1;
        if byte < 8 {
            return Ok(attributes);
        }
        let kind = usize::from(byte >> 3);
        let len = usize::from(byte & 7) + 1;
        let value = locations
            .get(i..i + len)
            .ok_or(JImageError::Malformed("a location runs past its section"))?;
        let slot = attributes.get_mut(kind).ok_or(JImageError::Malformed(
            "a location has an unknown attribute",
        ))?;
        if std::mem::replace(&mut seen[kind], true) {
            return Err(JImageError::Malformed("a location repeats an attribute"));
        }
        *slot = value.iter().fold(0, |v, &b| (v << 8) | u64::from(b));
        i += len;
    }
}

/// The NUL-terminated string at `offset` in the strings section.
fn string<'a>(
    strings: &'a [u8],
    offset: u64,
    remaining: &mut usize,
) -> Result<&'a str, JImageError> {
    let tail = usize::try_from(offset)
        .ok()
        .and_then(|offset| strings.get(offset..))
        .ok_or(JImageError::Malformed(
            "a string offset runs past its section",
        ))?;
    let end = tail
        .iter()
        .take(remaining.saturating_add(1))
        .position(|&b| b == 0)
        .ok_or(JImageError::Malformed(
            "a string has no terminator within the name budget",
        ))?;
    *remaining -= end;
    std::str::from_utf8(&tail[..end]).map_err(|_| JImageError::Malformed("a name isn't UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_location_cannot_repeat_an_attribute() {
        assert!(decode_location(&[8, 1, 8, 2, 0], 0).is_err());
        assert!(decode_location(&[8, 0, 8, 0, 0], 0).is_err());
        assert_eq!(decode_location(&[8, 1, 16, 2, 0], 0).unwrap()[2], 2);
    }

    /// One uncompressed class resource, using a single offset-table slot.
    fn single_resource_image(bytes: &[u8], big_endian: bool) -> Vec<u8> {
        let locations = [0, 8, 1, 24, 3, 32, 5, 56, bytes.len() as u8, 0];
        let strings = b"\0m\0A\0class\0";
        let mut image = Vec::new();
        for word in [
            MAGIC,
            1 << 16,
            0,
            1,
            1,
            locations.len() as u32,
            strings.len() as u32,
            0,
            1,
        ] {
            image.extend_from_slice(&if big_endian {
                word.to_be_bytes()
            } else {
                word.to_le_bytes()
            });
        }
        image.extend_from_slice(&locations);
        image.extend_from_slice(strings);
        image.extend_from_slice(bytes);
        image
    }

    fn rewrite_image(path: &Path, bytes: &[u8]) {
        use std::io::Write;
        let modified = std::fs::metadata(path).unwrap().modified().unwrap();
        let mut file = File::options()
            .write(true)
            .truncate(true)
            .open(path)
            .unwrap();
        file.write_all(bytes).unwrap();
        file.set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
    }

    #[test]
    fn untrusted_stamp_cannot_admit_changed_resource_bytes() {
        FORCE_UNRELIABLE_STAMP.set(true);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules");
        let old = single_resource_image(b"old!", false);
        std::fs::write(&path, &old).unwrap();
        let image = JImage::open_for_hash(&path, *ContentHash::of_bytes(&old).as_bytes()).unwrap();
        assert_eq!(image.read("/m/A.class").unwrap(), b"old!");
        rewrite_image(&path, &single_resource_image(b"new!", false));
        assert!(image.read("/m/A.class").is_err());
        FORCE_UNRELIABLE_STAMP.set(false);
    }

    #[test]
    fn stale_image_request_reuses_the_observed_image() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules");
        let bytes = single_resource_image(b"current", false);
        std::fs::write(&path, &bytes).unwrap();
        let stale = [3; 16];
        let first = JImage::open_for_hash(&path, stale).unwrap();
        let again = JImage::open_for_hash(&path, stale).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert_ne!(again.identity().as_bytes(), &stale);
        assert_eq!(again.read("/m/A.class").unwrap(), b"current");
    }

    #[test]
    fn untrusted_stamp_with_no_expected_hash_observes_current_image() {
        FORCE_UNRELIABLE_STAMP.set(true);
        for big_endian in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("modules");
            let old = single_resource_image(b"old!", big_endian);
            std::fs::write(&path, &old).unwrap();
            let image = JImage::open(&path).unwrap();
            let new = single_resource_image(b"new!", big_endian);
            rewrite_image(&path, &new);
            let current = JImage::open(&path).unwrap();
            assert_ne!(image.identity(), current.identity());
            assert_eq!(current.identity(), ContentHash::of_bytes(&new));
            assert_eq!(current.read("/m/A.class").unwrap(), b"new!");
        }
        FORCE_UNRELIABLE_STAMP.set(false);
    }

    #[test]
    fn image_rejects_resource_count_disagreement_and_duplicate_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules");
        let valid = single_resource_image(b"old!", false);
        let mut too_many = valid.clone();
        too_many[12..16].copy_from_slice(&0u32.to_le_bytes());
        std::fs::write(&path, too_many).unwrap();
        let too_many_rejected = JImage::open(&path).is_err();

        let mut duplicate = valid;
        duplicate[12..16].copy_from_slice(&2u32.to_le_bytes());
        duplicate[16..20].copy_from_slice(&2u32.to_le_bytes());
        // Two redirect slots, then two offsets naming the same location.
        duplicate.splice(32..32, 0u32.to_le_bytes());
        duplicate.splice(40..40, 1u32.to_le_bytes());
        std::fs::write(&path, &duplicate).unwrap();
        let duplicate_rejected = JImage::open(&path).is_err();

        // The header instead claims the second slot is another resource.
        duplicate[40..44].copy_from_slice(&0u32.to_le_bytes());
        std::fs::write(&path, &duplicate).unwrap();
        let too_few_rejected = JImage::open(&path).is_err();
        assert_eq!(
            [too_many_rejected, duplicate_rejected, too_few_rejected],
            [true; 3]
        );
    }

    #[test]
    fn verified_image_ranges_cross_block_boundaries() {
        use std::io::{Seek, SeekFrom, Write};
        let mut file = tempfile::tempfile().unwrap();
        let bytes: Vec<u8> = (0..IO_CHUNK_BYTES * 2 + 17)
            .map(|i| (i % 251) as u8)
            .collect();
        file.write_all(&bytes).unwrap();
        let (identity, digests) =
            BlockDigests::capture(&file, bytes.len() as u64, 0..bytes.len() as u64).unwrap();
        assert_eq!(identity, ContentHash::of_bytes(&bytes));
        let start = IO_CHUNK_BYTES - 3;
        let mut read = [0; 11];
        digests.read(&file, start as u64, &mut read).unwrap();
        assert_eq!(&read, &bytes[start..start + read.len()]);
        // A changed byte outside the requested range in its second block
        // must still refuse that block. The third block is unaffected.
        file.seek(SeekFrom::Start(IO_CHUNK_BYTES as u64 + 20))
            .unwrap();
        file.write_all(&[255]).unwrap();
        assert!(digests.read(&file, start as u64, &mut read).is_err());
        digests
            .read(&file, (2 * IO_CHUNK_BYTES) as u64, &mut read)
            .unwrap();
        assert_eq!(
            &read,
            &bytes[2 * IO_CHUNK_BYTES..2 * IO_CHUNK_BYTES + read.len()]
        );
    }

    #[test]
    fn an_open_image_never_reads_a_replacement_files_resources() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules");
        std::fs::write(&path, b"old!").unwrap();
        let file = File::open(&path).unwrap();
        let image = JImage {
            stamp: stamp(&file.metadata().unwrap()),
            file,
            identity: ContentHash::of_bytes(b"old!"),
            requested: [0; 16],
            block_digests: None,
            data_start: 0,
            file_len: 4,
            resources: vec![(
                "/A.class".into(),
                Location {
                    offset: 0,
                    compressed: 0,
                    uncompressed: 4,
                },
            )],
        };
        std::fs::rename(&path, dir.path().join("old-modules")).unwrap();
        std::fs::write(&path, b"new!").unwrap();
        match image.read("/A.class") {
            Ok(bytes) => assert_eq!(bytes, b"old!"),
            Err(JImageError::Malformed("the open image changed")) => {}
            Err(other) => panic!("unexpected image error: {other}"),
        }
    }

    #[test]
    fn recent_image_indexes_have_a_bound() {
        let mut opened = Opened::default();
        let stamp = (0, None, None);
        let image = Arc::new(JImage {
            file: tempfile::tempfile().unwrap(),
            stamp: stamp.clone(),
            identity: ContentHash::UNKNOWN,
            requested: [0; 16],
            block_digests: None,
            data_start: 0,
            file_len: 0,
            resources: Vec::new(),
        });
        for i in 0..OPENED_LIMIT {
            opened.insert(PathBuf::from(i.to_string()), stamp.clone(), image.clone());
        }
        assert!(opened.get(Path::new("0"), &stamp).is_some());
        // A stamp mismatch must not refresh the oldest image.
        assert!(opened.get(Path::new("1"), &(1, None, None)).is_none());
        opened.insert(PathBuf::from("new"), stamp.clone(), image);
        assert_eq!(opened.entries.len(), OPENED_LIMIT);
        assert!(opened.get(Path::new("0"), &stamp).is_some());
        assert!(opened.get(Path::new("1"), &stamp).is_none());
    }
}
