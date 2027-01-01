// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit ownership leases for persistent store environments.
//!
//! Every user of a [`Store`] owns an explicit lease that keeps the LMDB
//! environment open in the process-local registry while needed:
//! - [`StoreLease`] (`LeaseKind::Session` or `LeaseKind::Worktree`) for live
//!   sessions and workspace checkouts;
//! - [`ReaderLease`] for concurrent live readers (persisted handles, query-time
//!   cache lookups, and live inspection);
//! - [`PublisherLease`] for archive content publishers, tracking the committed
//!   retirement sequence at publication start through both in-process state and
//!   per-process files under `publishers/` so `retired:` markers are pruned
//!   only once no pre-retirement local or peer publisher can still arrive;
//! - `RecoveryLease` for the OS-level `recovery.lock` file lock.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(feature = "test-utils")]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use crate::lock::read_holder;
use crate::{Store, StoreError, Writer};

/// Subdirectory inside a format directory holding per-process publisher
/// liveness lock files (`p-*.lock`) and atomic epoch records (`p-*.seq`).
pub(crate) const PUBLISHERS_DIR: &str = "publishers";

/// Whether `name` is a recognized per-process file inside `publishers/`,
/// including temporary `t-*.lock` files staged during store open.
pub fn is_publisher_lease_file(name: &str) -> bool {
    (name.starts_with("p-") || name.starts_with("t-"))
        && (name.ends_with(".lock") || name.ends_with(".seq"))
}

/// Role of a long-lived [`StoreLease`] keeping an environment open.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LeaseKind {
    /// Held by a live daemon, LSP, CLI, or library-cache session.
    Session,
    /// Held by a workspace checkout or worktree view.
    Worktree,
}

/// Snapshot of active typed leases currently held on a [`Store`].
#[cfg(feature = "test-utils")]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LeaseCounts {
    /// Active [`LeaseKind::Session`] leases.
    pub sessions: usize,
    /// Active [`LeaseKind::Worktree`] leases.
    pub worktrees: usize,
    /// Active [`ReaderLease`] handles.
    pub readers: usize,
    /// Active [`PublisherLease`] handles.
    pub publishers: usize,
}

#[cfg(feature = "test-utils")]
#[derive(Default)]
pub(crate) struct LeaseCounters {
    sessions: AtomicUsize,
    worktrees: AtomicUsize,
    readers: AtomicUsize,
    publishers: AtomicUsize,
}

#[cfg(feature = "test-utils")]
impl LeaseCounters {
    pub(crate) fn snapshot(&self) -> LeaseCounts {
        LeaseCounts {
            sessions: self.sessions.load(Ordering::Relaxed),
            worktrees: self.worktrees.load(Ordering::Relaxed),
            readers: self.readers.load(Ordering::Relaxed),
            publishers: self.publishers.load(Ordering::Relaxed),
        }
    }

    fn acquire(&self, kind: LeaseKind) {
        self.counter(kind).fetch_add(1, Ordering::Relaxed);
    }

    fn release(&self, kind: LeaseKind) {
        self.counter(kind).fetch_sub(1, Ordering::Relaxed);
    }

    fn counter(&self, kind: LeaseKind) -> &AtomicUsize {
        match kind {
            LeaseKind::Session => &self.sessions,
            LeaseKind::Worktree => &self.worktrees,
        }
    }
}

impl Store {
    /// Acquire a [`StoreLease`] with role `kind` on this open environment.
    pub fn lease(self: &Arc<Self>, kind: LeaseKind) -> StoreLease {
        StoreLease::new(Arc::clone(self), kind)
    }

    /// Consume an owned handle into a [`StoreLease`] with role `kind` without
    /// an extra reference-count clone.
    pub fn into_lease(self: Arc<Self>, kind: LeaseKind) -> StoreLease {
        StoreLease::new(self, kind)
    }

    /// Acquire a [`ReaderLease`] that keeps this environment open while a
    /// reader uses it.
    pub fn reader_lease(self: &Arc<Self>) -> ReaderLease {
        ReaderLease::new(Arc::clone(self))
    }

    /// Acquire a [`PublisherLease`] on this environment anchored to the latest
    /// committed archive retirement sequence without waiting on `writer.lock`
    /// or writing LMDB.
    ///
    /// # Errors
    ///
    /// Returns `Err` if the store is corrupt, its retirement metadata is
    /// malformed, or the process's publisher epoch record cannot be updated.
    pub fn publisher_lease(self: &Arc<Self>) -> Result<PublisherLease, StoreError> {
        PublisherLease::acquire(Arc::clone(self))
    }

