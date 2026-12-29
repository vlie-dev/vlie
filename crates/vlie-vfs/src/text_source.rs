// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! On-demand source file text loading verified against a known [`ContentHash`].
//!
//! [`DiskTextSource`] reads and decodes a file through a [`DiskReader`] when a
//! consumer first asks for its text, verifies the decoded hash against the
//! expected [`ContentHash`], and reports mismatches or failures through a
//! [`DiskSender`] into the VFS change pipeline (`SPC-0140`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_common::{ContentHash, Undecodable};

use crate::channel::DiskSender;
use crate::reader::{DiskRead, DiskReader, is_confirmed_absent};
use crate::types::{ChangeKind, RawFileEvent};

/// Why a lazy VFS entry or [`DiskTextSource`] could not be registered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LazyTextError {
    /// Lazy loading requires a known [`ContentHash`], never
    /// [`ContentHash::UNKNOWN`].
    UnknownHash,
    /// The requested [`vlie_common::FileId`] is not registered in the VFS.
    MissingFile,
    /// The change-pipeline [`DiskSender`] is already disconnected, so a disk
    /// mismatch could not be repaired.
    DisconnectedPipeline,
}

impl std::fmt::Display for LazyTextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownHash => f.write_str("lazy source file requires a known content hash"),
            Self::MissingFile => f.write_str("file id is not registered in the VFS"),
            Self::DisconnectedPipeline => {
                f.write_str("lazy text change pipeline channel is disconnected")
            }
        }
    }
}

impl std::error::Error for LazyTextError {}

/// Outcome of loading a source file's text on demand and verifying its decoded
/// hash against an expected [`ContentHash`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextLoad {
    /// The file was read and decoded with its source root's encoding, and its
    /// decoded hash matched the expected hash.
    Loaded {
        /// The decoded UTF-8 source text.
        content: Arc<str>,
        /// Byte sequences the source root's encoding could not map, if any.
        undecodable: Option<Arc<Undecodable>>,
    },
    /// The file decoded to a different hash than expected; a `Modified` disk
    /// event was reported to the VFS change pipeline.
    HashMismatch {
        /// The hash of the text currently on disk, or [`ContentHash::UNKNOWN`]
        /// when the requested expected hash itself was invalid.
        actual: ContentHash,
    },
    /// The file is confirmed absent on disk (`NotFound` or `NotADirectory`); a
    /// `Deleted` disk event was reported to the VFS change pipeline.
    Deleted,
    /// The file exceeds the VFS size limit (`DiskRead::TooLarge`); a `Modified`
    /// disk event was reported to the VFS change pipeline so validation maps
    /// it onto the existing deleted/too-large state.
    TooLarge,
    /// Reading the file failed for another I/O reason (such as permissions or
    /// replacement by a directory); a `Modified` disk event was reported so
    /// validation records the path as unread without deleting it.
    Unreadable,
}

/// On-demand disk text loader for one canonical source file path.
///
/// Reads and decodes the file through its captured [`DiskReader`] (applying the
/// file's deepest source-root encoding and size limit), checks the decoded
/// hash against the expected [`ContentHash`], and sends at most one accepted
/// [`RawFileEvent`] to its [`DiskSender`] whenever the file changed,
/// disappeared, outgrew the size limit, or could not be read.
pub struct DiskTextSource {
    path: PathBuf,
    expected_hash: ContentHash,
    reader: DiskReader,
    changes: DiskSender,
    // Serializes check-and-send on the non-blocking `DiskSender` so concurrent
    // callers emit at most one accepted event and retry if a full channel drops
    // an earlier attempt.
    reported: Mutex<bool>,
}

impl std::fmt::Debug for DiskTextSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiskTextSource")
            .field("path", &self.path)
            .field("expected_hash", &self.expected_hash)
            .field("disconnected", &self.changes.is_disconnected())
            .finish_non_exhaustive()
    }
}

