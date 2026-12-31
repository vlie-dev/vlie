// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lease ownership, table-version readiness, and maintenance wrappers for the
//! shared library stub store.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use rustc_hash::{FxBuildHasher, FxHashMap};
use vlie_store::{LeaseKind, PublisherLease, ReaderLease, Store, StoreLease, Table};

use crate::disk_cache::{
    CACHE_FORMAT_VERSION, CacheError, DECL_INDEX_FORMAT_VERSION, default_cache_dir,
};

/// Explicit session lease keeping the shared library stub cache open and
/// ready for query-time reads. Dropping the last lease retires the underlying
/// LMDB environment from the store registry.
#[derive(Clone, Debug)]
pub struct LibraryCacheLease {
    lease: StoreLease,
}

impl LibraryCacheLease {
    /// The underlying persistent store kept open by this lease.
    pub fn store(&self) -> &Arc<Store> {
        self.lease.store()
    }

    /// Acquire a tracked [`PublisherLease`] on the leased library store.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the store is corrupt or cannot update its publisher
    /// epoch record.
    pub fn publisher(&self) -> Result<PublisherLease, vlie_store::StoreError> {
        self.lease.publisher()
    }
}

/// The stores this process opened and brought to this build's table
/// versions, by cache directory.
fn ready_stores() -> &'static Mutex<FxHashMap<PathBuf, Weak<Store>>> {
    static READY: Mutex<FxHashMap<PathBuf, Weak<Store>>> =
        Mutex::new(FxHashMap::with_hasher(FxBuildHasher));
    &READY
}

/// The store at `cache_dir`, opened and brought to this build's table
/// versions once while a live lease holds it open. Opening writes the store
/// (its tables, its format and each table version's use), so only code
/// outside every Salsa query calls it: [`open_stub_cache`],
/// [`open_stub_cache_at`], prefetch background workers, and cache maintenance
/// calls (REQ-3114).
pub(crate) fn open_library_store(cache_dir: &Path) -> Result<LibraryCacheLease, CacheError> {
    if let Some(lease) = opened_library_session_lease(cache_dir) {
        return Ok(lease);
    }
    let lease = Store::open_lease(cache_dir, LeaseKind::Session)?;
    lease
        .store()
        .use_table_version(Table::Stubs, CACHE_FORMAT_VERSION)?;
    lease
        .store()
        .use_table_version(Table::DeclIndex, DECL_INDEX_FORMAT_VERSION)?;
    let key = cache_dir.canonicalize()?;
    let weak = Arc::downgrade(lease.store());
    let mut ready = ready_stores().lock();
    ready.retain(|_, store| store.strong_count() > 0);
    ready.insert(key, weak.clone());
    ready.insert(cache_dir.to_path_buf(), weak);
    Ok(LibraryCacheLease { lease })
}

/// Upgrade an already-open, version-initialized library store for `cache_dir`
/// without performing any store open or disk write.
fn live_ready_store(cache_dir: &Path) -> Option<Arc<Store>> {
    {
        let mut ready = ready_stores().lock();
        ready.retain(|_, store| store.strong_count() > 0);
        if let Some(store) = ready.get(cache_dir).and_then(Weak::upgrade) {
            return Some(store);
        }
        if ready.is_empty() {
            return None;
        }
    }
    let key = cache_dir.canonicalize().ok()?;
    let mut ready = ready_stores().lock();
    let store = ready.get(&key).and_then(Weak::upgrade)?;
    ready.insert(cache_dir.to_path_buf(), Arc::downgrade(&store));
    Some(store)
}

/// A [`ReaderLease`] on the store at `cache_dir` when this process already
/// holds a live lease on it, else `None`. A read inside a Salsa query goes
/// through it, so the read neither opens nor writes the store; a store no
/// one opened yet reads as empty.
pub(crate) fn opened_library_store(cache_dir: &Path) -> Option<ReaderLease> {
    live_ready_store(cache_dir).map(|store| store.reader_lease())
}

/// Upgrade an already-open library store at `cache_dir` to a
/// [`LibraryCacheLease`] without doing any LMDB open or disk I/O, so callers
/// on an event loop never block on store initialization.
pub(crate) fn opened_library_session_lease(cache_dir: &Path) -> Option<LibraryCacheLease> {
    live_ready_store(cache_dir).map(|store| LibraryCacheLease {
        lease: store.lease(LeaseKind::Session),
    })
}

/// Acquire a tracked [`PublisherLease`] on the already-open library store at
/// `cache_dir` without opening LMDB or taking `writer.lock`, so Salsa queries
/// can begin a tracked archive publication before queueing work to the
/// background cache writer. Returns `None` if the store is not open, is
/// corrupt, or cannot register a tracked publisher lease.
pub(crate) fn begin_library_publisher(cache_dir: &Path) -> Option<PublisherLease> {
    let reader = opened_library_store(cache_dir)?;
    match reader.store().publisher_lease() {
        Ok(lease) => Some(lease),
        Err(error) => {
            tracing::debug!(%error, "could not acquire library publisher lease");
            None
        }
    }
}

/// Open the library cache under `cache_dir`, outside every Salsa query,
/// returning an explicit [`LibraryCacheLease`] that keeps it open while held
/// (REQ-3114). The cache is best effort, so a store that can't be opened
/// returns `None`.
#[must_use = "hold the LibraryCacheLease while queries read the library cache"]
pub fn open_stub_cache_at(cache_dir: &Path) -> Option<LibraryCacheLease> {
    match open_library_store(cache_dir) {
        Ok(lease) => Some(lease),
        Err(e) => {
            tracing::debug!(
                "the library cache at {} didn't open: {e}",
                cache_dir.display()
            );
            None
        }
    }
}

/// Open the library cache under the default cache directory, outside every
/// Salsa query, returning an explicit [`LibraryCacheLease`] that keeps it
/// open while held (REQ-3114). The cache is best effort, so a store that
/// can't be opened returns `None` and leaves queries to decode archives.
#[must_use = "hold the LibraryCacheLease while queries read the shared library cache"]
pub fn open_stub_cache() -> Option<LibraryCacheLease> {
    open_stub_cache_at(&default_cache_dir(None))
}

/// Maintain the cache without holding the readiness registry across I/O.
fn maintain_library<R>(
    cache_dir: &Path,
    operation: impl FnOnce(&Path) -> Result<R, vlie_store::StoreError>,
) -> Result<R, vlie_store::StoreError> {
    let result = operation(cache_dir);
    ready_stores()
        .lock()
        .retain(|_, store| store.strong_count() > 0);
    result
}

/// Drop every cached stub and archive index.
///
/// # Errors
/// Returns a store error when maintenance fails.
pub fn clear_cache(cache_dir: &Path) -> Result<(), vlie_store::StoreError> {
    maintain_library(cache_dir, vlie_store::clear)
}

/// Inspect the shared library cache.
///
/// # Errors
/// Returns a store error when inspection fails.
pub fn library_cache_status() -> Result<vlie_store::StoreStatus, vlie_store::StoreError> {
    vlie_store::inspect(&default_cache_dir(None))
}

/// Clear the shared library cache.
///
/// # Errors
/// Returns an error when maintenance fails.
pub fn clear_library_cache() -> Result<(), vlie_store::StoreError> {
    clear_cache(&default_cache_dir(None))
}

/// Physically compact the shared library cache.
///
/// # Errors
/// Returns a store error when maintenance fails.
pub fn compact_library_cache() -> Result<vlie_store::CompactReport, vlie_store::StoreError> {
    maintain_library(&default_cache_dir(None), vlie_store::compact)
}
