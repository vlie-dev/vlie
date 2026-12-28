// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The persistent store: one LMDB environment holding Vlie's indexes and
//! caches across restarts (ADR-0434).
//!
//! The store holds inputs to the in-memory Salsa graph and never the graph
//! itself (REQ-1041): item trees and index entries keyed by a file's content
//! hash, some with its path in the worktree, and library stubs and indexes
//! keyed by archive content hash. A caller uses a value only when the key's
//! content hash matches, so a result never depends on whether the store was
//! warm (REQ-8304).
//!
//! The worktrees of one repository share one store (REQ-6223). No key names
//! the worktree that wrote an entry, each checkout records the content its
//! files hold, and [`Store::reclaim`] removes what none of them needs.
//!
//! LMDB gives the crash and concurrency behavior directly. A write
//! transaction commits atomically, so a killed writer leaves the last
//! committed state (REQ-9898). Readers never block, and one writer at a time
//! is serialized across processes, so the server and a `vlie check` run share
//! one store (REQ-9899). An instance waits at most two seconds for the write
//! lock a peer holds, and runs read-only past that (REQ-8634); the operating
//! system releases the lock of a process that died, so a dead holder never
//! leaves it stale (REQ-8635).
//!
//! Every value carries an xxHash3 checksum of its payload. LMDB trusts the
//! bytes it maps, so a value whose checksum fails marks the store corrupt: the
//! read reports a miss, every later read in the process misses, and the next
//! open clears the store and rebuilds it (REQ-8628).
//!
//! Builds of different value formats share one store (ADR-9996): each process
//! declares the version it reads and writes a table in, and the store keeps
//! that version's entries under their own key prefix, so no build clears or
//! reads another's (REQ-1162).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Online compaction keeps recent entries and prunes obsolete versions. | pure data structure or algorithm | REQ-1162 | `tests::compaction_prunes_obsolete_versions_without_discarding_current_entries` |
//! | Reclaim removes only entries no checkout references that are older than the limit. | pure data structure or algorithm | REQ-6223 | `reclaim::tests::reclaim_removes_only_old_entries_no_checkout_references` |

mod format_version;
mod lock;
mod open;
mod reclaim;
mod references;
mod retention;
pub mod rkyv_with;
mod sys;
mod table;
mod writer;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use self::lock::{LockError, WRITE_LOCK_TIMEOUT, WriteLocks, WriterLock};

use heed::types::Bytes;
use heed::{Database, Env};
use parking_lot::{Mutex, RwLock};
use rkyv::api::high::{HighDeserializer, HighValidator};
use rkyv::rancor::Error;
use rkyv::{Archive, Archived, Deserialize};
use rustc_hash::{FxBuildHasher, FxHashMap};

pub use self::reclaim::{RetireClaims, UNREFERENCED_RETENTION};
pub use self::references::{Checkout, CheckoutId, FileReference};
pub use self::table::{Keying, Table, archive_key, content_key, path_identity, path_key};
pub use self::writer::Writer;

/// One database per [`Table`], indexed by the table.
type Tables = [Db; Table::ALL.len()];

pub use format_version::STORE_FORMAT_VERSION;

/// How many versions of one table a store keeps: the most recently declared
/// ones, so a version no build uses any more is removed and a shared cache
/// holds at most this many builds' entries (ADR-9996).
const RETAINED_VERSIONS: usize = 4;

/// Bytes of checksum in front of every value.
const CHECKSUM_LEN: usize = 8;

/// The meta key prefix recording when each version of a table was last
/// declared: `used:<table>:` then the version's four big-endian bytes.
const META_USED: &str = "used:";

