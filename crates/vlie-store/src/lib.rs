// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The persistent store: one LMDB environment holding Vlie's indexes and
//! caches across restarts (ADR-0434).
//!
//! The store holds inputs to the in-memory Salsa graph and never the graph
//! itself (REQ-1041): item trees and index entries keyed by a file's identity
//! and content hash, and library stubs and indexes keyed by archive content
//! hash. A caller uses a value only when the key's content hash matches, so a
//! result never depends on whether the store was warm (REQ-8304).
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

mod format_version;
mod lock;
mod retention;
pub mod rkyv_with;
mod sys;
mod table;
mod writer;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use self::lock::{LockError, WRITE_LOCK_TIMEOUT, WriteLocks, WriterLock};

use heed::types::Bytes;
use heed::{CommitOrAbort, Database, Env, EnvOpenOptions};
use parking_lot::{Mutex, RwLock};
use rkyv::api::high::{HighDeserializer, HighValidator};
use rkyv::rancor::Error;
use rkyv::{Archive, Archived, Deserialize};
use rustc_hash::{FxBuildHasher, FxHashMap};

pub use self::table::{Table, archive_key, file_key, file_key_prefix};
pub use self::writer::Writer;

/// One database per [`Table`], indexed by the table.
type Tables = [Db; Table::ALL.len()];

pub use format_version::STORE_FORMAT_VERSION;

/// How many versions of one table a store keeps: the most recently declared
/// ones, so a version no build uses any more is removed and a shared cache
/// holds at most this many builds' entries (ADR-9996).
const RETAINED_VERSIONS: usize = 4;

/// The map size an environment opens with.
///
/// The map is address space, not memory: LMDB grows the file as data arrives,
/// and the operating system pages it in on demand. A write that fills the map
/// doubles it. Unit tests start at 1 MiB, so growth is tested without
/// writing a gigabyte.
const INITIAL_MAP_SIZE: usize = if cfg!(test) { 1 << 20 } else { 1 << 30 };

/// Bytes of checksum in front of every value.
const CHECKSUM_LEN: usize = 8;