    /// Snapshot of active typed leases currently held on this environment in
    /// this process.
    #[cfg(feature = "test-utils")]
    pub fn lease_counts(&self) -> LeaseCounts {
        self.leases.snapshot()
    }

    /// Run `f` inside one write transaction using `leases`, pruning any
    /// archive retirement markers that no remaining publisher lease can still
    /// need before committing. All `leases` are dropped whether the write
    /// succeeds or fails.
    ///
    /// # Errors
    ///
    /// Returns `Err` when any lease belongs to another store environment, or
    /// when `f` or the LMDB transaction fails.
    pub fn publish_with_leases<R>(
        &self,
        leases: Vec<PublisherLease>,
        mut f: impl FnMut(&mut Writer<'_, '_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        if !leases
            .iter()
            .all(|lease| std::ptr::eq(Arc::as_ptr(&lease.store), self))
        {
            return Err(StoreError::Encoding(
                "publisher lease belongs to another store environment".into(),
            ));
        }
        let ids: Vec<u64> = leases.iter().map(PublisherLease::id).collect();
        let result = self.write(|w| {
            let output = f(w)?;
            w.prune_retired_archives_excluding(&ids)?;
            Ok(output)
        });
        drop(leases);
        result
    }

    /// Prune archive retirement markers that no active publisher lease in this
    /// process or any peer process can still need.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the write transaction fails.
    pub fn prune_retired_archives(&self) -> Result<usize, StoreError> {
        self.write(|w| w.prune_retired_archives())
    }

    /// Number of `retired:` archive markers currently recorded in `meta`.
    #[cfg(feature = "test-utils")]
    pub fn retired_archive_count(&self) -> Result<usize, StoreError> {
        self.read(|txn| self.count_retired_archives(txn))
    }
}

/// An explicit session or worktree lease keeping a [`Store`] open.
#[derive(Debug)]
pub struct StoreLease {
    store: Arc<Store>,
    kind: LeaseKind,
}

impl StoreLease {
    pub(crate) fn new(store: Arc<Store>, kind: LeaseKind) -> Self {
        #[cfg(feature = "test-utils")]
        store.leases.acquire(kind);
        Self { store, kind }
    }

    /// The leased store environment.
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// Whether this lease belongs to a session or a worktree.
    pub fn kind(&self) -> LeaseKind {
        self.kind
    }

    /// Acquire a [`ReaderLease`] on the same environment.
    pub fn reader(&self) -> ReaderLease {
        self.store.reader_lease()
    }

    /// Acquire a [`PublisherLease`] on the same environment.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the store cannot register a tracked publisher lease.
    pub fn publisher(&self) -> Result<PublisherLease, StoreError> {
        self.store.publisher_lease()
    }
}

impl Clone for StoreLease {
    fn clone(&self) -> Self {
        Self::new(Arc::clone(&self.store), self.kind)
    }
}

impl Drop for StoreLease {
    fn drop(&mut self) {
        #[cfg(feature = "test-utils")]
        self.store.leases.release(self.kind);
    }
}

/// A lease held by a live reader while reading from a [`Store`].
#[derive(Debug)]
pub struct ReaderLease {
    store: Arc<Store>,
}

impl ReaderLease {
    pub(crate) fn new(store: Arc<Store>) -> Self {
        #[cfg(feature = "test-utils")]
        store.leases.readers.fetch_add(1, Ordering::Relaxed);
        Self { store }
    }

    /// The leased store environment.
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }
}

impl Clone for ReaderLease {
    fn clone(&self) -> Self {
        Self::new(Arc::clone(&self.store))
    }
}

impl Drop for ReaderLease {
    fn drop(&mut self) {
        #[cfg(feature = "test-utils")]
        self.store.leases.readers.fetch_sub(1, Ordering::Relaxed);
    }
}

static INSTANCE_NONCE: AtomicU64 = AtomicU64::new(1);

/// Encode a peer minimum sequence with its bitwise complement so a peer
/// reading the 16-byte record without locking can detect any torn write.
pub fn encode_seq_record(seq: u64) -> [u8; 16] {
    let mut record = [0u8; 16];
    record[..8].copy_from_slice(&seq.to_le_bytes());
    record[8..].copy_from_slice(&(!seq).to_le_bytes());
    record
}

