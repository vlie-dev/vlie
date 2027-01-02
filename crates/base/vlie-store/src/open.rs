// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opening the environment: one per directory and process, recovered when an
//! earlier run found it corrupt, with every table created.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use heed::types::Bytes;
use heed::{CommitOrAbort, EnvOpenOptions, WithoutTls};
use parking_lot::RwLock;

use crate::lease::{PublisherRegistry, RecoveryLease};
use crate::lock::{LockError, WRITE_LOCK_TIMEOUT, WriteLocks};
use crate::reclaim::RECLAIM_BATCH;
use crate::{
    Env, LeaseKind, STORE_FORMAT_VERSION, Store, StoreEnv, StoreError, StoreHandles, StoreLease,
    Table, registry, sys,
};

/// The limits one process works a store within. [`Store::shared`] opens with
/// the default ones.
///
/// They belong to the open environment, not to its files: a handle that is
/// already live keeps the limits it was opened with, and each process sharing
/// the files has its own.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StoreOptions {
    /// The map size the environment opens with, a multiple of the page size.
    ///
    /// The map is address space, not memory: LMDB grows the file as data
    /// arrives, and the operating system pages it in on demand. A write that
    /// fills the map doubles it.
    pub map_size: usize,
    /// The largest map a write may grow to. A write that needs more fails.
    pub max_map_size: usize,
    /// How long a write waits for the write lock a peer holds before the
    /// store runs read-only.
    pub writer_wait: Duration,
    /// The most entries one step of the reclaim pass collects, and then
    /// writes in one transaction.
    pub reclaim_batch: usize,
}

impl Default for StoreOptions {
    fn default() -> Self {
        Self {
            map_size: 1 << 30,
            max_map_size: usize::MAX,
            writer_wait: WRITE_LOCK_TIMEOUT,
            reclaim_batch: RECLAIM_BATCH,
        }
    }
}

impl StoreOptions {
    /// Validate before touching a directory or acquiring a lock. A maximum
    /// is an upper bound and need not be page-aligned itself.
    pub(crate) fn validate(self) -> std::io::Result<()> {
        let invalid = |message| std::io::Error::new(std::io::ErrorKind::InvalidInput, message);
        let page = page_size::get();
        if self.map_size < 2 * page
            || !self.map_size.is_multiple_of(page)
            || self.map_size > isize::MAX as usize
        {
            return Err(invalid(
                "store map size must hold at least two pages and be a valid page multiple",
            ));
        }
        if self.max_map_size < self.map_size {
            return Err(invalid(
                "store maximum map size is below the initial map size",
            ));
        }
        if self.reclaim_batch == 0
            || self
                .reclaim_batch
                .checked_mul(crate::reclaim::SCAN_LIMIT_MULTIPLIER)
                .is_none()
        {
            return Err(invalid("invalid store reclaim batch size"));
        }
        crate::lock::deadline(self.writer_wait)?;
        Ok(())
    }

    /// The store at `dir` as [`Store::shared`] opens it, within these limits
    /// when this process has no live handle on it yet.
    ///
    /// # Errors
    ///
    /// Returns `Err` for invalid limits, when the directory can't be created,
    /// or when LMDB refuses to open it.
    pub fn open(self, dir: &Path) -> Result<Arc<Store>, StoreError> {
        crate::require_unconfined()?;
        self.validate()?;
        // The registry holds only live weak references to fully opened stores,
        // so a thread that fails or unwinds while opening leaves no entry or
        // lease behind.
        let dir = crate::format_path(dir);
        std::fs::create_dir_all(&dir)?;
        let key = dir.canonicalize()?;
        registry::open_or_get(key, |path| Store::open_new(path, self))
    }
}

/// The size a full map of `size` bytes grows to, or LMDB's own capacity error
/// when that is more than `largest`.
pub(crate) fn doubled(size: usize, largest: usize) -> Result<usize, StoreError> {
    size.checked_mul(2)
        .filter(|doubled| *doubled <= largest && *doubled <= isize::MAX as usize)
        .ok_or(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapFull)))
}