/// Why a store operation failed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// LMDB or the file system refused the operation.
    #[error("store error: {0}")]
    Lmdb(#[from] heed::Error),
    /// The store directory couldn't be created.
    #[error("store directory error: {0}")]
    Io(#[from] std::io::Error),
    /// A value couldn't be encoded or decoded.
    #[error("store encoding error: {0}")]
    Encoding(String),
    /// Another instance held the write lock past the time a write waits for
    /// it, so this one runs in cache-read-only mode until a write finds the
    /// lock free (REQ-8634).
    #[error("store is read-only: another instance (process {holder}) holds the write lock")]
    ReadOnly {
        /// The process that recorded itself in the lock file, or `unknown`.
        holder: String,
    },
    /// A mapping or value failed validation. The next open rebuilds the store.
    #[error("store integrity check failed for {table}")]
    Corrupt {
        /// The table the value was read from.
        table: &'static str,
    },
}

type Db = Database<'static, Bytes, Bytes>;

/// One open LMDB environment and its tables.
pub struct Store {
    env: &'static Env,
    tables: Tables,
    meta: Db,
    /// Held shared by every transaction and exclusively by a map resize,
    /// because LMDB resizes the map only with no transaction active.
    gate: RwLock<sys::Mapping>,
    corrupt: AtomicBool,
    guard: sys::Guard,
    // Prevent recovery from replacing files underneath a live peer.
    _lease: std::fs::File,
    /// The write lock file, locked by the one writer of every process at a
    /// time; the mutex serializes this process's threads, because one file
    /// handle can't tell them apart.
    write_lock: WriteLocks,
    /// Whether the last write waited the full timeout for a peer's write
    /// lock, so writes fail at once until one finds the lock free.
    read_only: AtomicBool,
    /// The reader slots of dead processes this open cleared.
    stale_readers: usize,
    /// The value format version this process declared for each table; every
    /// key of the table is read and written under it.
    versions: [AtomicU32; Table::ALL.len()],
    /// How the reclaim pass drops claims from each table that records them.
    retire: [OnceLock<RetireClaims>; Table::ALL.len()],
    path: PathBuf,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").field("path", &self.path).finish()
    }
}

/// Fully initialized environments shared by this process.
static OPEN_STORES: Mutex<FxHashMap<PathBuf, Arc<Store>>> =
    Mutex::new(FxHashMap::with_hasher(FxBuildHasher));

impl Store {
    /// The directory the environment lives in.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether this instance runs in cache-read-only mode, because a peer
    /// held the write lock past the time a write waits for it (REQ-8634).
    /// Reads work as usual, writes fail with [`StoreError::ReadOnly`], and a
    /// write that finds the lock free ends the mode.
    pub fn is_read_only(&self) -> bool {
        self.read_only.load(Ordering::Relaxed)
    }

    /// How many reader slots of dead processes opening this store cleared.
    #[doc(hidden)]
    pub fn stale_readers_cleared(&self) -> usize {
        self.stale_readers
    }

    /// Whether a read in this process found a value failing its checksum.
    pub fn is_corrupt(&self) -> bool {
        self.corrupt.load(Ordering::Relaxed)
    }

    /// Read and write `table` in value format `version` from now on, and
    /// remove the versions of it no build declared recently.
    ///
    /// The crate that writes a table owns its value format, and a process
    /// declares it once before any read. Entries of other versions stay, for
    /// the builds that use them, and are invisible here, so a build of
    /// another format sharing the store neither clears nor reads this one's
    /// (REQ-1162). The store keeps the four versions of the table declared
    /// most recently and deletes the entries of the rest.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the write transaction fails.
    pub fn use_table_version(&self, table: Table, version: u32) -> Result<(), StoreError> {
        self.versions[table.index()].store(version, Ordering::Relaxed);
        let prefix = format!("{META_USED}{}:", table.name());
        let mut used_key = prefix.clone().into_bytes();
        used_key.extend_from_slice(&version.to_be_bytes());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let recorded = self.write(|w| {
            self.meta.put(w.txn, &used_key, &now.to_le_bytes())?;
            self.prune_versions(w, table, &prefix)?;
            Ok(())
        });
        match recorded {
            // The declaration holds in this process; the record of it and
            // the removal of old versions wait for a writer.
            Err(StoreError::ReadOnly { .. }) => Ok(()),
            other => other,
        }
    }