/// Decode a 16-byte `(seq, !seq)` peer epoch record.
fn decode_seq_record(bytes: &[u8]) -> Option<u64> {
    if bytes.len() != 16 {
        return None;
    }
    let a = u64::from_le_bytes(bytes[..8].try_into().ok()?);
    let b = u64::from_le_bytes(bytes[8..].try_into().ok()?);
    (a == !b).then_some(a)
}

fn write_seq_record(file: &mut File, seq: u64) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&encode_seq_record(seq))?;
    Ok(())
}

/// In-process publisher lease state plus this open environment's crash-safe
/// cross-process epoch files under `publishers/`.
pub struct PublisherRegistry {
    publishers_dir: PathBuf,
    prefix: String,
    lock_path: PathBuf,
    seq_path: PathBuf,
    state: Mutex<PublisherState>,
}

struct PublisherState {
    next_id: u64,
    active: FxHashMap<u64, u64>,
    published_seq: u64,
    lock_file: Option<File>,
    seq_file: Option<File>,
}

impl PublisherRegistry {
    pub fn open(dir: &Path) -> Result<Self, StoreError> {
        let publishers_dir = dir.join(PUBLISHERS_DIR);
        std::fs::create_dir_all(&publishers_dir)?;
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let counter = INSTANCE_NONCE.fetch_add(1, Ordering::Relaxed);
        let nonce = nanos.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ counter;
        let prefix = format!("p-{pid}-{nonce:016x}");
        let staging_lock_path = publishers_dir.join(format!("t-{pid}-{nonce:016x}.lock"));
        let lock_path = publishers_dir.join(format!("{prefix}.lock"));
        let seq_path = publishers_dir.join(format!("{prefix}.seq"));

        // Create and exclusively lock under a staging `t-*.lock` name ignored
        // by peer scans, initialize `.seq`, then atomically rename to
        // `p-*.lock` while holding the lock so a concurrent peer scan can
        // never see this file unlocked and unlink a live opener's inode.
        let lock_file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&staging_lock_path)?;
        if let Err(error) = lock_file.try_lock().map_err(std::io::Error::from) {
            drop(lock_file);
            let _ = std::fs::remove_file(&staging_lock_path);
            return Err(error.into());
        }

