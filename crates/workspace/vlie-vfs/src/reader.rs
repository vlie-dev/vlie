// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reading source files from disk with a [`crate::Vfs`]'s limits: its size
//! limit, its exclusions, the roots whose files a synced build names as
//! sources, and each source root's encoding.

use std::collections::BTreeSet;
use std::io::Read;
use std::ops::Bound::{Included, Unbounded};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_core::{ContentHash, Undecodable};

use crate::encoding::SourceEncoding;
use crate::exclusion::ExclusionSet;
use crate::types::FileLanguage;
use crate::vfs::Vfs;

/// What reading a source file from disk gave, before a [`Vfs`] takes it
/// in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiskRead {
    /// The file is larger than the size limit, so its text isn't held.
    TooLarge,
    /// The file's decoded text, its hash and its modification time.
    Loaded {
        /// The text.
        content: Arc<str>,
        /// The text's hash.
        hash: ContentHash,
        /// When the file was last written.
        mtime: Option<std::time::SystemTime>,
        /// The byte sequences the file's encoding couldn't map.
        undecodable: Option<Arc<Undecodable>>,
    },
}

/// The encoding each source root's Java files decode with (REQ-8254).
///
/// A Java file decodes with the encoding of the deepest root registered
/// above it, and with UTF-8 under none; any other file decodes as UTF-8,
/// because kotlinc reads no javac option (REQ-8268, REQ-8270).
#[derive(Clone, Default)]
pub(crate) struct SourceEncodings {
    roots: Arc<FxHashMap<PathBuf, SourceEncoding>>,
}

impl SourceEncodings {
    /// Registers every root of `roots` with its encoding, a root already
    /// registered taking the new one, copying the map only when a reader
    /// clone still holds the old registrations.
    pub(crate) fn extend(&mut self, roots: impl IntoIterator<Item = (PathBuf, SourceEncoding)>) {
        let all = Arc::make_mut(&mut self.roots);
        for (root, encoding) in roots {
            // A path reaches the reader as the walk produced it or
            // canonical, so the root is registered in both forms.
            let canonical = Vfs::canonical_path(&root);
            all.insert(root, encoding.clone());
            all.insert(canonical, encoding);
        }
    }

    fn of(&self, path: &Path) -> SourceEncoding {
        if self.roots.is_empty() || FileLanguage::from_path(path) != FileLanguage::Java {
            return SourceEncoding::utf8();
        }
        path.ancestors()
            .find_map(|ancestor| self.roots.get(ancestor).cloned())
            .unwrap_or_default()
    }
}

/// The roots whose files a synced build names as sources, which no
/// exclusion drops, as bootstrap trusts them: a synced module's source
/// roots and each module's source path entries.
#[derive(Clone, Default)]
struct TrustedRoots {
    roots: Arc<BTreeSet<PathBuf>>,
}

impl TrustedRoots {
    /// Trust every root of `roots` too, each by the path given and by its
    /// canonical path.
    fn extend(&mut self, roots: impl IntoIterator<Item = PathBuf>) {
        let all = Arc::make_mut(&mut self.roots);
        for root in roots {
            let canonical = Vfs::canonical_path(&root);
            all.insert(root);
            all.insert(canonical);
        }
    }

    /// Whether `path` lies at or under a trusted root.
    fn holds(&self, path: &Path) -> bool {
        path.ancestors()
            .any(|ancestor| self.roots.contains(ancestor))
    }

    /// Whether a trusted root lies under the directory `dir`.
    fn below(&self, dir: &Path) -> bool {
        self.roots
            .range::<Path, _>((Included(dir), Unbounded))
            .next()
            .is_some_and(|root| root.starts_with(dir))
    }
}

/// Reads source files from disk with a [`Vfs`]'s limits, away from the
/// thread that owns the `Vfs`.
#[derive(Clone)]
pub struct DiskReader {
    max_file_size: u64,
    exclusion_set: ExclusionSet,
    encodings: SourceEncodings,
    trusted: TrustedRoots,
}