impl DiskTextSource {
    /// Create an on-demand text source for canonical `path` expecting
    /// `expected_hash`, reporting mismatches and failures through `changes`.
    ///
    /// # Errors
    ///
    /// Returns [`LazyTextError::UnknownHash`] when `expected_hash` is
    /// [`ContentHash::UNKNOWN`], or [`LazyTextError::DisconnectedPipeline`]
    /// when `changes` is already disconnected.
    pub fn new(
        path: PathBuf,
        expected_hash: ContentHash,
        reader: DiskReader,
        changes: DiskSender,
    ) -> Result<Self, LazyTextError> {
        if expected_hash.is_unknown() {
            return Err(LazyTextError::UnknownHash);
        }
        if changes.is_disconnected() {
            return Err(LazyTextError::DisconnectedPipeline);
        }
        Ok(Self {
            path,
            expected_hash,
            reader,
            changes,
            reported: Mutex::new(false),
        })
    }

    /// Canonical filesystem path this source reads from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Content hash the decoded text must match.
    pub fn expected_hash(&self) -> ContentHash {
        self.expected_hash
    }

    /// Read and decode the file from disk, verify its hash against
    /// [`Self::expected_hash`], and report any mismatch or failure through the
    /// attached [`DiskSender`].
    pub fn load(&self) -> TextLoad {
        self.load_expected(self.expected_hash)
    }

    /// Read and decode the file from disk and verify its hash against
    /// `expected_hash`.
    ///
    /// If `expected_hash` is [`ContentHash::UNKNOWN`] or differs from
    /// [`Self::expected_hash`], reports `ChangeKind::Modified` through the
    /// change pipeline so the stale input can be repaired.
    pub fn load_expected(&self, expected_hash: ContentHash) -> TextLoad {
        if expected_hash.is_unknown() || expected_hash != self.expected_hash {
            self.report_change(ChangeKind::Modified);
            return TextLoad::HashMismatch {
                actual: ContentHash::UNKNOWN,
            };
        }
        match self.reader.read(&self.path) {
            Ok(DiskRead::Loaded {
                content,
                hash,
                undecodable,
                ..
            }) => {
                if hash == expected_hash {
                    TextLoad::Loaded {
                        content,
                        undecodable,
                    }
                } else {
                    self.report_change(ChangeKind::Modified);
                    TextLoad::HashMismatch { actual: hash }
                }
            }
            Ok(DiskRead::TooLarge) => {
                self.report_change(ChangeKind::Modified);
                TextLoad::TooLarge
            }
            Err(error) if is_confirmed_absent(error.kind()) => {
                self.report_change(ChangeKind::Deleted);
                TextLoad::Deleted
            }
            Err(_) => {
                self.report_change(ChangeKind::Modified);
                TextLoad::Unreadable
            }
        }
    }

