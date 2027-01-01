// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! On-demand source file text loading verified against a known [`ContentHash`](vlie_core::ContentHash).
//!
//! [`DiskTextSource`] reads and decodes a file through a [`DiskReader`] when a
//! consumer first asks for its text, verifies the decoded hash against the
//! expected [`ContentHash`](vlie_core::ContentHash), and reports mismatches or failures through a
//! [`DiskSender`] into the VFS change pipeline (`SPC-0140`).

use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_core::{ContentHash, Undecodable};

use crate::channel::DiskSender;
use crate::reader::{DiskRead, DiskReader, is_confirmed_absent};
use crate::types::{ChangeKind, RawFileEvent};

/// Why a lazy VFS entry or [`DiskTextSource`] could not be registered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LazyTextError {
    /// Lazy loading requires a known [`ContentHash`], never
    /// [`ContentHash::UNKNOWN`].
    UnknownHash,
    /// The requested [`vlie_core::FileId`] is not registered in the VFS.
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

    /// Read and decode the file from disk, verify its hash against its expected
    /// hash, and report any mismatch or failure through the attached
    /// [`DiskSender`].
    pub fn load(&self) -> TextLoad {
        self.load_expected(self.expected_hash)
    }

    /// Read and decode the file from disk and verify its hash against
    /// `expected_hash`.
    ///
    /// If `expected_hash` is [`ContentHash::UNKNOWN`] or differs from this
    /// source's expected hash, reports `ChangeKind::Modified` through the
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
            Err(error) => {
                tracing::debug!(
                    path = %self.path.display(),
                    %error,
                    "lazy source file could not be read from disk"
                );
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
