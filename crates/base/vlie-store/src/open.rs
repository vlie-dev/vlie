// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opening the environment: one per directory and process, recovered when an
//! earlier run found it corrupt, with every table created.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, OnceLock};

use heed::types::Bytes;
use heed::{CommitOrAbort, EnvOpenOptions, WithoutTls};
use parking_lot::RwLock;

#[cfg(test)]
use crate::lease::LeaseCounters;
use crate::lease::{PublisherRegistry, RecoveryLease};
use crate::lock::{LockError, WRITE_LOCK_TIMEOUT, WriteLocks};
use crate::{
    Db, Env, LeaseKind, ReaderLease, STORE_FORMAT_VERSION, Store, StoreEnv, StoreError,
    StoreHandles, StoreLease, Table, Tables, doubled_map_size, registry, sys,
};

/// The map size an environment opens with.
///
/// The map is address space, not memory: LMDB grows the file as data arrives,
/// and the operating system pages it in on demand. A write that fills the map
/// doubles it. Unit tests start at 1 MiB, so growth is tested without
/// writing a gigabyte.
pub(crate) const INITIAL_MAP_SIZE: usize = if cfg!(test) { 1 << 20 } else { 1 << 30 };

/// The meta key naming the store's format.
const META_FORMAT: &[u8] = b"format";
/// The meta key naming the Vlie version that last opened the store.
pub(super) const META_WRITER: &[u8] = b"writer";

/// Tie reader slots to transactions. A worker's thread-local destructors
/// can run after the last store lease closes and unmaps the reader table
/// in `lock.mdb`. Dropping a transaction still borrows the environment.
pub(super) fn environment_options() -> EnvOpenOptions<WithoutTls> {
    let mut options = EnvOpenOptions::new().read_txn_without_tls();
    // Every table and the meta table.
    options.max_dbs(Table::ALL.len() as u32 + 1);
    options
}

impl Store {
    /// Open or attach to the store at `dir` with an explicit [`StoreLease`]
    /// for `kind`. Dropping the last lease retires the environment from the
    /// process-local registry.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the directory can't be created or LMDB refuses to
    /// open it.
    pub fn open_lease(dir: &Path, kind: LeaseKind) -> Result<StoreLease, StoreError> {
        let store = Store::shared(dir)?;
        Ok(store.lease(kind))
    }

    /// Acquire a [`ReaderLease`] on the environment at `dir` only if this
    /// process already holds it open, without creating directories or opening
    /// LMDB.
    pub fn live_reader(dir: &Path) -> Option<ReaderLease> {
        crate::require_unconfined().ok()?;
        let key = crate::format_path(dir).canonicalize().ok()?;
        let store = registry::live_store(&key)?;
        Some(store.reader_lease())
    }

    /// The store at `dir`, shared by every live lease in this process.
    ///
    /// LMDB allows one open environment per path in a process, so every live
    /// lease naming the same directory shares one handle. The registry holds
    /// only weak references and retires the handle once all leases drop.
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
        crate::require_unconfined()?;
        // The registry holds only live weak references to fully opened stores,
        // so a thread that fails or unwinds while opening leaves no entry or
        // lease behind.
        let dir = crate::format_path(dir);
        std::fs::create_dir_all(&dir)?;
        let key = dir.canonicalize()?;
        registry::open_or_get(key, |path| Store::open_new(path, map_size))
    }

    /// Open the environment at `dir`, clearing it when a previous run found
    /// it corrupt.
    fn open_new(dir: &Path, map_size: usize) -> Result<Store, StoreError> {
        let mut recovery_lease = RecoveryLease::open_shared(dir)?;
        let marker = dir.join("corrupt");
        recovery_lease.recover_if_corrupt(dir, &marker)?;
        let mut options = environment_options();
        options.map_size(map_size);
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
        let environment = StoreEnv::try_attach_to_cart(Box::new(env), |env| {
            match sys::guarded(mapping, || Store::open_tables(env, &write_lock)) {
                Ok(created) => {
                    let (tables, meta) = created?;
                    Ok(StoreHandles { tables, meta })
                }
                Err(sys::Faulted) => {
                    std::fs::write(marker, b"1")?;
                    Err(StoreError::Corrupt { table: "data.mdb" })
                }
            }
        })?;
        let publishers = PublisherRegistry::open(dir)?;
        let gate = RwLock::new(guard.mapping(environment.backing_cart()));
        let store = Store {
            environment: Some(environment),
            gate,
            corrupt: AtomicBool::new(false),
            guard,
            recovery_lease: Some(recovery_lease),
            write_lock,
            read_only: AtomicBool::new(false),
            stale_readers,
            versions: std::array::from_fn(|_| AtomicU32::new(0)),
            retire: std::array::from_fn(|_| OnceLock::new()),
            #[cfg(test)]
            leases: LeaseCounters::default(),
            publishers,
            registered: AtomicBool::new(false),
            path: dir.to_path_buf(),
        };
        store.record_format()?;
        Ok(store)
    }

    /// Open the tables and the meta table, creating the missing ones under
    /// the write lock, which a peer that holds it for the whole wait leaves
    /// this open to fail on, with [`StoreError::ReadOnly`] (REQ-8634). A store
    /// whose tables exist opens from a read transaction, so a peer's
    /// transaction never delays it.
    fn open_tables<'env>(
        env: &'env Env,
        locks: &WriteLocks,
    ) -> Result<(Tables<'env>, Db<'env>), StoreError> {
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
    fn existing_tables(env: &Env) -> Result<Option<(Tables<'_>, Db<'_>)>, heed::Error> {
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
    fn create_tables(env: &Env) -> Result<(Tables<'_>, Db<'_>), StoreError> {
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
                    let size = doubled_map_size(env.info().map_size)?;
                    // SAFETY: as above.
                    unsafe { env.resize(size)? };
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Record the advisory format and writer metadata. The format directory
    /// identifies the layout, and table versions isolate their own keys.
    fn record_format(&self) -> Result<(), StoreError> {
        let current = STORE_FORMAT_VERSION.to_le_bytes();
        let writer = env!("CARGO_PKG_VERSION").as_bytes();
        let written = self.write(|w| {
            self.meta().put(w.txn, META_FORMAT, &current)?;
            self.meta().put(w.txn, META_WRITER, writer)?;
            Ok(())
        });
        match written {
            // The tables already exist in this format directory. A peer
            // holding the write lock can delay the metadata update.
            Err(StoreError::ReadOnly { .. }) => Ok(()),
            other => other,
        }
    }
}