    fn report_change(&self, kind: ChangeKind) {
        let mut reported = self.reported.lock();
        if *reported {
            return;
        }
        if self.changes.send(RawFileEvent {
            path: self.path.clone(),
            kind,
        }) {
            *reported = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use super::*;
    use crate::channel::disk_channel;
    use crate::encoding::SourceEncoding;
    use crate::types::FileLanguage;
    use crate::vfs::Vfs;

    /// A matching file decodes with its deepest source-root encoding, returns
    /// its text and undecodable record, and sends no change event.
    #[test]
    fn load_verifies_hash_and_preserves_encoding_and_undecodable() {
        let tmp = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(tmp.path());
        let path = root.join("Ascii.java");
        std::fs::write(&path, b"class Ascii { /* \xFF */ }").unwrap();

        let mut vfs = Vfs::new();
        vfs.set_source_encodings([(root, SourceEncoding::javac(Some("US-ASCII")))]);
        let expected_text = "class Ascii { /* \u{FFFD} */ }";
        let expected_hash = ContentHash::of(expected_text);
        let id = vfs
            .intern_lazy(&path, FileLanguage::Java, expected_hash, None)
            .unwrap();
        assert!(!vfs.is_deleted(id));
        assert!(!vfs.is_unread(id));
        assert!(!vfs.has_loaded_text(id));
        assert_eq!(vfs.content_hash(id), expected_hash);

        let (tx, rx) = disk_channel(8);
        let source = vfs.text_source(id, expected_hash, tx).unwrap();
        match source.load() {
            TextLoad::Loaded {
                content,
                undecodable,
            } => {
                assert_eq!(content.as_ref(), expected_text);
                assert!(undecodable.is_some());
            }
            other => panic!("expected Loaded, got {other:?}"),
        }
        assert!(rx.try_recv_event().is_err());
    }

    /// Invalid lazy registrations (`UNKNOWN` hash, unregistered `FileId`, or a
    /// disconnected change-pipeline sender) are rejected up front.
    #[test]
    fn registration_rejects_unknown_hash_missing_file_and_disconnected_sender() {
        let tmp = tempfile::tempdir().unwrap();
        let path = Vfs::canonical_path(&tmp.path().join("A.java"));
        std::fs::write(&path, "class A {}").unwrap();
        let hash = ContentHash::of("class A {}");

        let mut vfs = Vfs::new();
        assert_eq!(
            vfs.intern_lazy(&path, FileLanguage::Java, ContentHash::UNKNOWN, None),
            Err(LazyTextError::UnknownHash)
        );
        assert!(vfs.lookup(&path).is_none());

        let (tx, rx) = disk_channel(4);
        assert_eq!(
            vfs.text_source(vlie_common::FileId::new(99), hash, tx.clone())
                .unwrap_err(),
            LazyTextError::MissingFile
        );

        let id = vfs
            .intern_lazy(&path, FileLanguage::Java, hash, None)
            .unwrap();
        assert_eq!(
            vfs.text_source(id, ContentHash::UNKNOWN, tx.clone())
                .unwrap_err(),
            LazyTextError::UnknownHash
        );
        drop(rx);
        assert!(tx.is_disconnected());
        assert_eq!(
            vfs.text_source(id, hash, tx).unwrap_err(),
            LazyTextError::DisconnectedPipeline
        );
    }

    /// Concurrent hash-mismatch loads report at most one accepted `Modified`
    /// event through the disk channel.
    #[test]
    fn load_reports_hash_mismatch_once_across_concurrent_callers() {
        let tmp = tempfile::tempdir().unwrap();
        let path = Vfs::canonical_path(&tmp.path().join("Changed.java"));
        std::fs::write(&path, "class Changed { int v = 1; }").unwrap();
        let old_hash = ContentHash::of("class Changed { int v = 1; }");

        let mut vfs = Vfs::new();
        let id = vfs
            .intern_lazy(&path, FileLanguage::Java, old_hash, None)
            .unwrap();
        let (tx, rx) = disk_channel(16);
        let source = Arc::new(vfs.text_source(id, old_hash, tx).unwrap());

        std::fs::write(&path, "class Changed { int v = 2; }").unwrap();
        let new_hash = ContentHash::of("class Changed { int v = 2; }");

        let barrier = Arc::new(Barrier::new(4));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let source = Arc::clone(&source);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    source.load()
                })
            })
            .collect();
        for handle in handles {
            assert_eq!(
                handle.join().unwrap(),
                TextLoad::HashMismatch { actual: new_hash }
            );
        }

        let event = rx.try_recv_event().expect("reported Modified event");
        assert_eq!(event.path, path);
        assert_eq!(event.kind, ChangeKind::Modified);
        assert!(rx.try_recv_event().is_err(), "must send at most one event");
    }

    /// If a full disk channel drops the first mismatch report, a subsequent
    /// load retries and delivers the event once capacity frees up.
    #[test]
    fn load_retries_reporting_after_full_channel_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let path = Vfs::canonical_path(&tmp.path().join("Retry.java"));
        std::fs::write(&path, "class Retry { int v = 1; }").unwrap();
        let old_hash = ContentHash::of("class Retry { int v = 1; }");

        let mut vfs = Vfs::new();
        let id = vfs
            .intern_lazy(&path, FileLanguage::Java, old_hash, None)
            .unwrap();
        let (tx, rx) = disk_channel(1);
        let source = vfs.text_source(id, old_hash, tx.clone()).unwrap();

        // Fill the 1-slot channel with an unrelated event.
        assert!(tx.send(RawFileEvent {
            path: tmp.path().join("Other.java"),
            kind: ChangeKind::Modified,
        }));
        std::fs::write(&path, "class Retry { int v = 2; }").unwrap();
        let new_hash = ContentHash::of("class Retry { int v = 2; }");

        assert_eq!(source.load(), TextLoad::HashMismatch { actual: new_hash });
        assert_eq!(tx.dropped(), 1, "first attempt was dropped by full channel");

        // Drain the blocker; the next load must retry and succeed.
        let _ = rx.try_recv_event().unwrap();
        assert_eq!(source.load(), TextLoad::HashMismatch { actual: new_hash });
        let retried = rx.try_recv_event().expect("retried Modified event");
        assert_eq!((retried.path, retried.kind), (path, ChangeKind::Modified));
        assert!(rx.try_recv_event().is_err());
    }

    /// Confirmed absence reports `Deleted`, and exceeding the size limit
    /// reports `Modified` (which validation maps onto the deleted/too-large
    /// state).
    #[test]
    fn load_maps_missing_and_too_large_files_onto_pipeline_events() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = Vfs::canonical_path(&tmp.path().join("Gone.java"));
        let big = Vfs::canonical_path(&tmp.path().join("Big.java"));
        std::fs::write(&gone, "class Gone {}").unwrap();
        std::fs::write(&big, "class Big {}").unwrap();

        let mut vfs = Vfs::new().with_max_file_size(16);
        let gone_hash = ContentHash::of("class Gone {}");
        let big_hash = ContentHash::of("class Big {}");
        let gone_id = vfs
            .intern_lazy(&gone, FileLanguage::Java, gone_hash, None)
            .unwrap();
        let big_id = vfs
            .intern_lazy(&big, FileLanguage::Java, big_hash, None)
            .unwrap();

        let (tx, rx) = disk_channel(8);
        let gone_source = vfs.text_source(gone_id, gone_hash, tx.clone()).unwrap();
        let big_source = vfs.text_source(big_id, big_hash, tx).unwrap();

        std::fs::remove_file(&gone).unwrap();
        std::fs::write(&big, "class Big { /* exceeds sixteen byte limit */ }").unwrap();

        assert_eq!(gone_source.load(), TextLoad::Deleted);
        assert_eq!(big_source.load(), TextLoad::TooLarge);

        let first = rx.try_recv_event().unwrap();
        assert_eq!((first.path, first.kind), (gone, ChangeKind::Deleted));
        let second = rx.try_recv_event().unwrap();
        assert_eq!((second.path, second.kind), (big, ChangeKind::Modified));
    }

    /// A non-regular path or unreadable file returns `Unreadable` and reports a
    /// `Modified` event so validation records it as unread without deleting it.
    #[test]
    fn load_reports_unreadable_file_without_deleting() {
        let tmp = tempfile::tempdir().unwrap();
        let path = Vfs::canonical_path(&tmp.path().join("Replaced.java"));
        std::fs::write(&path, "class Replaced {}").unwrap();
        let hash = ContentHash::of("class Replaced {}");

        let mut vfs = Vfs::new();
        let id = vfs
            .intern_lazy(&path, FileLanguage::Java, hash, None)
            .unwrap();
        let (tx, rx) = disk_channel(8);
        let source = vfs.text_source(id, hash, tx).unwrap();

        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();

        assert_eq!(source.load(), TextLoad::Unreadable);
        let event = rx.try_recv_event().unwrap();
        assert_eq!((event.path, event.kind), (path, ChangeKind::Modified));
    }
}
