// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lazy source-file text backing for [`crate::SourceFile`].
//!
//! A [`SourceFile`](crate::SourceFile) can hold either eager text
//! ([`SourceText::Loaded`]) or an on-demand loader behind a known
//! [`ContentHash`](vlie_core::ContentHash) ([`SourceText::Lazy`]). On first text read, [`LazyText`]
//! synchronizes its cold disk load so concurrent readers invoke the
//! [`TextLoader`] at most once, verifies the decoded hash matches the file's
//! `content_hash`, and caches the verified text and undecodable record in a
//! shared [`OnceLock`]. On a hash mismatch or load failure, it leaves the slot
//! uninitialized, marks the current Salsa revision stale, and unwinds with
//! [`salsa::Cancelled::Local`] so no query ever sees text that does not match
//! its hash.

use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;
use vlie_core::{ContentHash, Undecodable};

/// Why a [`LazyText`] handle could not be constructed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LazyTextError {
    /// Lazy loading requires a known [`ContentHash`], never
    /// [`ContentHash::UNKNOWN`].
    UnknownHash,
}

impl std::fmt::Display for LazyTextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownHash => f.write_str("lazy source file requires a known content hash"),
        }
    }
}

impl std::error::Error for LazyTextError {}

/// Outcome of loading a lazy source file's text through a [`TextLoader`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextLoad {
    /// The file was read and decoded, and its hash matched `expected_hash`.
    Loaded {
        /// The decoded UTF-8 source text.
        content: Arc<str>,
        /// Byte sequences the file's encoding could not map, if any.
        undecodable: Option<Arc<Undecodable>>,
    },
    /// The file decoded to a different content hash; the loader reported a
    /// disk modification through the VFS change pipeline.
    HashMismatch {
        /// Hash of the text currently on disk.
        actual: ContentHash,
    },
    /// The file is confirmed absent on disk; the loader reported a deletion
    /// through the VFS change pipeline.
    Deleted,
    /// The file exceeds the VFS size limit; the loader reported a disk change
    /// so validation maps it onto the deleted/too-large state.
    TooLarge,
    /// Reading the file failed for another I/O reason; the loader reported a
    /// disk change so validation records it as unread without deleting it.
    Unreadable,
}

/// On-demand text loader bridging a [`crate::SourceFile`] to a VFS disk reader
/// and change pipeline without coupling `vlie-salsa` to `vlie-vfs`.
pub trait TextLoader: Send + Sync {
    /// Load and decode the file, verify its hash against `expected_hash`, and
    /// report any mismatch or failure through the VFS change pipeline.
    fn load(&self, expected_hash: ContentHash) -> TextLoad;
}

pub(crate) struct LoadedText {
    pub(crate) content: Arc<str>,
    pub(crate) undecodable: Option<Arc<Undecodable>>,
}

struct LazyTextSlot {
    expected_hash: ContentHash,
    loader: Arc<dyn TextLoader>,
    // Serializes cold first loads so concurrent snapshots and compilation views
    // read disk at most once. No Salsa tracked query is ever invoked while held,
    // and `parking_lot::Mutex` never poisons on cancellation unwinds.
    load_lock: Mutex<()>,
    loaded: OnceLock<LoadedText>,
}

/// Shared handle to an on-demand source text behind a known [`ContentHash`].
///
/// Cloning shares the underlying [`OnceLock`] cache and load lock so snapshots,
/// rebuilt databases, and multi-compilation views read the disk at most once.
#[derive(Clone)]
pub struct LazyText {
    slot: Arc<LazyTextSlot>,
}

impl LazyText {
    /// Create a lazy text handle expecting `expected_hash` and loading via
    /// `loader` on first read.
    ///
    /// # Errors
    ///
    /// Returns [`LazyTextError::UnknownHash`] when `expected_hash` is
    /// [`ContentHash::UNKNOWN`].
    pub fn try_new(
        expected_hash: ContentHash,
        loader: Arc<dyn TextLoader>,
    ) -> Result<Self, LazyTextError> {
        if expected_hash.is_unknown() {
            return Err(LazyTextError::UnknownHash);
        }
        Ok(Self {
            slot: Arc::new(LazyTextSlot {
                expected_hash,
                loader,
                load_lock: Mutex::new(()),
                loaded: OnceLock::new(),
            }),
        })
    }