    /// Reclaim obsolete version records and long unreferenced entries in each
    /// opened store and release dead reader slots so LMDB can reuse their
    /// pages. The live mapping retains its identity for other processes.
    ///
    /// Returns every maintenance failure after attempting all open stores.
    pub fn compact_open_stores() -> Vec<StoreError> {
        let stores: Vec<_> = OPEN_STORES.lock().values().cloned().collect();
        stores
            .into_iter()
            .filter_map(|store| store.compact().err())
            .collect()
    }

    fn compact(&self) -> Result<(), StoreError> {
        self.env.clear_stale_readers()?;
        self.write(|writer| {
            for table in Table::ALL {
                let prefix = format!("{META_USED}{}:", table.name());
                self.prune_versions(writer, table, &prefix)?;
            }
            Ok(())
        })?;
        self.reclaim(UNREFERENCED_RETENTION)?;
        let _gate = self.gate.read();
        self.env.force_sync()?;
        Ok(())
    }

    fn prune_versions(
        &self,
        w: &mut Writer<'_, '_>,
        table: Table,
        prefix: &str,
    ) -> Result<(), StoreError> {
        let mut declared: Vec<(u64, Vec<u8>)> = self
            .meta
            .prefix_iter(w.txn, prefix.as_bytes())?
            .map(|entry| {
                entry.map(|(key, at)| {
                    let at = at.try_into().map_or(0, u64::from_le_bytes);
                    (at, key.to_vec())
                })
            })
            .collect::<Result<_, _>>()?;
        declared.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        for (_, key) in declared.into_iter().skip(RETAINED_VERSIONS) {
            let old = &key[prefix.len()..];
            let db = self.tables[table.index()];
            let doomed: Vec<Vec<u8>> = db
                .prefix_iter(w.txn, old)?
                .map(|entry| entry.map(|(k, _)| k.to_vec()))
                .collect::<Result<_, _>>()?;
            for k in doomed {
                db.delete(w.txn, &k)?;
            }
            self.meta.delete(w.txn, &key)?;
        }
        Ok(())
    }

    /// `key` under the version this process declared for `table`.
    fn versioned(&self, table: Table, key: &[u8]) -> Vec<u8> {
        let version = self.versions[table.index()].load(Ordering::Relaxed);
        let mut out = Vec::with_capacity(4 + key.len());
        out.extend_from_slice(&version.to_be_bytes());
        out.extend_from_slice(key);
        out
    }

    /// The value stored under `key`, decoded, or `None` on a miss.
    ///
    /// A value that fails its checksum or doesn't decode is a miss, and the
    /// first marks the store corrupt.
    pub fn get<T>(&self, table: Table, key: &[u8]) -> Option<T>
    where
        T: Archive,
        Archived<T>: for<'a> rkyv::bytecheck::CheckBytes<HighValidator<'a, Error>>
            + Deserialize<T, HighDeserializer<Error>>,
    {
        self.access::<T, _>(table, key, |v| rkyv::deserialize::<T, Error>(v).ok())
            .flatten()
    }

    /// Validate a type-erased index. A failed structural check invalidates the store.
    pub fn get_checked(&self, table: Table, key: &[u8], check: impl FnOnce(&[u8]) -> bool) -> bool {
        match self.get_with(table, key, check) {
            Some(false) => {
                self.mark_corrupt(table.name());
                false
            }
            result => result.unwrap_or(false),
        }
    }

    /// Borrow a checked archive only for the lifetime of the read transaction.
    pub fn access<T: Archive, R>(
        &self,
        table: Table,
        key: &[u8],
        f: impl FnOnce(&Archived<T>) -> R,
    ) -> Option<R>
    where
        Archived<T>: for<'a> rkyv::bytecheck::CheckBytes<HighValidator<'a, Error>>,
    {
        self.get_with(table, key, |bytes| {
            match rkyv::access::<Archived<T>, Error>(bytes) {
                Ok(value) => Some(f(value)),
                Err(_) => {
                    self.mark_corrupt(table.name());
                    None
                }
            }
        })
        .flatten()
    }

