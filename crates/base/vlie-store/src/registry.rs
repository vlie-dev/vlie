// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Process-local registry of open LMDB store environments.
//!
//! The registry never retains a strong `Arc<Store>` on its own: every open
//! environment is owned strictly by active leases (`StoreLease`, `ReaderLease`,
//! `PublisherLease`, or an explicit `Arc<Store>`). When the last lease drops,
//! [`Store`] transitions its entry to `Closing`, closes its LMDB mapping and
//! OS recovery lease, and removes the entry from the registry so idle handles
//! are retired without allowing duplicate LMDB opens on the same path.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use parking_lot::{Condvar, Mutex};
use rustc_hash::{FxBuildHasher, FxHashMap};

use crate::{Store, StoreError};

/// Lifecycle state of one canonical format directory in this process.
enum Entry {
    /// An open or exclusive maintenance operation owns this path exclusively.
    Busy,
    /// An initialized environment owned by one or more live leases.
    Live(Weak<Store>),
    /// The last lease dropped and its thread is closing LMDB and `recovery.lock`.
    Closing,
}

static REGISTRY: Mutex<FxHashMap<PathBuf, Entry>> =
    Mutex::new(FxHashMap::with_hasher(FxBuildHasher));
static REGISTRY_CV: Condvar = Condvar::new();

/// Holds an exclusive `Entry::Busy` slot in the registry until disarmed or
/// dropped, guaranteeing failed or unwinding opens leave no entry behind.
pub struct BusyGuard {
    path: PathBuf,
    active: bool,
}

impl BusyGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        if self.active {
            REGISTRY.lock().remove(&self.path);
            REGISTRY_CV.notify_all();
        }
    }
}

/// How [`crate::inspect`] accesses a canonical store directory.
pub(crate) enum InspectAccess {
    /// An environment is already live in this process; inspect it through this handle.
    Live(Arc<Store>),
    /// No environment is live; the caller holds `Entry::Busy` for a transient open.
    Transient(BusyGuard),
}

/// Return the live environment for `key` or open a new one while holding
/// `Entry::Busy` for `key` alone so unrelated directories remain unblocked.
pub(crate) fn open_or_get(
    key: PathBuf,
    open: impl FnOnce(&Path) -> Result<Store, StoreError>,
) -> Result<Arc<Store>, StoreError> {
    let mut guard = {
        let mut registry = REGISTRY.lock();
        loop {
            match registry.get(&key) {
                Some(Entry::Live(weak)) => {
                    if let Some(store) = weak.upgrade() {
                        return Ok(store);
                    }
                    // The last lease just dropped; wait for `Store::drop` to finish
                    // closing LMDB before opening a fresh environment on this path.
                    REGISTRY_CV.wait(&mut registry);
                }
                Some(Entry::Busy | Entry::Closing) => {
                    REGISTRY_CV.wait(&mut registry);
                }
                None => {
                    registry.insert(key.clone(), Entry::Busy);
                    break BusyGuard::new(key.clone());
                }
            }
        }
    };

    let store = Arc::new(open(&key)?);
    store.registered.store(true, Ordering::Release);
    {
        let mut registry = REGISTRY.lock();
        guard.disarm();
        registry.insert(key, Entry::Live(Arc::downgrade(&store)));
    }
    REGISTRY_CV.notify_all();
    Ok(store)
}

/// Upgrade an already-live environment for `key` without opening or creating
/// anything on disk.
pub(crate) fn live_store(key: &Path) -> Option<Arc<Store>> {
    let registry = REGISTRY.lock();
    match registry.get(key) {
        Some(Entry::Live(weak)) => weak.upgrade(),
        Some(Entry::Busy | Entry::Closing) | None => None,
    }
}

/// Snapshot all currently live environments in the registry.
///
/// The registry lock is dropped before returning so callers never drop an
/// `Arc<Store>` while holding it.
pub(crate) fn live_stores() -> Vec<Arc<Store>> {
    let registry = REGISTRY.lock();
    registry
        .values()
        .filter_map(|entry| match entry {
            Entry::Live(weak) => weak.upgrade(),
            Entry::Busy | Entry::Closing => None,
        })
        .collect()
}

/// Acquire inspect access for `key`: either a strong handle to a live
/// environment (with no `Entry::Busy` held) or an exclusive `BusyGuard` for a
/// transient read-only open.
pub(crate) fn enter_inspect(key: PathBuf) -> InspectAccess {
    let mut registry = REGISTRY.lock();
    loop {
        match registry.get(&key) {
            Some(Entry::Live(weak)) => {
                if let Some(store) = weak.upgrade() {
                    return InspectAccess::Live(store);
                }
                REGISTRY_CV.wait(&mut registry);
            }
            Some(Entry::Busy | Entry::Closing) => {
                REGISTRY_CV.wait(&mut registry);
            }
            None => {
                registry.insert(key.clone(), Entry::Busy);
                return InspectAccess::Transient(BusyGuard::new(key));
            }
        }
    }
}

/// Acquire exclusive `Entry::Busy` access for `compact` or `clear`.
///
/// Returns [`StoreError::ReadOnly`] when any live lease holds `key` open in
/// this process, and waits if a dying environment is currently closing.
pub(crate) fn enter_exclusive(key: PathBuf) -> Result<BusyGuard, StoreError> {
    let mut registry = REGISTRY.lock();
    loop {
        match registry.get(&key) {
            Some(Entry::Live(weak)) if weak.strong_count() > 0 => {
                return Err(StoreError::ReadOnly {
                    holder: std::process::id().to_string(),
                });
            }
            Some(Entry::Live(_) | Entry::Busy | Entry::Closing) => {
                REGISTRY_CV.wait(&mut registry);
            }
            None => {
                registry.insert(key.clone(), Entry::Busy);
                return Ok(BusyGuard::new(key));
            }
        }
    }
}

/// Mark a registered environment as closing before its LMDB mapping and
/// recovery lease are dropped.
pub(crate) fn begin_close(path: &Path) {
    let mut registry = REGISTRY.lock();
    if let Some(entry) = registry.get_mut(path) {
        *entry = Entry::Closing;
    }
}

/// Remove a closed environment from the registry and wake waiting openers.
pub(crate) fn finish_close(path: &Path) {
    REGISTRY.lock().remove(path);
    REGISTRY_CV.notify_all();
}

#[cfg(feature = "test-utils")]
pub fn enter_busy_for_test(key: PathBuf) -> BusyGuard {
    let mut registry = REGISTRY.lock();
    loop {
        if !registry.contains_key(&key) {
            registry.insert(key.clone(), Entry::Busy);
            return BusyGuard::new(key);
        }
        REGISTRY_CV.wait(&mut registry);
    }
}
