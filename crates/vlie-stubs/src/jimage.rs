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
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use parking_lot::Mutex;
use rustc_hash::{FxBuildHasher, FxHashMap};

const MAGIC: u32 = 0xCAFE_DADA;
const MAJOR_VERSION: u16 = 1;
/// The newest minor version of [`MAJOR_VERSION`] this reader knows: 1.1,
/// which JDK 27 writes (JDK-8377070).
const MAX_MINOR_VERSION: u16 = 1;
const HEADER_SIZE: u64 = 7 * 4;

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
    path: PathBuf,
    /// The file offset where the resource data starts.
    data_start: u64,
    file_len: u64,
    /// Sorted by name, for a binary search.
    resources: Vec<(Box<str>, Location)>,
}

/// What decides an image file's index: its path, size and modification
/// time, so a JDK updated in place is read again.
type Stamp = (u64, Option<SystemTime>);

/// The images read so far, each with the stamp it was read at.
type Opened = FxHashMap<PathBuf, (Stamp, Arc<JImage>)>;

/// Each image read in this process, by path. A `Mutex` makes it safe to
/// share across the analysis threads; nothing in it reads a Salsa input.
static OPENED: Mutex<Opened> = Mutex::new(FxHashMap::with_hasher(FxBuildHasher));

impl JImage {
    /// The index of the image at `path`, read once per file version.
    pub(crate) fn open(path: &Path) -> Result<Arc<Self>, JImageError> {
        let meta = std::fs::metadata(path)?;
        let stamp = (meta.len(), meta.modified().ok());
        {
            let opened = OPENED.lock();
            if let Some((seen, image)) = opened.get(path)
                && *seen == stamp
            {
                return Ok(Arc::clone(image));
            }
        }
        let mut file = File::open(path)?;
        let image = Arc::new(Self::read_index(path, &mut file, meta.len())?);
        OPENED
            .lock()
            .insert(path.to_path_buf(), (stamp, Arc::clone(&image)));
        Ok(image)
    }

    fn read_index(path: &Path, file: &mut File, file_len: u64) -> Result<Self, JImageError> {
        let mut header = [0u8; HEADER_SIZE as usize];
        file.read_exact(&mut header)
            .map_err(|_| JImageError::NotAnImage)?;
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
        let table_length = u64::from(word(4, big_endian));
        let locations_size = u64::from(word(5, big_endian));
        let strings_size = u64::from(word(6, big_endian));
        let index_size = HEADER_SIZE + table_length * 8 + locations_size + strings_size;
        if index_size > file_len {
            return Err(JImageError::Malformed(
                "the index runs past the end of the file",
            ));
        }
        let index_len = usize::try_from(index_size - HEADER_SIZE)
            .map_err(|_| JImageError::Malformed("the index doesn't fit in memory"))?;
        let mut index = vec![0u8; index_len];
        file.read_exact(&mut index)?;

        let table_length = usize::try_from(table_length)
            .map_err(|_| JImageError::Malformed("the table doesn't fit in memory"))?;
        let offsets_start = table_length * 4;
        let locations_start = offsets_start + table_length * 4;
        let strings_start = locations_start + locations_size as usize;
        let offsets = &index[offsets_start..locations_start];
        let locations = &index[locations_start..strings_start];
        let strings = &index[strings_start..];

        let mut resources = Vec::with_capacity(table_length);
        for &slot in offsets.as_chunks::<4>().0 {
            let at = if big_endian {
                u32::from_be_bytes(slot)
            } else {
                u32::from_le_bytes(slot)
            };
            let attributes = decode_location(locations, at as usize)?;
            if attributes[usize::from(ATTRIBUTE_PREVIEW_FLAGS)] & PREVIEW_VERSION_OR_ONLY != 0 {
                continue;
            }
            let module = string(strings, attributes[usize::from(ATTRIBUTE_MODULE)])?;
            let parent = string(strings, attributes[usize::from(ATTRIBUTE_PARENT)])?;
            if !module.is_empty()
                && (parent == PREVIEW_PARENT
                    || parent
                        .strip_prefix(PREVIEW_PARENT)
                        .is_some_and(|rest| rest.starts_with('/')))
            {
                continue;
            }
            let base = string(strings, attributes[usize::from(ATTRIBUTE_BASE)])?;
            let extension = string(strings, attributes[usize::from(ATTRIBUTE_EXTENSION)])?;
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
        resources.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Ok(Self {
            path: path.to_path_buf(),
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
        let len = usize::try_from(location.uncompressed)
            .map_err(|_| JImageError::Malformed("a resource doesn't fit in memory"))?;
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![0u8; len];
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

/// The attribute values of the location at `at`, by kind, 0 where absent.
fn decode_location(locations: &[u8], at: usize) -> Result<[u64; ATTRIBUTE_COUNT], JImageError> {
    let mut attributes = [0u64; ATTRIBUTE_COUNT];
    let mut i = at;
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
        *slot = value.iter().fold(0, |v, &b| (v << 8) | u64::from(b));
        i += len;
    }
}

/// The NUL-terminated string at `offset` in the strings section.
fn string(strings: &[u8], offset: u64) -> Result<&str, JImageError> {
    let tail = usize::try_from(offset)
        .ok()
        .and_then(|offset| strings.get(offset..))
        .ok_or(JImageError::Malformed(
            "a string offset runs past its section",
        ))?;
    let end = tail
        .iter()
        .position(|&b| b == 0)
        .ok_or(JImageError::Malformed("a string has no terminator"))?;
    std::str::from_utf8(&tail[..end]).map_err(|_| JImageError::Malformed("a name isn't UTF-8"))
}