impl DiskReader {
    pub(crate) fn new(max_file_size: u64, exclusion_set: ExclusionSet) -> Self {
        Self {
            max_file_size,
            exclusion_set,
            encodings: SourceEncodings::default(),
            trusted: TrustedRoots::default(),
        }
    }

    pub(crate) fn set_max_file_size(&mut self, max_file_size: u64) {
        self.max_file_size = max_file_size;
    }

    /// The source encoding registered for `path`, or UTF-8 when none applies.
    pub fn encoding_for(&self, path: &Path) -> SourceEncoding {
        self.encodings.of(path)
    }

    /// The largest file, in bytes, whose text is held.
    pub fn max_file_size(&self) -> u64 {
        self.max_file_size
    }

    /// Whether `path` is indexed: a path the build names as source always
    /// is, and any other unless an exclusion covers it.
    pub fn admits(&self, path: &Path, trusted: bool) -> bool {
        trusted || !self.exclusion_set.is_excluded(path)
    }

    /// Whether the file at `path` is within the size limit, so its text is
    /// held (REQ-1089). A file whose size can't be read counts as within
    /// it, and reading it reports why.
    pub fn fits(&self, path: &Path) -> bool {
        vlie_runtime::filesystem::read_metadata(path)
            .map_or(true, |metadata| metadata.len() <= self.max_file_size)
    }

    /// Whether the source file at `path` is indexed: [`Self::admits`], with
    /// the path trusted where it lies under a trusted root (see
    /// [`Self::set_trusted_roots`]).
    pub fn admits_path(&self, path: &Path) -> bool {
        self.admits(path, self.trusted.holds(path))
    }

    /// Whether a path already classified as a file is admitted. Uses its
    /// known type without querying current filesystem metadata.
    pub(crate) fn admits_file_path(&self, path: &Path) -> bool {
        self.trusted.holds(path) || !self.exclusion_set.is_excluded_with_type(path, false)
    }

    /// Whether a walk for source files skips the directory `dir`: an
    /// exclusion covers it, and neither a trusted root nor generated source
    /// can lie under it.
    pub fn prunes(&self, dir: &Path) -> bool {
        !self.trusted.holds(dir) && !self.trusted.below(dir) && self.exclusion_set.prunes_dir(dir)
    }

    /// Whether a disk event at `path` can change what a VFS with this
    /// reader holds, so a watcher passes it on: `path` names a source file
    /// the reader admits, or a directory a walk for source files enters, or
    /// a path that is gone and may have been such a directory. A watcher
    /// that filters with this drops what validation would drop and nothing
    /// else, so a file under a trusted root passes whatever exclusion
    /// covers it (REQ-1090).
    pub fn concerns(&self, path: &Path) -> bool {
        if FileLanguage::from_path(path) != FileLanguage::Unknown {
            return self.admits_path(path);
        }
        // Another kind of file holds no source; a directory, or a path
        // that no longer exists, may hold or have held some.
        !path.is_file() && !self.prunes(path)
    }

    /// Decode the Java files under each root of `roots` with its encoding,
    /// as [`Vfs::set_source_encodings`] does for the VFS's own reader.
    pub fn set_source_encodings(
        &mut self,
        roots: impl IntoIterator<Item = (PathBuf, SourceEncoding)>,
    ) {
        self.encodings.extend(roots);
    }

    /// Trust the files under each root of `roots`, which a synced build
    /// names as sources, so no exclusion drops them.
    pub fn set_trusted_roots(&mut self, roots: impl IntoIterator<Item = PathBuf>) {
        self.trusted.extend(roots);
    }

    /// Read `path`, decoding it with its source root's encoding.
    ///
    /// # Errors
    ///
    /// Returns the operating system's error when the file can't be read,
    /// and [`std::io::ErrorKind::InvalidInput`] for a path that names no
    /// regular file, such as a directory or a pipe, which a read could
    /// wait on without end.
    pub fn read(&self, path: &Path) -> std::io::Result<DiskRead> {
        vlie_runtime::cancellation::checkpoint();
        let file = vlie_runtime::filesystem::open_read(path)?;
        let metadata = file.metadata()?;
        self.read_opened(path, file, &metadata)
    }