        let seq_result = (|| -> std::io::Result<File> {
            let mut seq_file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&seq_path)?;
            write_seq_record(&mut seq_file, u64::MAX)?;
            std::fs::rename(&staging_lock_path, &lock_path)?;
            Ok(seq_file)
        })();
        let seq_file = match seq_result {
            Ok(seq_file) => seq_file,
            Err(error) => {
                drop(lock_file);
                let _ = std::fs::remove_file(&staging_lock_path);
                let _ = std::fs::remove_file(&seq_path);
                return Err(error.into());
            }
        };

        Ok(Self {
            publishers_dir,
            prefix,
            lock_path,
            seq_path,
            state: Mutex::new(PublisherState {
                next_id: 1,
                active: FxHashMap::default(),
                published_seq: u64::MAX,
                lock_file: Some(lock_file),
                seq_file: Some(seq_file),
            }),
        })
    }

    /// Reserve a provisional publisher entry pinned at a lower bound no higher
    /// than the committed LMDB sequence, publishing it to `.seq` BEFORE the
    /// caller reads LMDB `retire-seq`.
    fn begin_registration(&self) -> Result<u64, StoreError> {
        let mut state = self.state.lock();
        let provisional = state.active.values().copied().min().unwrap_or(0);
        if state.published_seq != provisional {
            let Some(seq_file) = state.seq_file.as_mut() else {
                return Err(StoreError::Io(std::io::Error::other(
                    "store publisher lease file is closed",
                )));
            };
            write_seq_record(seq_file, provisional)?;
            state.published_seq = provisional;
        }
        let id = state.next_id;
        state.next_id = state.next_id.wrapping_add(1).max(1);
        state.active.insert(id, provisional);
        Ok(id)
    }

    /// Refine a provisionally registered publisher entry to the committed
    /// LMDB `retire-seq` observed after pinning the lower bound.
    fn finish_registration(&self, id: u64, committed_seq: u64) -> Result<(), StoreError> {
        let mut state = self.state.lock();
        state.active.insert(id, committed_seq);
        let new_min = state.active.values().copied().min().unwrap_or(u64::MAX);
        if state.published_seq != new_min {
            let Some(seq_file) = state.seq_file.as_mut() else {
                state.active.remove(&id);
                return Err(StoreError::Io(std::io::Error::other(
                    "store publisher lease file is closed",
                )));
            };
            if let Err(error) = write_seq_record(seq_file, new_min) {
                state.active.remove(&id);
                let fallback = state.active.values().copied().min().unwrap_or(u64::MAX);
                if let Some(file) = state.seq_file.as_mut() {
                    let _ = write_seq_record(file, fallback);
                    state.published_seq = fallback;
                }
                return Err(error.into());
            }
            state.published_seq = new_min;
        }
        Ok(())
    }

    /// Unregister a publisher lease and publish the updated minimum sequence.
    pub(crate) fn unregister(&self, id: u64) {
        let mut state = self.state.lock();
        state.active.remove(&id);
        let new_min = state.active.values().copied().min().unwrap_or(u64::MAX);
        if state.published_seq != new_min
            && let Some(seq_file) = state.seq_file.as_mut()
        {
            if let Err(error) = write_seq_record(seq_file, new_min) {
                tracing::debug!(%error, "could not update store publisher epoch file");
            } else {
                state.published_seq = new_min;
            }
        }
    }

    /// Release and remove this open environment's publisher files during
    /// `Store::drop` after LMDB has closed.
    pub fn release_files(&self) {
        let mut state = self.state.lock();
        if let Some(seq_file) = state.seq_file.as_mut() {
            let _ = write_seq_record(seq_file, u64::MAX);
        }
        state.published_seq = u64::MAX;
        drop(state.seq_file.take());
        drop(state.lock_file.take());
        drop(state);
        let _ = std::fs::remove_file(&self.seq_path);
        let _ = std::fs::remove_file(&self.lock_path);
    }

    /// Compute the safe pruning cutoff across all remaining local leases
    /// (excluding `excluding`) and all live peer processes under `publishers/`.
    ///
    /// Called only inside a write transaction holding `writer.lock`. Any
    /// `retired:` marker with `retired_at <= cutoff` has no remaining local or
    /// peer publisher lease with `started_seq < retired_at` and may be pruned.
    /// Dead peer files whose `.lock` is free are cleaned up automatically.
    pub(crate) fn retirement_cutoff(&self, excluding: &[u64]) -> u64 {
        let local_min = {
            let state = self.state.lock();
            state
                .active
                .iter()
                .filter(|(id, _)| !excluding.contains(id))
                .map(|(_, &seq)| seq)
                .min()
                .unwrap_or(u64::MAX)
        };
        if local_min == 0 {
            return 0;
        }
        let peer_min = scan_peer_publishers(&self.publishers_dir, &self.prefix);
        local_min.min(peer_min)
    }

    #[cfg(feature = "test-utils")]
    pub(crate) fn publishers_dir(&self) -> &Path {
        &self.publishers_dir
    }
}

/// Inspect all peer `p-*.lock` / `p-*.seq` pairs in `dir` other than
/// `own_prefix`, cleaning up dead peers and returning the lowest active
/// publisher sequence across all live peers (`u64::MAX` when none are active,
/// or `0` conservatively if a live peer's epoch cannot be verified).
fn scan_peer_publishers(dir: &Path, own_prefix: &str) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut min_seq = u64::MAX;
    for entry in entries {
        let Ok(entry) = entry else {
            return 0;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(prefix) = name.strip_suffix(".lock") else {
            continue;
        };
        if !prefix.starts_with("p-") || prefix == own_prefix {
            continue;
        }
        let lock_path = entry.path();
        let seq_path = dir.join(format!("{prefix}.seq"));
        let file = match OpenOptions::new().read(true).write(true).open(&lock_path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return 0,
        };
        match file.try_lock() {
            Ok(()) => {
                // Dead or already-closed peer: reclaim its stale files.
                let _ = file.unlock();
                drop(file);
                let _ = std::fs::remove_file(&seq_path);
                let _ = std::fs::remove_file(&lock_path);
            }
            Err(TryLockError::WouldBlock) => {
                let peer_seq = std::fs::read(&seq_path)
                    .ok()
                    .and_then(|bytes| decode_seq_record(&bytes))
                    .unwrap_or(0);
                min_seq = min_seq.min(peer_seq);
            }
            Err(TryLockError::Error(_)) => return 0,
        }
    }
    min_seq
}

/// A lease held by an archive content publisher from the moment it begins
/// producing content until it publishes or gives up.
///
/// Keeping this lease alive prevents retirement markers created after it began
/// from being pruned before this publisher commits or drops.
#[derive(Debug)]
pub struct PublisherLease {
    store: Arc<Store>,
    id: u64,
    #[cfg(feature = "test-utils")]
    started_seq: u64,
}