/// The meta key naming the store's format.
const META_FORMAT: &[u8] = b"format";
/// The meta key naming the Vlie version that last opened the store.
const META_WRITER: &[u8] = b"writer";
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
    /// The store at `dir`, opened once per process and shared after that.
    ///
    /// LMDB allows one open environment per path in a process, so every
    /// caller naming the same directory gets the same store.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the directory can't be created or LMDB refuses to
    /// open it.
    pub fn shared(dir: &Path) -> Result<Arc<Store>, StoreError> {
        Store::shared_with_map_size(dir, INITIAL_MAP_SIZE)
    }

    /// [`Store::shared`] with a chosen starting map size, so a test opens a
    /// small map and grows it without writing a gigabyte.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the directory can't be created or LMDB refuses to
    /// open it.
    #[doc(hidden)]
    pub fn shared_with_map_size_for_test(
        dir: &Path,
        map_size: usize,
    ) -> Result<Arc<Store>, StoreError> {
        Store::shared_with_map_size(dir, map_size)
    }

    fn shared_with_map_size(dir: &Path, map_size: usize) -> Result<Arc<Store>, StoreError> {
        // The registry holds only fully opened stores, so a thread that
        // unwinds while opening one leaves every entry valid.
        let dir = dir.join(format!("format-{STORE_FORMAT_VERSION}"));
        std::fs::create_dir_all(&dir)?;
        let key = dir.canonicalize()?;
        let mut open = OPEN_STORES.lock();
        if let Some(store) = open.get(&key) {
            return Ok(store.clone());
        }
        let store = Arc::new(Store::open_new(&key, map_size)?);
        open.insert(key, store.clone());
        Ok(store)
    }

    /// Open the environment at `dir`, clearing it when a previous run found
    /// it corrupt.
    fn open_new(dir: &Path, map_size: usize) -> Result<Store, StoreError> {
        let lease = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("recovery.lock"))?;
        let marker = dir.join("corrupt");
        lease.try_lock_shared().map_err(std::io::Error::from)?;
        if marker.try_exists()? {
            lease.unlock()?;
            lease.try_lock().map_err(std::io::Error::from)?;
            if marker.try_exists()? {
                for name in ["data.mdb", "lock.mdb", "corrupt"] {
                    match std::fs::remove_file(dir.join(name)) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                        _ => {}
                    }
                }
            }
            lease.unlock()?;
            lease.try_lock_shared().map_err(std::io::Error::from)?;
        }
        let mut options = EnvOpenOptions::new();
        // Every table and the meta table.
        options
            .map_size(map_size)
            .max_dbs(Table::ALL.len() as u32 + 1);
        // SAFETY: only LMDB writes the mapped file, under its own locking.
        // The shared lease prevents recovery from replacing it during use.
        let env = match unsafe { options.open(dir) } {
            Ok(env) => env,
            Err(error @ heed::Error::Mdb(heed::MdbError::Invalid | heed::MdbError::Corrupted)) => {
                std::fs::write(marker, b"1")?;
                return Err(error.into());
            }
            Err(error) => return Err(error.into()),
        };
        // A process killed while it read leaves its slot in the reader table,
        // which keeps LMDB from reusing the pages that reader saw.
        let stale_readers = match env.clear_stale_readers() {
            Ok(cleared) => {
                if cleared > 0 {
                    tracing::debug!(cleared, "cleared the readers of dead processes");
                }
                cleared
            }
            Err(error) => {
                tracing::warn!(%error, "could not clear stale readers");
                0
            }
        };
        let write_lock = WriteLocks::open(dir)?;
        let guard = sys::Guard::new(dir, &env)?;
        let mapping = guard.mapping(&env);
        if !sys::guarded(mapping, || guard.extent_intact(&env)).unwrap_or(false) {
            std::fs::write(marker, b"1")?;
            return Err(StoreError::Corrupt { table: "data.mdb" });
        }
        // The tables borrow the environment for the process lifetime. A
        // rejected mapping must drop first so the same path can reopen.
        let env: &'static Env = Box::leak(Box::new(env));
        let (tables, meta) = match sys::guarded(mapping, || Store::open_tables(env, &write_lock)) {
            Ok(created) => created?,
            Err(sys::Faulted) => {
                std::fs::write(marker, b"1")?;
                return Err(StoreError::Corrupt { table: "data.mdb" });
            }
        };

        let store = Store {
            env,
            tables,
            meta,
            gate: RwLock::new(guard.mapping(env)),
            corrupt: AtomicBool::new(false),
            guard,
            _lease: lease,
            write_lock,
            read_only: AtomicBool::new(false),
            stale_readers,
            versions: std::array::from_fn(|_| AtomicU32::new(0)),
            path: dir.to_path_buf(),
        };
        store.validate_format()?;
        Ok(store)
    }

    /// Open the tables and the meta table, creating the missing ones under
    /// the write lock, which a peer that holds it for the whole wait leaves
    /// this open to fail on, with [`StoreError::ReadOnly`] (REQ-8634). A store
    /// whose tables exist opens from a read transaction, so a peer's
    /// transaction never delays it.
    fn open_tables(env: &'static Env, locks: &WriteLocks) -> Result<(Tables, Db), StoreError> {
        loop {
            match Store::existing_tables(env) {
                Ok(Some(tables)) => return Ok(tables),
                Ok(None) => break,
                Err(heed::Error::Mdb(heed::MdbError::MapResized)) => {
                    // SAFETY: the failed attempt consumed its transaction, the
                    // store isn't shared yet, and no other code opens one on
                    // this environment. A size of zero adopts the persisted
                    // size.
                    unsafe { env.resize(0)? };
                }
                Err(error) => return Err(error.into()),
            }
        }
        let _writer = match locks.acquire(WRITE_LOCK_TIMEOUT) {
            Ok(held) => held,
            Err(LockError::Contended) => {
                return Err(StoreError::ReadOnly {
                    holder: locks.holder(),
                });
            }
            Err(LockError::Io(error)) => return Err(error.into()),
        };
        Store::create_tables(env)
    }

    /// The tables and the meta table when all of them exist.
    fn existing_tables(env: &'static Env) -> Result<Option<(Tables, Db)>, heed::Error> {
        let opened = env.open_databases_and_commit(
            env.read_txn()?,
            |opener, rtxn| -> Result<_, heed::Error> {
                let open = |name: &str| opener.open_database::<Bytes, Bytes>(rtxn, Some(name));
                let tables = Table::ALL
                    .iter()
                    .map(|table| open(table.name()))
                    .collect::<Result<Vec<_>, _>>()?;
                let (Some(meta), Some(tables)) = (
                    open("meta")?,
                    tables.into_iter().collect::<Option<Vec<_>>>(),
                ) else {
                    return Ok(CommitOrAbort::Abort(()));
                };
                let Ok(tables) = Tables::try_from(tables) else {
                    return Ok(CommitOrAbort::Abort(()));
                };
                Ok(CommitOrAbort::Commit((tables, meta)))
            },
        )?;
        Ok(match opened {
            CommitOrAbort::Commit(found) => Some(found),
            CommitOrAbort::Abort(()) => None,
        })
    }

    /// Create the tables and the meta table, or open them when they exist.
    ///
    /// Another process may grow the map while this one opens, which the
    /// transaction reports as a stale or a full map. No transaction of this
    /// process outlives each attempt, so the map is resized here directly.
    fn create_tables(env: &'static Env) -> Result<(Tables, Db), StoreError> {
        loop {
            let attempt = env.write_txn().and_then(|wtxn| {
                env.create_databases_and_commit(wtxn, |opener, wtxn| -> Result<_, heed::Error> {
                    let mut create = |name: &str| {
                        opener
                            .database_options()
                            .types::<Bytes, Bytes>()
                            .name(name)
                            .create(wtxn)
                    };
                    let tables = Table::ALL
                        .iter()
                        .map(|table| create(table.name()))
                        .collect::<Result<Vec<_>, _>>()?;
                    let Ok(tables) = Tables::try_from(tables) else {
                        return Ok(CommitOrAbort::Abort(()));
                    };
                    let meta = create("meta")?;
                    Ok(CommitOrAbort::<_, ()>::Commit((tables, meta)))
                })
            });
            match attempt {
                Ok(committed) => return Ok(committed.unwrap_commit()),
                Err(heed::Error::Mdb(heed::MdbError::MapResized)) => {
                    // SAFETY: the failed attempt consumed its transaction, the
                    // store isn't shared yet, and no other code opens one on
                    // this environment. A size of zero adopts the persisted
                    // size.
                    unsafe { env.resize(0)? };
                }
                Err(heed::Error::Mdb(heed::MdbError::MapFull)) => {
                    let size = env.info().map_size * 2;
                    // SAFETY: as above.
                    unsafe { env.resize(size)? };
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Initialize an unrecognized format and record the current writer.
    /// Recovery from corruption happens before opening the environment.
    fn validate_format(&self) -> Result<(), StoreError> {
        let current = STORE_FORMAT_VERSION.to_le_bytes();
        let writer = env!("CARGO_PKG_VERSION").as_bytes();
        let written = self.write(|w| {
            let format = self.meta.get(w.txn, META_FORMAT)?;
            if format != Some(&current[..]) {
                for table in Table::ALL {
                    self.tables[table.index()].clear(w.txn)?;
                }
                self.meta.clear(w.txn)?;
                self.meta.put(w.txn, META_FORMAT, &current)?;
            }
            self.meta.put(w.txn, META_WRITER, writer)?;
            Ok(())
        });
        match written {
            // A peer holds the write lock; a store already in this format
            // opens read-only, and one that needs the write can't open.
            Err(StoreError::ReadOnly { .. })
                if self
                    .read(|txn| Ok(self.meta.get(txn, META_FORMAT)? == Some(&current[..])))
                    .unwrap_or(false) =>
            {
                Ok(())
            }
            other => other,
        }
    }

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

    /// Reclaim obsolete version records in each opened store and release
    /// dead reader slots so LMDB can reuse their pages. The live mapping
    /// retains its identity for other processes.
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
                    if self.tables[table.index()].get(txn, &buf)?.is_some() {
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
                if let Some(framed) = self.tables[table.index()].get(txn, &key)? {
                    let payload = unframe(framed).ok_or(StoreError::Corrupt {
                        table: table.name(),
                    })?;
                    *slot = Some(f(payload));
                }
            }
            Ok(())
        });
        match result {
            Ok(()) => {}
            Err(StoreError::Corrupt { table }) => {
                self.mark_corrupt(table);
                found.iter_mut().for_each(|slot| *slot = None);
            }
            Err(e) => {
                tracing::debug!("store read failed: {e}");
                found.iter_mut().for_each(|slot| *slot = None);
            }
        }
        found
    }

    /// Call `f` with the verified payload stored under `key`, read in place
    /// from the map, or return `None` on a miss.
    pub fn get_with<R>(&self, table: Table, key: &[u8], f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        if self.is_corrupt() {
            return None;
        }
        let key = self.versioned(table, key);
        let result = self.read(|txn| match self.tables[table.index()].get(txn, &key)? {
            None => Ok(None),
            Some(framed) => match unframe(framed) {
                Some(payload) => Ok(Some(f(payload))),
                None => Err(StoreError::Corrupt {
                    table: table.name(),
                }),
            },
        });
        match result {
            Ok(value) => value,
            Err(StoreError::Corrupt { table }) => {
                self.mark_corrupt(table);
                None
            }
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

    fn read<R>(
        &self,
        f: impl FnOnce(&heed::RoTxn<'_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let (gate, txn) = loop {
            let gate = self.gate.read();
            let begun = self.guarded(*gate, || {
                self.check_extent()?;
                Ok(self.env.read_txn()?)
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
    /// the store corrupt and discards what `f` returned (REQ-8632).
    fn guarded<R>(
        &self,
        mapping: sys::Mapping,
        f: impl FnOnce() -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        sys::guarded(mapping, f).unwrap_or_else(|sys::Faulted| Err(self.corrupt_map()))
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

fn unframe(framed: &[u8]) -> Option<&[u8]> {
    if !sys::readable(framed) {
        return None;
    }
    let (checksum, payload) = framed.split_at_checked(CHECKSUM_LEN)?;
    let expected = u64::from_le_bytes(checksum.try_into().ok()?);
    (xxhash_rust::xxh3::xxh3_64(payload) == expected).then_some(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Arc<Store>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        (dir, store)
    }

    #[test]
    fn invalid_archive_with_valid_checksum_quarantines_store() {
        let (_dir, store) = store();
        store
            .write(|w| w.put_raw(Table::Stubs, b"bad", &[2]))
            .unwrap();
        assert_eq!(store.get::<bool>(Table::Stubs, b"bad"), None);
        assert!(store.is_corrupt());
    }

    #[test]
    fn archived_lookup_reads_a_field_without_deserializing_the_record() {
        #[derive(rkyv::Archive, rkyv::Serialize)]
        struct Record {
            name: String,
            count: u64,
        }
        let (_dir, store) = store();
        let record = Record {
            name: "a long name stored out of line".into(),
            count: 8,
        };
        for key in [b"k".as_slice(), b"kk", b"key", b"keys"] {
            store
                .write(|w| w.put(Table::DeclIndex, key, &record))
                .unwrap();
            let count = store.access::<Record, _>(Table::DeclIndex, key, |v| {
                assert_eq!(v.name.as_str(), record.name);
                v.count.to_native()
            });
            assert_eq!(count, Some(8));
        }
    }

    /// REQ-8634 limits the wait for a peer instance. A thread of this
    /// process waits for another without a limit, and never turns the store
    /// read-only.
    #[test]
    fn a_thread_waits_for_another_thread_past_the_peer_bound() {
        let (_dir, store) = store();
        let holder = {
            let store = store.clone();
            std::thread::spawn(move || {
                store
                    .write(|_| {
                        std::thread::sleep(WRITE_LOCK_TIMEOUT + Duration::from_millis(300));
                        Ok(())
                    })
                    .unwrap();
            })
        };
        std::thread::sleep(Duration::from_millis(100));
        store
            .write(|w| w.put(Table::ItemTree, b"k", &1_u32))
            .unwrap();
        assert!(!store.is_read_only());
        holder.join().unwrap();
    }

    /// The cost table is a table of its own: its raw values come back under
    /// the version declared for it, and no other table sees them.
    #[test]
    fn body_costs_round_trip_in_their_own_table_and_version() {
        let (_dir, store) = store();
        store.use_table_version(Table::BodyCost, 3).unwrap();
        store
            .write(|w| w.put_raw(Table::BodyCost, b"body", &42u64.to_le_bytes()))
            .unwrap();

        let read = |table| store.get_with(table, b"body", |bytes| bytes.to_vec());
        assert_eq!(read(Table::BodyCost), Some(42u64.to_le_bytes().to_vec()));
        assert_eq!(read(Table::Usage), None);
        assert_eq!(Table::from_name("body_cost"), Some(Table::BodyCost));

        let each = store.get_each_with(Table::BodyCost, &[&b"body"[..], b"absent"], <[u8]>::len);
        assert_eq!(each, [Some(8), None], "one transaction answers every key");

        store.use_table_version(Table::BodyCost, 4).unwrap();
        assert_eq!(read(Table::BodyCost), None, "another version is invisible");
    }

    #[test]
    fn a_value_round_trips_through_one_write() {
        let (_dir, store) = store();
        let key = file_key("src/A.java", &[7; 16]);
        store
            .write(|w| w.put(Table::ItemTree, &key, &vec![1u32, 2, 3]))
            .unwrap();

        assert_eq!(
            store.get::<Vec<u32>>(Table::ItemTree, &key),
            Some(vec![1, 2, 3])
        );
        assert_eq!(store.get::<Vec<u32>>(Table::Stubs, &key), None);
    }

    #[test]
    fn the_same_directory_opens_one_store() {
        let (dir, store) = store();
        let again = Store::shared(dir.path()).unwrap();
        assert!(Arc::ptr_eq(&store, &again));
    }

    #[test]
    fn delete_prefix_removes_every_entry_of_one_file() {
        let (_dir, store) = store();
        let old = file_key("A.java", &[1; 16]);
        let new = file_key("A.java", &[2; 16]);
        let other = file_key("AB.java", &[1; 16]);
        store
            .write(|w| {
                w.put(Table::ItemTree, &old, &1u8)?;
                w.put(Table::ItemTree, &new, &2u8)?;
                w.put(Table::ItemTree, &other, &3u8)
            })
            .unwrap();
        store
            .write(|w| w.delete_prefix(Table::ItemTree, &file_key_prefix("A.java")))
            .unwrap();

        assert_eq!(store.get::<u8>(Table::ItemTree, &old), None);
        assert_eq!(store.get::<u8>(Table::ItemTree, &new), None);
        assert_eq!(store.get::<u8>(Table::ItemTree, &other), Some(3));
    }

    /// REQ-8628: a value that fails its checksum is a miss and marks the
    /// store corrupt, and every later read in the process misses.
    #[test]
    fn a_value_failing_its_checksum_marks_the_store_corrupt() {
        let (_dir, store) = store();
        store
            .write(|w| {
                w.put(Table::Stubs, b"good", &5u8)?;
                w.put_unframed_for_test(Table::Stubs, b"bad", b"0123456789")
            })
            .unwrap();

        assert_eq!(store.get::<u8>(Table::Stubs, b"good"), Some(5));
        assert_eq!(store.get::<u8>(Table::Stubs, b"bad"), None);
        assert!(store.is_corrupt());
        assert_eq!(store.get::<u8>(Table::Stubs, b"good"), None);
    }

    /// REQ-1162: two versions of one table keep their own entries under the
    /// same key, and declaring one doesn't clear the other.
    #[test]
    fn versions_of_a_table_keep_their_own_entries() {
        let (_dir, store) = store();
        store.use_table_version(Table::Stubs, 1).unwrap();
        store
            .write(|w| {
                w.put(Table::Stubs, b"k", &1u8)?;
                w.put(Table::ItemTree, b"k", &2u8)
            })
            .unwrap();

        store.use_table_version(Table::Stubs, 2).unwrap();
        assert_eq!(store.get::<u8>(Table::Stubs, b"k"), None);
        store.write(|w| w.put(Table::Stubs, b"k", &3u8)).unwrap();
        assert_eq!(store.get::<u8>(Table::Stubs, b"k"), Some(3));

        store.use_table_version(Table::Stubs, 1).unwrap();
        assert_eq!(store.get::<u8>(Table::Stubs, b"k"), Some(1));
        assert_eq!(store.get::<u8>(Table::ItemTree, b"k"), Some(2));
    }

    /// ADR-9996: a store keeps the four versions of a table declared most
    /// recently and removes the entries of the older ones.
    #[test]
    fn a_table_keeps_its_four_latest_versions() {
        let (_dir, store) = store();
        for version in 1..=5u32 {
            store.use_table_version(Table::Stubs, version).unwrap();
            store
                .write(|w| w.put(Table::Stubs, b"k", &(version as u8)))
                .unwrap();
        }
        store.use_table_version(Table::Stubs, 1).unwrap();
        assert_eq!(store.get::<u8>(Table::Stubs, b"k"), None);
        store.use_table_version(Table::Stubs, 5).unwrap();
        assert_eq!(store.get::<u8>(Table::Stubs, b"k"), Some(5));
    }

    #[test]
    fn compaction_prunes_obsolete_versions_without_discarding_current_entries() {
        let (_dir, store) = store();
        // Simulate records left by declarations that could not run maintenance.
        for version in 1..=5u32 {
            store.versions[Table::Stubs.index()].store(version, Ordering::Relaxed);
            let mut used = format!("{META_USED}{}:", Table::Stubs.name()).into_bytes();
            used.extend_from_slice(&version.to_be_bytes());
            store
                .write(|writer| {
                    store
                        .meta
                        .put(writer.txn, &used, &u64::from(version).to_le_bytes())?;
                    writer.put(Table::Stubs, b"k", &version)
                })
                .unwrap();
        }
        store.compact().unwrap();
        assert_eq!(store.get::<u32>(Table::Stubs, b"k"), Some(5));
        store.versions[Table::Stubs.index()].store(1, Ordering::Relaxed);
        assert_eq!(store.get::<u32>(Table::Stubs, b"k"), None);
        store.versions[Table::Stubs.index()].store(2, Ordering::Relaxed);
        assert_eq!(store.get::<u32>(Table::Stubs, b"k"), Some(2));
    }

    /// `clear` and `retain` reach this process's version alone.
    #[test]
    fn clearing_one_version_leaves_the_others() {
        let (_dir, store) = store();
        store.use_table_version(Table::Stubs, 1).unwrap();
        store.write(|w| w.put(Table::Stubs, b"a", &1u8)).unwrap();
        store.use_table_version(Table::Stubs, 2).unwrap();
        store
            .write(|w| {
                w.put(Table::Stubs, b"a", &2u8)?;
                w.put(Table::Stubs, b"b", &2u8)
            })
            .unwrap();
        store
            .write(|w| w.retain(Table::Stubs, |key| key == b"b"))
            .unwrap();
        assert_eq!(store.get::<u8>(Table::Stubs, b"a"), None);
        assert_eq!(store.get::<u8>(Table::Stubs, b"b"), Some(2));
        store.write(|w| w.clear(Table::Stubs)).unwrap();
        assert_eq!(store.get::<u8>(Table::Stubs, b"b"), None);

        store.use_table_version(Table::Stubs, 1).unwrap();
        assert_eq!(store.get::<u8>(Table::Stubs, b"a"), Some(1));
    }

    #[test]
    fn releasing_idle_pages_keeps_the_committed_value_readable() {
        let (_dir, store) = store();
        store.write(|w| w.put(Table::Stubs, b"key", &9u32)).unwrap();
        store.release_pages();
        assert_eq!(store.get::<u32>(Table::Stubs, b"key"), Some(9));
    }

    #[test]
    fn a_write_larger_than_the_map_grows_it() {
        let (_dir, store) = store();
        let chunk = vec![0xA5u8; 512 * 1024];
        for i in 0u32..8 {
            store
                .write(|w| w.put_raw(Table::Stubs, &i.to_le_bytes(), &chunk))
                .unwrap();
        }
        assert!(store.env.info().map_size > INITIAL_MAP_SIZE);
        assert_eq!(
            store.get_with(Table::Stubs, &7u32.to_le_bytes(), |b| b.len()),
            Some(chunk.len())
        );
    }
}