    pub(crate) fn read_opened(
        &self,
        path: &Path,
        file: std::fs::File,
        metadata: &std::fs::Metadata,
    ) -> std::io::Result<DiskRead> {
        if metadata.len() > self.max_file_size {
            return Ok(DiskRead::TooLarge);
        }
        // Metadata may become stale while a writer grows the file. Bound the
        // actual read to one extra byte so growing files cannot exhaust memory.
        let bytes = read_limited(file, self.max_file_size, metadata.len())?;
        Ok(self.decode_bytes_with_mtime(path, &bytes, metadata.modified().ok()))
    }

    /// Decode raw file bytes for `path` using its source root's encoding and
    /// this reader's size limit, without reading from disk.
    pub fn decode_bytes(&self, path: &Path, bytes: &[u8]) -> DiskRead {
        self.decode_bytes_with_mtime(path, bytes, None)
    }

    fn decode_bytes_with_mtime(
        &self,
        path: &Path,
        bytes: &[u8],
        mtime: Option<std::time::SystemTime>,
    ) -> DiskRead {
        if bytes.len() as u64 > self.max_file_size {
            return DiskRead::TooLarge;
        }
        let decoded = self.encodings.of(path).decode(bytes);
        DiskRead::Loaded {
            hash: ContentHash::of(&decoded.text),
            content: Arc::from(decoded.text),
            mtime,
            undecodable: decoded.undecodable,
        }
    }
}

/// Read no more than one byte past the limit, including from a source
/// that keeps producing bytes after its reported size.
fn read_limited(reader: impl Read, limit: u64, size_hint: u64) -> std::io::Result<Vec<u8>> {
    let cap = usize::try_from(size_hint.min(limit).min(16 * 1024 * 1024)).unwrap_or(0);
    let mut bytes = Vec::with_capacity(cap);
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The bytes of the regular file at `path`, undecoded and without a
/// [`DiskReader`]'s limits, for a caller that compares files or reads a
/// tool's settings.
///
/// # Errors
///
/// Returns the operating system's error when the file can't be read, and
/// [`std::io::ErrorKind::InvalidInput`] for a path that names no regular
/// file, such as a directory or a pipe, which a read could wait on without
/// end.
pub fn read_bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    vlie_runtime::filesystem::open_read(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Whether a disk error confirms the source path no longer exists.
/// A parent replaced by a file also makes its descendants absent.
pub fn is_confirmed_absent(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_source_reads_are_bounded_by_actual_bytes() {
        let mut bytes = std::io::Cursor::new([b'a'; 128]);
        assert_eq!(read_limited(&mut bytes, 8, 128).unwrap(), [b'a'; 9]);
        assert_eq!(bytes.position(), 9);
        assert_eq!(read_limited(std::io::empty(), 0, 0).unwrap().len(), 0);
    }

    /// REQ-8254: roots registered in one batch each decode with their own
    /// encoding, the deepest root wins, and a root registered again takes
    /// its new encoding without a second entry.
    #[test]
    fn a_batch_of_source_roots_registers_each_once() {
        let latin = SourceEncoding::javac(Some("ISO-8859-1"));
        let ascii = SourceEncoding::javac(Some("US-ASCII"));
        let mut encodings = SourceEncodings::default();
        encodings.extend([
            (PathBuf::from("/r/a"), latin.clone()),
            (PathBuf::from("/r/a/deep"), ascii.clone()),
            (PathBuf::from("/r/b"), SourceEncoding::utf8()),
        ]);
        assert_eq!(encodings.of(Path::new("/r/a/A.java")), latin);
        assert_eq!(encodings.of(Path::new("/r/a/deep/D.java")), ascii);
        assert_eq!(
            encodings.of(Path::new("/r/c/C.java")),
            SourceEncoding::utf8()
        );
        let before = encodings.roots.len();

        encodings.extend([(PathBuf::from("/r/b"), latin.clone())]);
        assert_eq!(encodings.of(Path::new("/r/b/B.java")), latin);
        assert_eq!(encodings.roots.len(), before);
    }
}