/// Run `attempt` on an environment no other code uses yet, until its map is
/// large enough.
///
/// Another process may grow the map in the meantime, which a transaction
/// reports as a resized map, and an attempt that writes may fill it. `attempt`
/// ends its transaction before it returns, so the map is resized here directly.
pub(crate) fn fit_map<R>(
    env: &Env,
    largest: usize,
    mut attempt: impl FnMut() -> Result<R, StoreError>,
) -> Result<R, StoreError> {
    loop {
        let size = match attempt() {
            // A size of zero adopts the persisted one.
            Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapResized))) => 0,
            Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapFull))) => {
                doubled(env.info().map_size, largest)?
            }
            result => return result,
        };
        // SAFETY: the failed attempt consumed its transaction, and the caller
        // shares the environment with no other code.
        unsafe { env.resize(size)? };
    }
}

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
    /// Returns `Err` for invalid limits, when the directory can't be created,
    /// or when LMDB refuses to open it.
    pub fn open_lease(dir: &Path, kind: LeaseKind) -> Result<StoreLease, StoreError> {
        let store = Store::shared(dir)?;
        Ok(store.lease(kind))
    }

    /// The store at `dir`, shared by every live lease in this process.
    ///
    /// LMDB allows one open environment per path in a process, so every live
    /// lease naming the same directory shares one handle. The registry holds
    /// only weak references and retires the handle once all leases drop.
    ///
    /// # Errors
    ///
    /// Returns `Err` for invalid limits, when the directory can't be created,
    /// or when LMDB refuses to open it.
    pub fn shared(dir: &Path) -> Result<Arc<Store>, StoreError> {
        StoreOptions::default().open(dir)
    }

    /// Open the environment at `dir`, clearing it when a previous run found
    /// it corrupt.
    fn open_new(dir: &Path, limits: StoreOptions) -> Result<Store, StoreError> {
        let mut recovery_lease = RecoveryLease::open_shared(dir)?;
        let marker = dir.join("corrupt");
        recovery_lease.recover_if_corrupt(dir, &marker)?;
        let mut options = environment_options();
        options.map_size(limits.map_size);
        // SAFETY: only LMDB writes the mapped file, under its own locking.
        // The shared lease prevents recovery from replacing it during use.
        let env = match unsafe { options.open(dir) } {
            Ok(env) => env,
            Err(error @ heed::Error::Mdb(heed::MdbError::Invalid | heed::MdbError::Corrupted)) => {
                std::fs::write(&marker, b"1")?;
                return Err(error.into());
            }
            Err(error) => return Err(error.into()),
        };
        // A process killed while it read leaves its slot in the reader table,
        // which keeps LMDB from reusing the pages that reader saw.
        match env.clear_stale_readers() {
            Ok(0) => {}
            Ok(cleared) => tracing::debug!(cleared, "cleared the readers of dead processes"),
            Err(error) => tracing::warn!(%error, "could not clear stale readers"),
        }
        let write_lock = WriteLocks::open(dir)?;
        let guard = sys::Guard::new(dir, &env, true)?;
        let mapping = guard.mapping(&env);
        let intact = || guard.extent_intact(&env);
        if !sys::guarded(mapping, intact).unwrap_or(false) {
            std::fs::write(&marker, b"1")?;
            return Err(StoreError::Corrupt { table: "data.mdb" });
        }
        let environment = StoreEnv::try_attach_to_cart(Box::new(env), |env| {
            let opened = sys::guarded(mapping, || {
                Store::open_tables(env, &guard, &write_lock, limits)
            })
            .unwrap_or(Err(StoreError::Corrupt { table: "data.mdb" }));
            if opened.as_ref().is_err_and(StoreError::is_corruption) {
                std::fs::write(&marker, b"1")?;
            }
            opened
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
            versions: std::array::from_fn(|_| AtomicU32::new(0)),
            retire: std::array::from_fn(|_| OnceLock::new()),
            publishers: Some(publishers),
            registered: AtomicBool::new(false),
            options: limits,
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
        guard: &sys::Guard,
        locks: &WriteLocks,
        limits: StoreOptions,
    ) -> Result<StoreHandles<'env>, StoreError> {
        let largest = limits.max_map_size;
        if let Some(handles) = fit_map(env, largest, || Store::existing_tables(env))? {
            return Ok(handles);
        }
        let _writer = match locks.acquire(limits.writer_wait) {
            Ok(held) => held,
            Err(LockError::Contended) => {
                return Err(StoreError::ReadOnly {
                    holder: locks.holder(),
                });
            }
            Err(LockError::Io(error)) => return Err(error.into()),
        };
        fit_map(env, largest, || {
            let txn = env.write_txn()?;
            guard.publish(env, || Store::create_tables(env, txn))
        })
    }

    /// The tables and the meta table when all of them exist.
    fn existing_tables(env: &Env) -> Result<Option<StoreHandles<'_>>, StoreError> {
        let opened = env.open_databases_and_commit(
            env.read_txn()?,
            |opener, rtxn| -> Result<_, heed::Error> {
                let open = |name: &str| opener.open_database::<Bytes, Bytes>(rtxn, Some(name));
                let Some(meta) = open("meta")? else {
                    return Ok(CommitOrAbort::Abort(()));
                };
                let mut tables = [meta; Table::ALL.len()];
                for table in Table::ALL {
                    let Some(db) = open(table.name())? else {
                        return Ok(CommitOrAbort::Abort(()));
                    };
                    tables[table.index()] = db;
                }
                Ok(CommitOrAbort::Commit((tables, meta)))
            },
        )?;
        Ok(opened
            .commit()
            .map(|(tables, meta)| StoreHandles { tables, meta }))
    }

    /// Create the tables and the meta table, or open them when they exist.
    fn create_tables<'env>(
        env: &'env Env,
        txn: heed::RwTxn<'env>,
    ) -> Result<StoreHandles<'env>, StoreError> {
        let created =
            env.create_databases_and_commit(txn, |opener, wtxn| -> Result<_, heed::Error> {
                let mut create = |name: &str| {
                    opener
                        .database_options()
                        .types::<Bytes, Bytes>()
                        .name(name)
                        .create(wtxn)
                };
                let meta = create("meta")?;
                let mut tables = [meta; Table::ALL.len()];
                for table in Table::ALL {
                    tables[table.index()] = create(table.name())?;
                }
                Ok(CommitOrAbort::<_, ()>::Commit((tables, meta)))
            })?;
        let (tables, meta) = created.unwrap_commit();
        Ok(StoreHandles { tables, meta })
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