    /// Probe which of `tables` hold an entry for each key in `keys`, in a
    /// single LMDB read transaction without copying or decoding any payload.
    ///
    /// Returns one [`Table::bit`] bitmask per key in `keys`. Returns all zeroes
    /// if the store is marked corrupt or a read transaction cannot open.
    pub fn present_masks(&self, keys: &[Vec<u8>], tables: &[Table]) -> Vec<u16> {
        let mut masks = vec![0u16; keys.len()];
        if self.is_corrupt() || keys.is_empty() || tables.is_empty() {
            return masks;
        }
        let table_info: Vec<(Table, u16, [u8; 4])> = tables
            .iter()
            .map(|&t| {
                let version = self.versions[t.index()].load(Ordering::Relaxed);
                (t, t.bit(), version.to_be_bytes())
            })
            .collect();
        let result = self.read(|txn| {
            let mut buf = Vec::new();
            for (slot, key) in keys.iter().enumerate() {
                let mut mask = 0u16;
                for &(table, bit, version_bytes) in &table_info {
                    buf.clear();
                    buf.extend_from_slice(&version_bytes);
                    buf.extend_from_slice(key);
                    if self.db_get_exists(self.tables[table.index()], txn, &buf)? {
                        mask |= bit;
                    }
                }
                masks[slot] = mask;
            }
            Ok(())
        });
        if let Err(e) = result {
            tracing::debug!("store presence scan failed: {e}");
            masks.fill(0);
        }
        masks
    }

    /// [`Store::get_with`] for every key of `keys`, in one read transaction:
    /// one result per key, in order, `None` for a miss.
    ///
    /// A key that fails its checksum marks the store corrupt and reads as a
    /// miss, as does every key once the store is corrupt.
    pub fn get_each_with<K: AsRef<[u8]>, R>(
        &self,
        table: Table,
        keys: &[K],
        mut f: impl FnMut(&[u8]) -> R,
    ) -> Vec<Option<R>> {
        let mut found: Vec<Option<R>> = keys.iter().map(|_| None).collect();
        if self.is_corrupt() || keys.is_empty() {
            return found;
        }
        let result = self.read(|txn| {
            for (slot, key) in found.iter_mut().zip(keys) {
                let key = self.versioned(table, key.as_ref());
                if let Some(payload) = self.db_get_verified(table, txn, &key)? {
                    *slot = Some(f(&payload));
                }
            }
            Ok(())
        });
        match result {
            Ok(()) => {}
            Err(e) => {
                tracing::debug!("store read failed: {e}");
                found.iter_mut().for_each(|slot| *slot = None);
            }
        }
        found
    }

    /// Call `f` with the verified payload stored under `key`, or return `None`
    /// on a miss.
    pub fn get_with<R>(&self, table: Table, key: &[u8], f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        if self.is_corrupt() {
            return None;
        }
        let key = self.versioned(table, key);
        let result = self.read(|txn| {
            Ok(self
                .db_get_verified(table, txn, &key)?
                .map(|payload| f(&payload)))
        });
        match result {
            Ok(value) => value,
            Err(e) => {
                tracing::debug!("store read failed: {e}");
                None
            }
        }
    }

