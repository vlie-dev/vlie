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

use crate::verified::{BlockDigests, read_resource};
use parking_lot::Mutex;
use vlie_core::{ContentHash, FileStamp};

pub const MAGIC: u32 = 0xCAFE_DADA;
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
pub const OPENED_LIMIT: usize = 16;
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
pub struct JImage {
    file: File,
    stamp: Stamp,
    stamps: &'static dyn StampSource,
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
pub type Stamp = (u64, Option<SystemTime>, Option<FileStamp>);

/// Port supplying filesystem change stamps for runtime images.
pub trait StampSource: std::any::Any + Send + Sync + std::fmt::Debug {
    /// Extract the change stamp for an open image's metadata.
    fn stamp(&self, meta: &std::fs::Metadata) -> Stamp;
}

/// Default OS filesystem stamp source.
#[derive(Debug)]
struct OsStampSource;

static OS_STAMP_SOURCE: OsStampSource = OsStampSource;

impl StampSource for OsStampSource {
    fn stamp(&self, meta: &std::fs::Metadata) -> Stamp {
        (meta.len(), meta.modified().ok(), FileStamp::of(meta))
    }
}

type StampProviderKey = (std::any::TypeId, usize);

fn provider_key(stamps: &'static dyn StampSource) -> StampProviderKey {
    (stamps.type_id(), std::ptr::from_ref(stamps).addr())
}

/// The recently read images, by path, stamp provider, and stamp, most recent first.
#[derive(Default)]
pub struct Opened {
    entries: Vec<(PathBuf, StampProviderKey, Stamp, Arc<JImage>)>,
}

impl Opened {
    /// Number of recent image entries retained.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no recent image entries are retained.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Read and promote an image matching the supplied OS stamp.
    pub fn get(&mut self, path: &Path, stamp: &Stamp) -> Option<Arc<JImage>> {
        self.get_with_stamp(path, stamp, &OS_STAMP_SOURCE)
    }

    /// Read and promote an image matching the supplied stamp and [`StampSource`].
    pub fn get_with_stamp(
        &mut self,
        path: &Path,
        stamp: &Stamp,
        stamps: &'static dyn StampSource,
    ) -> Option<Arc<JImage>> {
        let key = provider_key(stamps);
        let at = self
            .entries
            .iter()
            .position(|(p, k, seen, _)| p == path && *k == key && seen == stamp)?;
        let entry = self.entries.remove(at);
        let image = Arc::clone(&entry.3);
        self.entries.insert(0, entry);
        Some(image)
    }

    /// Publish an image under its path, stamp provider, and stamp.
    pub fn insert(&mut self, path: PathBuf, stamp: Stamp, image: Arc<JImage>) {
        let key = provider_key(image.stamps);
        self.entries.retain(|(p, k, _, _)| *p != path || *k != key);
        self.entries.insert(0, (path, key, stamp, image));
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
    pub fn open(path: &Path) -> Result<Arc<Self>, JImageError> {
        Self::open_for_hash(path, [0; 16])
    }

    /// Select an image by the requested classpath identity and the path stamp.
    /// A caller with no digest needs a current read unless the cached image
    /// was opened under a settled, reliable stamp.
    pub fn open_for_hash(path: &Path, expected: [u8; 16]) -> Result<Arc<Self>, JImageError> {
        Self::open_for_hash_with_stamp(path, expected, &OS_STAMP_SOURCE)
    }

    /// Open a runtime image using an explicit [`StampSource`] port.
    pub fn open_for_hash_with_stamp(
        path: &Path,
        expected: [u8; 16],
        stamps: &'static dyn StampSource,
    ) -> Result<Arc<Self>, JImageError> {
        let seen = stamps.stamp(&std::fs::metadata(path)?);
        if let Some(image) = OPENED.lock().get_with_stamp(path, &seen, stamps)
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
        let image = Arc::new(Self::read_index(File::open(path)?, expected, stamps)?);
        OPENED
            .lock()
            .insert(path.to_path_buf(), image.stamp.clone(), image.clone());
        Ok(image)
    }

    /// The digest of the image whose open handle supplies its resources.
    pub fn identity(&self) -> ContentHash {
        self.identity
    }

    fn read_index(
        mut file: File,
        requested: [u8; 16],
        stamps: &'static dyn StampSource,
    ) -> Result<Self, JImageError> {
        let started = SystemTime::now();
        let seen = stamps.stamp(&file.metadata()?);
        let file_len = seen.0;
        let mut header = [0u8; HEADER_SIZE as usize];
        read_resource(&file, 0, &mut header).map_err(|error| {
            if error.kind() == std::io::ErrorKind::UnexpectedEof {
                JImageError::NotAnImage
            } else {
                JImageError::Io(error)
            }
        })?;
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
        if stamps.stamp(&file.metadata()?) != seen {
            return Err(JImageError::Malformed(
                "the image changed while its index was read",
            ));
        }
        Ok(Self {
            file,
            stamp: seen,
            stamps,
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
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.resources.iter().map(|(name, _)| &**name)
    }

    /// The bytes of the resource whose full name is `name`.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, JImageError> {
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
        if self.stamps.stamp(&self.file.metadata()?) != self.stamp {
            return Err(JImageError::Malformed("the open image changed"));
        }
        read_image_bytes(&self.file, self.block_digests.as_ref(), start, &mut bytes)?;
        if self.stamps.stamp(&self.file.metadata()?) != self.stamp {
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
pub fn decode_location(locations: &[u8], at: usize) -> Result<[u64; ATTRIBUTE_COUNT], JImageError> {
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