    /// The content hash this lazy handle expects the loaded text to match.
    pub fn expected_hash(&self) -> ContentHash {
        self.slot.expected_hash
    }

    /// Whether the text has already been loaded and verified into memory.
    pub fn is_loaded(&self) -> bool {
        self.slot.loaded.get().is_some()
    }

    pub(crate) fn load(&self, db: &dyn crate::Db, expected_hash: ContentHash) -> &LoadedText {
        let hash_matches_slot =
            !expected_hash.is_unknown() && expected_hash == self.slot.expected_hash;
        if hash_matches_slot && let Some(loaded) = self.slot.loaded.get() {
            return loaded;
        }
        check_cancelled(db);
        let guard = self.slot.load_lock.lock();
        if hash_matches_slot && let Some(loaded) = self.slot.loaded.get() {
            drop(guard);
            return loaded;
        }
        check_cancelled(db);
        // Always invoke the loader — even if `content_hash` diverged from
        // `self.slot.expected_hash` — so a mismatch is reported through the
        // VFS change pipeline rather than cancelling silently without repair.
        let outcome = self.slot.loader.load(expected_hash);
        check_cancelled(db);
        match outcome {
            TextLoad::Loaded {
                content,
                undecodable,
            } if hash_matches_slot && ContentHash::of(&content) == expected_hash => {
                let _ = self.slot.loaded.set(LoadedText {
                    content,
                    undecodable,
                });
                drop(guard);
                self.slot
                    .loaded
                    .get()
                    .expect("invariant: loaded slot was just initialized")
            }
            TextLoad::Loaded { .. }
            | TextLoad::HashMismatch { .. }
            | TextLoad::Deleted
            | TextLoad::TooLarge
            | TextLoad::Unreadable => {
                drop(guard);
                db.mark_stale_load();
                std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
            }
        }
    }
}

fn check_cancelled(db: &dyn crate::Db) {
    db.unwind_if_revision_cancelled();
    if db.call_cancelled() {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
    }
}

impl std::fmt::Debug for LazyText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LazyText")
            .field("expected_hash", &self.slot.expected_hash)
            .field("loaded", &self.is_loaded())
            .finish_non_exhaustive()
    }
}

impl PartialEq for LazyText {
    fn eq(&self, other: &Self) -> bool {
        self.slot.expected_hash == other.slot.expected_hash && Arc::ptr_eq(&self.slot, &other.slot)
    }
}

impl Eq for LazyText {}

/// Text backing of a [`crate::SourceFile`]: already loaded in memory or loaded
/// on demand behind a known [`ContentHash`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceText {
    /// Text already present in memory (eager read, editor overlay, or test).
    Loaded(Arc<str>),
    /// Unloaded text resolved and hash-verified on first use.
    Lazy(LazyText),
}

impl SourceText {
    /// Wrap already-loaded text.
    pub fn loaded(content: impl Into<Arc<str>>) -> Self {
        Self::Loaded(content.into())
    }

    /// Wrap an on-demand loader behind a known `expected_hash`.
    ///
    /// # Errors
    ///
    /// Returns [`LazyTextError::UnknownHash`] when `expected_hash` is
    /// [`ContentHash::UNKNOWN`].
    pub fn try_lazy(
        expected_hash: ContentHash,
        loader: Arc<dyn TextLoader>,
    ) -> Result<Self, LazyTextError> {
        Ok(Self::Lazy(LazyText::try_new(expected_hash, loader)?))
    }

    /// Whether this input is backed by a lazy loader rather than eager text.
    pub fn is_lazy(&self) -> bool {
        matches!(self, Self::Lazy(_))
    }

    /// Whether the text is currently in memory (always `true` for eager text).
    pub fn is_loaded(&self) -> bool {
        match self {
            Self::Loaded(_) => true,
            Self::Lazy(lazy) => lazy.is_loaded(),
        }
    }
}

impl From<Arc<str>> for SourceText {
    fn from(content: Arc<str>) -> Self {
        Self::Loaded(content)
    }
}

impl From<&str> for SourceText {
    fn from(content: &str) -> Self {
        Self::Loaded(Arc::from(content))
    }
}

impl From<String> for SourceText {
    fn from(content: String) -> Self {
        Self::Loaded(Arc::from(content))
    }
}

impl From<LazyText> for SourceText {
    fn from(lazy: LazyText) -> Self {
        Self::Lazy(lazy)
    }
}