    /// Run `f` in one write transaction and commit it.
    ///
    /// Every write `f` makes commits together or not at all, so a process
    /// killed in the middle leaves the store as it was before (REQ-9898). A
    /// write that fills the map grows it and runs `f` again.
    ///
    /// # Errors
    ///
    /// Returns `Err` when `f` fails or the transaction can't commit.
    pub fn write<R>(
        &self,
        mut f: impl FnMut(&mut Writer<'_, '_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        loop {
            let attempt = {
                let gate = self.gate.read();
                self.try_write(*gate, &mut f)
            };
            match attempt {
                Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapFull))) => self.grow()?,
                Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapResized))) => {
                    self.adopt_map_size()?;
                }
                other => return other,
            }
        }
    }

    fn try_write<R>(
        &self,
        mapping: sys::Mapping,
        f: &mut impl FnMut(&mut Writer<'_, '_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        self.guarded(mapping, || {
            self.check_extent()?;
            // Held until the transaction ends, so the wait for LMDB's own
            // writer mutex is never the one that stalls.
            let _writer = self.lock_writer()?;
            let mut txn = self.env.write_txn()?;
            let result = f(&mut Writer {
                store: self,
                txn: &mut txn,
            });
            // Pages read as zeros after a fault must never reach the file.
            if sys::faulted() {
                return Err(self.corrupt_map());
            }
            self.check_extent()?;
            let result = result?;
            txn.commit()?;
            Ok(result)
        })
    }

    /// Take the write lock every writer of the store shares, waiting up to
    /// [`WRITE_LOCK_TIMEOUT`] for a peer to release it (REQ-8634).
    ///
    /// The wait ends at the first writer of a peer's turn, so none starves.
    /// The operating system releases the lock of a process that died, so a
    /// dead holder's lock is free at once and never stale (REQ-8635). The
    /// holder records its process id in the file, for the message of a writer
    /// that gives up. An instance that gave up tries the lock once per write,
    /// instead of waiting again, until it finds it free.
    fn lock_writer(&self) -> Result<WriterLock<'_>, StoreError> {
        let wait = if self.is_read_only() {
            Duration::ZERO
        } else {
            WRITE_LOCK_TIMEOUT
        };
        match self.write_lock.acquire(wait) {
            Ok(held) => {
                self.read_only.store(false, Ordering::Relaxed);
                Ok(held)
            }
            Err(LockError::Contended) => {
                if !self.read_only.swap(true, Ordering::Relaxed) {
                    tracing::warn!(
                        path = %self.path.display(),
                        "another instance holds the store's write lock, so this one runs read-only"
                    );
                }
                Err(StoreError::ReadOnly {
                    holder: self.write_lock.holder(),
                })
            }
            Err(LockError::Io(error)) => Err(error.into()),
        }
    }

    /// Double the map, with no transaction of this process active.
    fn grow(&self) -> Result<(), StoreError> {
        let mut gate = self.gate.write();
        self.guarded(*gate, || {
            self.check_extent()?;
            let size = self.env.info().map_size * 2;
            // SAFETY: the exclusive gate waits for every transaction this
            // process opened through the store to end, and no other code
            // opens one.
            unsafe { self.env.resize(size)? };
            *gate = self.guard.mapping(self.env);
            Ok(())
        })
    }

    /// Adopt the map size another process set, with no transaction of this
    /// process active.
    ///
    /// A process that grew the map persists the new size in the data file,
    /// and LMDB refuses every transaction of a process still mapping less of
    /// it. A map size of zero tells LMDB to read the persisted size.
    fn adopt_map_size(&self) -> Result<(), StoreError> {
        let mut gate = self.gate.write();
        self.guarded(*gate, || {
            self.check_extent()?;
            // SAFETY: the exclusive gate waits for every transaction this
            // process opened through the store to end, and no other code
            // opens one. A size of zero makes LMDB adopt the size in the
            // latest meta page.
            unsafe { self.env.resize(0)? };
            *gate = self.guard.mapping(self.env);
            Ok(())
        })
    }

    /// Look up `key` in `db` inside a `sigsetjmp`-guarded frame so a `SIGBUS`
    /// during LMDB's B-tree traversal aborts immediately instead of resuming
    /// LMDB on a zeroed page.
    pub(crate) fn db_get<'txn>(
        &self,
        db: Db,
        txn: &'txn heed::RoTxn<'_>,
        key: &[u8],
    ) -> Result<Option<&'txn [u8]>, StoreError> {
        // SAFETY: `Database::<Bytes, Bytes>::get` borrows `key` without
        // allocation and calls `mdb_get`, which uses a stack cursor and holds
        // no locks or heap resources across a `SIGBUS` jump.
        let result = unsafe { sys::try_read(|| db.get(txn, key)) };
        match result {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(error.into()),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Check whether `key` exists in `db` inside a `sigsetjmp`-guarded frame.
    pub(crate) fn db_get_exists(
        &self,
        db: Db,
        txn: &heed::RoTxn<'_>,
        key: &[u8],
    ) -> Result<bool, StoreError> {
        // SAFETY: same as `db_get`.
        let result = unsafe { sys::try_read(|| db.get(txn, key).map(|value| value.is_some())) };
        match result {
            Ok(Ok(exists)) => Ok(exists),
            Ok(Err(error)) => Err(error.into()),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Check whether `key` in `db` equals `expected`, running both the lookup
    /// and byte comparison inside a `sigsetjmp`-guarded frame.
    pub(crate) fn db_get_eq(
        &self,
        db: Db,
        txn: &heed::RoTxn<'_>,
        key: &[u8],
        expected: &[u8],
    ) -> Result<bool, StoreError> {
        // SAFETY: `db.get` and slice equality hold no locks, allocations, or
        // destructors across a `SIGBUS` jump.
        let result =
            unsafe { sys::try_read(|| db.get(txn, key).map(|value| value == Some(expected))) };
        match result {
            Ok(Ok(matches)) => Ok(matches),
            Ok(Err(error)) => Err(error.into()),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Read a leading little-endian `u64` stored under `key` in `db`, running
    /// both the lookup and decode inside a `sigsetjmp`-guarded frame.
    pub(crate) fn db_get_u64_le(
        &self,
        db: Db,
        txn: &heed::RoTxn<'_>,
        key: &[u8],
    ) -> Result<Option<u64>, StoreError> {
        // SAFETY: `db.get` and reading 8 bytes hold no locks, allocations, or
        // destructors across a `SIGBUS` jump.
        let result = unsafe {
            sys::try_read(|| {
                db.get(txn, key).map(|value| {
                    value.and_then(|bytes| Some(u64::from_le_bytes(*bytes.first_chunk()?)))
                })
            })
        };
        match result {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(error.into()),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Look up `key` in `table`, copy its payload out of the map inside
    /// `try_read`, and verify its checksum so callers never touch mapped pages.
    pub(crate) fn db_get_verified(
        &self,
        table: Table,
        txn: &heed::RoTxn<'_>,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, StoreError> {
        let Some(framed) = self.db_get(self.tables[table.index()], txn, key)? else {
            return Ok(None);
        };
        let payload = unframe_copy(framed).ok_or(StoreError::Corrupt {
            table: table.name(),
        })?;
        Ok(Some(payload))
    }

    /// Advance an open read-only LMDB iterator one step inside `try_read`.
    /// Cursor creation and drop happen outside `try_read` so the heap-allocated
    /// cursor is never leaked on `SIGBUS`.
    pub(crate) fn step_iter<I, T>(&self, iter: &mut I) -> Result<Option<T>, StoreError>
    where
        I: Iterator<Item = heed::Result<T>>,
    {
        // SAFETY: `RoIter::next` and `RoPrefix::next` for `Bytes`/`DecodeIgnore`
        // only call `mdb_cursor_get` and slice comparisons with no locks,
        // allocations, or destructors across a `SIGBUS` jump.
        match unsafe { sys::try_read(|| iter.next()) } {
            Ok(Some(Ok(item))) => Ok(Some(item)),
            Ok(Some(Err(error))) => Err(error.into()),
            Ok(None) => Ok(None),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Copy a mapped byte slice into a heap buffer inside `try_read` so later
    /// code never faults on mapped pages.
    pub(crate) fn copy_mapped(&self, bytes: &[u8]) -> Result<Vec<u8>, StoreError> {
        let mut copy = vec![0u8; bytes.len()];
        // SAFETY: `copy_from_slice` performs only memory reads/writes with no
        // locks, allocations, or destructors across a `SIGBUS` jump.
        match unsafe { sys::try_read(|| copy.copy_from_slice(bytes)) } {
            Ok(()) => Ok(copy),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Read a `Copy` value from mapped slices inside `try_read`.
    pub(crate) fn read_mapped<T: Copy>(&self, f: impl FnOnce() -> T) -> Result<T, StoreError> {
        // SAFETY: caller reads `Copy` data with no locks, allocations, or
        // destructors across a `SIGBUS` jump.
        match unsafe { sys::try_read(f) } {
            Ok(value) => Ok(value),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    fn read<R>(
        &self,
        f: impl FnOnce(&heed::RoTxn<'_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let (gate, txn) = loop {
            let gate = self.gate.read();
            let begun = self.guarded(*gate, || {
                self.check_extent()?;
                let txn = self.env.read_txn()?;
                // Re-check after `read_txn` so a peer's meta-page fault cannot
                // hand back a transaction whose root page number is zero.
                self.check_extent()?;
                Ok(txn)
            });
            match begun {
                Ok(txn) => break (gate, txn),
                Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapResized))) => {
                    // The exclusive gate can't be taken while this thread
                    // holds the shared one.
                    drop(gate);
                    self.adopt_map_size()?;
                }
                Err(e) => return Err(e),
            }
        };
        let result = self.guarded(*gate, || {
            let result = f(&txn);
            drop(txn);
            // A truncation that lost no page this read touched still
            // invalidates the store.
            self.check_extent()?;
            result
        });
        drop(gate);
        result
    }

    /// Run `f` inside a fault-absorbing region; a fault anywhere in it marks
    /// the store corrupt and discards what `f` returned (REQ-8632), and so
    /// does a value `f` finds invalid.
    fn guarded<R>(
        &self,
        mapping: sys::Mapping,
        f: impl FnOnce() -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let result =
            sys::guarded(mapping, f).unwrap_or_else(|sys::Faulted| Err(self.corrupt_map()));
        if let Err(StoreError::Corrupt { table }) = &result {
            self.mark_corrupt(table);
        }
        result
    }

    /// Check, inside a guarded region, that the data file still holds the
    /// latest commit.
    fn check_extent(&self) -> Result<(), StoreError> {
        if self.is_corrupt() || !self.guard.extent_intact(self.env) {
            return Err(self.corrupt_map());
        }
        Ok(())
    }

    /// Mark the mapping itself corrupt and name it in the error.
    fn corrupt_map(&self) -> StoreError {
        self.mark_corrupt("data.mdb");
        StoreError::Corrupt { table: "data.mdb" }
    }

    fn mark_corrupt(&self, table: &'static str) {
        if self.corrupt.swap(true, Ordering::Relaxed) {
            return;
        }
        tracing::warn!(path = %self.path.display(), table, "store failed integrity validation");
        if let Err(error) = std::fs::write(self.path.join("corrupt"), b"1") {
            tracing::warn!(%error, "could not mark store corrupt");
        }
    }
}

fn frame(payload: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(CHECKSUM_LEN + payload.len());
    framed.extend_from_slice(&xxhash_rust::xxh3::xxh3_64(payload).to_le_bytes());
    framed.extend_from_slice(payload);
    framed
}

fn unframe_copy(framed: &[u8]) -> Option<Vec<u8>> {
    if !sys::readable(framed) {
        return None;
    }
    let (checksum, payload) = framed.split_at_checked(CHECKSUM_LEN)?;
    let mut copy = vec![0u8; payload.len()];
    // SAFETY: reading the 8-byte checksum and copying `payload` into a
    // pre-allocated buffer hold no locks, allocations, or destructors.
    let expected = unsafe {
        sys::try_read(|| {
            let expected = u64::from_le_bytes(checksum.try_into().ok()?);
            copy.copy_from_slice(payload);
            Some(expected)
        })
    }
    .ok()
    .flatten()?;
    (xxhash_rust::xxh3::xxh3_64(&copy) == expected).then_some(copy)
}

#[cfg(test)]
mod tests;