impl PublisherLease {
    pub(crate) fn acquire(store: Arc<Store>) -> Result<Self, StoreError> {
        let id = store.publishers.begin_registration()?;
        struct Guard<'a> {
            registry: &'a PublisherRegistry,
            id: u64,
            armed: bool,
        }
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                if self.armed {
                    self.registry.unregister(self.id);
                }
            }
        }
        let mut guard = Guard {
            registry: &store.publishers,
            id,
            armed: true,
        };
        let started_seq = store.read_retire_seq_strict()?;
        store.publishers.finish_registration(id, started_seq)?;
        guard.armed = false;
        drop(guard);
        #[cfg(feature = "test-utils")]
        store.leases.publishers.fetch_add(1, Ordering::Relaxed);
        Ok(Self {
            store,
            id,
            #[cfg(feature = "test-utils")]
            started_seq,
        })
    }

    /// The leased store environment.
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// The store's committed archive retirement sequence when this publisher
    /// began.
    #[cfg(feature = "test-utils")]
    pub fn started_sequence(&self) -> u64 {
        self.started_seq
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// Commit archive content in one write transaction and prune any retirement
    /// markers that no remaining publisher lease can still need.
    ///
    /// Consumes this lease so whether publication succeeds or fails, no lease
    /// is left behind.
    ///
    /// # Errors
    ///
    /// Returns `Err` when `f` or the LMDB transaction fails.
    pub fn publish<R>(
        self,
        mut f: impl FnMut(&mut Writer<'_, '_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let id = self.id;
        let result = self.store.write(|w| {
            let output = f(w)?;
            w.prune_retired_archives_excluding(&[id])?;
            Ok(output)
        });
        drop(self);
        result
    }
}

impl Drop for PublisherLease {
    fn drop(&mut self) {
        self.store.publishers.unregister(self.id);
        #[cfg(feature = "test-utils")]
        self.store.leases.publishers.fetch_sub(1, Ordering::Relaxed);
    }
}

/// OS-level lease on `recovery.lock` preventing file replacement underneath a
/// live environment or reader.
pub(crate) struct RecoveryLease {
    file: File,
}

impl RecoveryLease {
    /// Open or create `recovery.lock` in `dir` and take a shared lease.
    pub(crate) fn open_shared(dir: &Path) -> Result<Self, StoreError> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("recovery.lock"))?;
        file.try_lock_shared().map_err(std::io::Error::from)?;
        Ok(Self { file })
    }

    /// Upgrade to an exclusive lease to clear corrupt files when `marker`
    /// exists, then return to a shared lease.
    pub(crate) fn recover_if_corrupt(
        &mut self,
        dir: &Path,
        marker: &Path,
    ) -> Result<(), StoreError> {
        if !marker.try_exists()? {
            return Ok(());
        }
        self.file.unlock()?;
        self.file.try_lock().map_err(std::io::Error::from)?;
        if marker.try_exists()? {
            for name in ["data.mdb", "lock.mdb", "corrupt"] {
                match std::fs::remove_file(dir.join(name)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
            }
        }
        self.file.unlock()?;
        self.file.try_lock_shared().map_err(std::io::Error::from)?;
        Ok(())
    }

    /// Take a shared lease on an existing `recovery.lock` without creating it.
    pub(crate) fn lock_existing_shared(dir: &Path) -> Result<Self, StoreError> {
        let path = dir.join("recovery.lock");
        let file = File::options().read(true).open(&path)?;
        match file.try_lock_shared() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => Err(StoreError::ReadOnly {
                holder: read_holder(&path),
            }),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// Take an exclusive lease on an existing `recovery.lock` without creating it.
    pub(crate) fn lock_existing_exclusive(dir: &Path) -> Result<Self, StoreError> {
        let path = dir.join("recovery.lock");
        let file = File::options().read(true).write(true).open(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => Err(StoreError::ReadOnly {
                holder: read_holder(&path),
            }),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// Non-blockingly take an exclusive lease on an existing `recovery.lock`
    /// for directory pruning, returning `None` if missing or held.
    pub(crate) fn try_lock_existing_exclusive(dir: &Path) -> Option<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join("recovery.lock"))
            .ok()?;
        file.try_lock().ok()?;
        Some(Self { file })
    }
}
