// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lazy source-file text backing for [`crate::SourceFile`].
//!
//! A [`SourceFile`](crate::SourceFile) can hold either eager text
//! ([`SourceText::Loaded`]) or an on-demand loader behind a known
//! [`ContentHash`] ([`SourceText::Lazy`]). On first text read, [`LazyText`]
//! synchronizes its cold disk load so concurrent readers invoke the
//! [`TextLoader`] at most once, verifies the decoded hash matches the file's
//! `content_hash`, and caches the verified text and undecodable record in a
//! shared [`OnceLock`]. On a hash mismatch or load failure, it leaves the slot
//! uninitialized, marks the current Salsa revision stale, and unwinds with
//! [`salsa::Cancelled::Local`] so no query ever sees text that does not match
//! its hash.

use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;
use vlie_common::{ContentHash, Undecodable};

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

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use salsa::{Database as _, Durability, Setter as _};
    use smol_str::SmolStr;
    use vlie_common::{FileId, Language, UndecodableSequence};

    use super::*;
    use crate::{CallCancellation, Db, SourceFile, VfsChange, VlieDatabase, apply_vfs_changes};

    struct CountingLoader {
        calls: AtomicUsize,
        outcome: Box<dyn Fn(ContentHash) -> TextLoad + Send + Sync>,
    }

    impl CountingLoader {
        fn new(outcome: impl Fn(ContentHash) -> TextLoad + Send + Sync + 'static) -> Arc<Self> {
            Arc::new(Self {
                calls: AtomicUsize::new(0),
                outcome: Box::new(outcome),
            })
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::Acquire)
        }
    }

    impl TextLoader for CountingLoader {
        fn load(&self, expected_hash: ContentHash) -> TextLoad {
            self.calls.fetch_add(1, Ordering::AcqRel);
            (self.outcome)(expected_hash)
        }
    }

    #[salsa::tracked(returns(copy))]
    fn hash_only_query(db: &dyn Db, file: SourceFile) -> ContentHash {
        file.content_hash(db)
    }

    #[salsa::tracked(returns(clone))]
    fn text_and_undecodable_query(
        db: &dyn Db,
        file: SourceFile,
    ) -> (Arc<str>, Option<Arc<Undecodable>>) {
        (Arc::clone(file.content(db)), file.undecodable(db))
    }

    #[test]
    fn lazy_file_loads_once_across_concurrent_readers_and_skips_disk_for_hash_only_queries() {
        let text = "class Lazy { /* \u{FFFD} */ }";
        let hash = ContentHash::of(text);
        let undecodable = Some(Arc::new(Undecodable {
            encoding: SmolStr::new("UTF-8"),
            sequences: Box::from([UndecodableSequence {
                offset: 16,
                bytes: Box::from([0xFF].as_slice()),
            }]),
        }));
        let returned_undecodable = undecodable.clone();
        let loader = CountingLoader::new(move |_| TextLoad::Loaded {
            content: Arc::from(text),
            undecodable: returned_undecodable.clone(),
        });

        assert_eq!(
            LazyText::try_new(ContentHash::UNKNOWN, loader.clone()).unwrap_err(),
            LazyTextError::UnknownHash
        );
        let lazy = LazyText::try_new(hash, loader.clone()).unwrap();

        let mut db = VlieDatabase::new();
        let id = FileId::new(1);
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create_lazy(
                id,
                lazy,
                Language::Java,
                SmolStr::new("src/Lazy.java"),
                Durability::MEDIUM,
            )],
        );
        let sf = db.lookup_file(id).unwrap();

        // Queries that read only content_hash/path/language never load text.
        assert_eq!(hash_only_query(&db, sf), hash);
        assert_eq!(loader.calls(), 0);
        assert!(!sf.is_loaded(&db));

        // `VfsChange::writes` must not trigger a lazy disk read.
        let modify_same = VfsChange::modify(id, Arc::from(text), Durability::MEDIUM);
        assert!(modify_same.writes(&db));
        assert_eq!(loader.calls(), 0);
        assert!(!sf.is_loaded(&db));

        // Rebuilding the database preserves laziness without loading text.
        let rebuilt = db.rebuild_into(VlieDatabase::new());
        assert_eq!(loader.calls(), 0);
        assert!(!rebuilt.lookup_file(id).unwrap().is_loaded(&rebuilt));

        // Concurrent readers across database clones load at most once.
        let start = Arc::new(Barrier::new(4));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let snap = db.clone();
                let start = Arc::clone(&start);
                std::thread::spawn(move || {
                    start.wait();
                    text_and_undecodable_query(&snap, sf)
                })
            })
            .collect();
        for handle in handles {
            let (loaded_text, loaded_undecodable) = handle.join().unwrap();
            assert_eq!(loaded_text.as_ref(), text);
            assert_eq!(loaded_undecodable, undecodable);
        }
        assert_eq!(loader.calls(), 1, "concurrent cold load must run once");
        assert!(sf.is_loaded(&db));

        // Rebuilt database shares the cached slot and pays zero extra loads.
        assert_eq!(
            rebuilt.lookup_file(id).unwrap().content(&rebuilt).as_ref(),
            text
        );
        assert_eq!(loader.calls(), 1);
    }

    /// Replacing a lazy input with a new lazy slot or transitioning an
    /// equal-hash lazy input to eager `Loaded` text both invalidate tracked
    /// queries reading `content` / `undecodable`.
    #[test]
    fn new_lazy_slot_and_equal_hash_lazy_to_loaded_replacement_invalidate_queries() {
        let text = "class Same { /* \u{FFFD} */ }";
        let hash = ContentHash::of(text);
        let first_undec = Some(Arc::new(Undecodable {
            encoding: SmolStr::new("UTF-8"),
            sequences: Box::from([UndecodableSequence {
                offset: 16,
                bytes: Box::from([0xFF].as_slice()),
            }]),
        }));
        let second_undec = Some(Arc::new(Undecodable {
            encoding: SmolStr::new("UTF-8"),
            sequences: Box::from([UndecodableSequence {
                offset: 16,
                bytes: Box::from([0xFE].as_slice()),
            }]),
        }));
        let logs = Arc::new(Mutex::new(None::<Vec<String>>));
        let mut db = VlieDatabase::with_logs(Arc::clone(&logs));
        let id = FileId::new(10);

        let u1 = first_undec.clone();
        let loader1 = CountingLoader::new(move |_| TextLoad::Loaded {
            content: Arc::from(text),
            undecodable: u1.clone(),
        });
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create_lazy(
                id,
                LazyText::try_new(hash, loader1).unwrap(),
                Language::Java,
                SmolStr::new("src/Same.java"),
                Durability::MEDIUM,
            )],
        );
        let sf = db.lookup_file(id).unwrap();
        assert_eq!(text_and_undecodable_query(&db, sf).1, first_undec);

        // Replacing with a new LazyText slot (same hash) must re-execute.
        let u2 = second_undec.clone();
        let loader2 = CountingLoader::new(move |_| TextLoad::Loaded {
            content: Arc::from(text),
            undecodable: u2.clone(),
        });
        *logs.lock() = Some(Vec::new());
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create_lazy(
                id,
                LazyText::try_new(hash, loader2).unwrap(),
                Language::Java,
                SmolStr::new("src/Same.java"),
                Durability::MEDIUM,
            )],
        );
        assert_eq!(text_and_undecodable_query(&db, sf).1, second_undec);
        assert!(
            logs.lock()
                .take()
                .unwrap()
                .iter()
                .any(|e| e.contains("text_and_undecodable_query"))
        );

        // Transitioning Lazy -> Loaded with the exact same text hash and None
        // undecodable must also re-execute and clear undecodable.
        *logs.lock() = Some(Vec::new());
        apply_vfs_changes(
            &mut db,
            &[VfsChange::modify(id, Arc::from(text), Durability::LOW)],
        );
        assert_eq!(text_and_undecodable_query(&db, sf).1, None);
        assert!(
            logs.lock()
                .take()
                .unwrap()
                .iter()
                .any(|e| e.contains("text_and_undecodable_query"))
        );
    }

    #[test]
    fn hash_mismatch_and_failures_unwind_without_caching_and_mark_stale_load() {
        for (name, make_outcome) in [
            (
                "hash_mismatch",
                Box::new(|_| TextLoad::HashMismatch {
                    actual: ContentHash::of("class New {}"),
                }) as Box<dyn Fn(ContentHash) -> TextLoad + Send + Sync>,
            ),
            ("deleted", Box::new(|_| TextLoad::Deleted)),
            ("too_large", Box::new(|_| TextLoad::TooLarge)),
            ("unreadable", Box::new(|_| TextLoad::Unreadable)),
            (
                "mismatched_loaded_payload",
                Box::new(|_| TextLoad::Loaded {
                    content: Arc::from("class Wrong {}"),
                    undecodable: None,
                }),
            ),
        ] {
            let hash = ContentHash::of("class Expected {}");
            let loader = CountingLoader::new(make_outcome);
            let mut db = VlieDatabase::new();
            let id = FileId::new(2);
            apply_vfs_changes(
                &mut db,
                &[VfsChange::create_lazy(
                    id,
                    LazyText::try_new(hash, loader.clone()).unwrap(),
                    Language::Java,
                    SmolStr::new("src/A.java"),
                    Durability::MEDIUM,
                )],
            );
            let sf = db.lookup_file(id).unwrap();
            assert!(!db.has_stale_load(), "{name}");
            let caught = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                let _ = text_and_undecodable_query(&db, sf);
            }));
            assert!(
                matches!(caught, Err(salsa::Cancelled::Local)),
                "{name}: expected Cancelled::Local, got {caught:?}"
            );
            assert!(db.has_stale_load(), "{name}: stale load recorded");
            assert!(!sf.is_loaded(&db), "{name}: must not cache mismatched text");
            assert_eq!(loader.calls(), 1, "{name}: loader must be invoked");

            // Applying the disk change clears the stale-load revision and lets
            // subsequent queries see the updated text.
            apply_vfs_changes(
                &mut db,
                &[VfsChange::modify(
                    id,
                    Arc::from("class Updated {}"),
                    Durability::MEDIUM,
                )],
            );
            assert!(
                !db.has_stale_load(),
                "{name}: new revision clears stale flag"
            );
            assert_eq!(sf.content(&db).as_ref(), "class Updated {}");
        }

        // A mismatched `SourceFile::content_hash` vs `LazyText::expected_hash`
        // must still invoke the loader so the repair event is reported.
        let slot_hash = ContentHash::of("class Slot {}");
        let loader = CountingLoader::new(|_| TextLoad::HashMismatch {
            actual: ContentHash::UNKNOWN,
        });
        let mut db = VlieDatabase::new();
        let id = FileId::new(9);
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create_lazy(
                id,
                LazyText::try_new(slot_hash, loader.clone()).unwrap(),
                Language::Java,
                SmolStr::new("src/Diverged.java"),
                Durability::MEDIUM,
            )],
        );
        let sf = db.lookup_file(id).unwrap();
        sf.set_content_hash(&mut db)
            .to(ContentHash::of("class Other {}"));
        let caught = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            let _ = sf.content(&db);
        }));
        assert!(matches!(caught, Err(salsa::Cancelled::Local)));
        assert_eq!(
            loader.calls(),
            1,
            "diverged input hash must still report through loader"
        );
    }

    #[test]
    fn cancellation_during_lazy_load_leaves_input_consistent() {
        let text = "class CancelledLoad {}";
        let hash = ContentHash::of(text);

        struct BlockingLoader {
            text: &'static str,
            calls: AtomicUsize,
            entered: Arc<Barrier>,
            release: Arc<Barrier>,
        }

        impl TextLoader for BlockingLoader {
            fn load(&self, _expected_hash: ContentHash) -> TextLoad {
                let n = self.calls.fetch_add(1, Ordering::AcqRel);
                if n == 0 {
                    self.entered.wait();
                    self.release.wait();
                }
                TextLoad::Loaded {
                    content: Arc::from(self.text),
                    undecodable: None,
                }
            }
        }

        // Case 1: Salsa revision cancellation (`PendingWrite`) observed while
        // the loader is blocked mid-load.
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let loader = Arc::new(BlockingLoader {
            text,
            calls: AtomicUsize::new(0),
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
        });
        let mut db = VlieDatabase::new();
        let id = FileId::new(3);
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create_lazy(
                id,
                LazyText::try_new(hash, loader.clone()).unwrap(),
                Language::Java,
                SmolStr::new("src/CancelledLoad.java"),
                Durability::MEDIUM,
            )],
        );
        let sf = db.lookup_file(id).unwrap();

        let reader_db = db.clone();
        let probe_db = db.clone();
        let reader = std::thread::spawn(move || {
            salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                let _ = sf.content(&reader_db);
            }))
        });
        entered.wait();
        let writer = std::thread::spawn(move || {
            db.trigger_cancellation();
            db
        });
        // Deterministically wait until the pending write is visible on the
        // current revision before releasing the loader barrier.
        while salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            probe_db.unwind_if_revision_cancelled();
        }))
        .is_ok()
        {
            std::thread::yield_now();
        }
        drop(probe_db);
        release.wait();
        let outcome = reader.join().unwrap();
        let db = writer.join().unwrap();
        assert!(
            matches!(outcome, Err(salsa::Cancelled::PendingWrite)),
            "mid-load pending write must unwind with PendingWrite, got {outcome:?}"
        );
        assert!(!sf.is_loaded(&db), "cancelled load must leave slot empty");
        assert_eq!(sf.content(&db).as_ref(), text);
        assert!(sf.is_loaded(&db));
        assert_eq!(loader.calls.load(Ordering::Acquire), 2);

        // Case 2: Finite-call cancellation (`CallCancellation`) triggered while
        // the loader is blocked mid-load.
        let entered2 = Arc::new(Barrier::new(2));
        let release2 = Arc::new(Barrier::new(2));
        let loader2 = Arc::new(BlockingLoader {
            text,
            calls: AtomicUsize::new(0),
            entered: Arc::clone(&entered2),
            release: Arc::clone(&release2),
        });
        let call = Arc::new(CallCancellation::default());
        let mut db2 = VlieDatabase::new();
        let id2 = FileId::new(4);
        apply_vfs_changes(
            &mut db2,
            &[VfsChange::create_lazy(
                id2,
                LazyText::try_new(hash, loader2.clone()).unwrap(),
                Language::Java,
                SmolStr::new("src/CallCancel.java"),
                Durability::MEDIUM,
            )],
        );
        let sf2 = db2.lookup_file(id2).unwrap();
        db2.set_call(Some(Arc::clone(&call)));
        let reader2_db = db2.clone();
        let reader2 = std::thread::spawn(move || {
            salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                let _ = sf2.content(&reader2_db);
            }))
        });
        entered2.wait();
        call.cancel();
        release2.wait();
        let outcome2 = reader2.join().unwrap();
        assert!(
            matches!(outcome2, Err(salsa::Cancelled::Local)),
            "mid-load call cancellation must unwind with Cancelled::Local, got {outcome2:?}"
        );
        assert!(!sf2.is_loaded(&db2), "cancelled load must leave slot empty");
        assert_eq!(loader2.calls.load(Ordering::Acquire), 1);

        // A fresh uncancelled handle loads the same input cleanly.
        db2.set_call(None);
        let fresh = db2.rebuild_into(VlieDatabase::new());
        assert_eq!(
            fresh.lookup_file(id2).unwrap().content(&fresh).as_ref(),
            text
        );
        assert!(fresh.lookup_file(id2).unwrap().is_loaded(&fresh));
    }

    #[test]
    fn source_text_and_lazy_text_constructors_and_debug_redact_content() {
        let hash = ContentHash::of("class X {}");
        let loader = CountingLoader::new(|_| TextLoad::Loaded {
            content: Arc::from("class X {}"),
            undecodable: None,
        });
        assert_eq!(
            SourceText::try_lazy(ContentHash::UNKNOWN, loader.clone()).unwrap_err(),
            LazyTextError::UnknownHash
        );
        assert!(!LazyTextError::UnknownHash.to_string().is_empty());

        let lazy_text = SourceText::try_lazy(hash, loader).unwrap();
        assert!(lazy_text.is_lazy());
        assert!(!lazy_text.is_loaded());
        if let SourceText::Lazy(ref lazy) = lazy_text {
            assert_eq!(lazy.expected_hash(), hash);
            let dbg = format!("{lazy:?}");
            assert!(dbg.contains("LazyText") && dbg.contains("loaded: false"));
        } else {
            panic!("expected Lazy variant");
        }

        let loaded = SourceText::loaded("class Y {}");
        assert!(!loaded.is_lazy());
        assert!(loaded.is_loaded());
        assert_eq!(SourceText::from(String::from("class Y {}")), loaded);
    }
}
