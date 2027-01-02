// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The permits that let one usage collection run at a time in a workspace,
//! across the sessions of a process and across processes (REQ-0773).

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use parking_lot::{Mutex, MutexGuard};
use rustc_hash::FxHashMap;
use salsa::Database;
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;

/// What a collection must hold while it runs: the gate of its collector, the
/// gate of each workspace folder in this process, and the file lock of each
/// folder among the processes that share the user cache.
pub struct Permits {
    gates: Vec<Arc<Mutex<()>>>,
    lock_paths: Vec<PathBuf>,
}

/// The permits of one running collection, given back when it drops.
pub struct Held<'a> {
    _files: Vec<File>,
    _gates: Vec<MutexGuard<'a, ()>>,
}

impl Permits {
    /// The permits a collection over `roots` needs, `local` being its
    /// collector's own gate and `cache` the user cache its lock files are in.
    pub(super) fn new(local: Arc<Mutex<()>>, roots: &[PathBuf], cache: &Path) -> Self {
        Self {
            gates: std::iter::once(local)
                .chain(collection_gates(roots))
                .collect(),
            lock_paths: usage_lock_paths(roots, cache),
        }
    }

    /// Wait for every permit. The wait looks at `snapshot`'s revision every
    /// 10 ms and unwinds once a change cancels it, so the change doesn't wait
    /// with it. A wait that ends so gives back what it took.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a lock file can't be opened or locked.
    pub fn hold(&self, snapshot: &VlieDatabase) -> std::io::Result<Held<'_>> {
        let gates = self
            .gates
            .iter()
            .map(|gate| {
                loop {
                    snapshot.unwind_if_revision_cancelled();
                    if let Some(guard) = gate.try_lock_for(Duration::from_millis(10)) {
                        break guard;
                    }
                }
            })
            .collect();
        let files = self
            .lock_paths
            .iter()
            .map(|path| lock_collection(path, snapshot))
            .collect::<std::io::Result<Vec<_>>>()?;
        Ok(Held {
            _files: files,
            _gates: gates,
        })
    }
}

/// Coordinate collectors by physical workspace folder. Taking gates in
/// canonical path order also covers overlapping multi-folder sessions.
fn collection_gates(roots: &[PathBuf]) -> Vec<Arc<Mutex<()>>> {
    type Gates = FxHashMap<PathBuf, Weak<Mutex<()>>>;
    static GATES: OnceLock<Mutex<Gates>> = OnceLock::new();
    let mut roots: Vec<_> = roots.iter().map(|root| Vfs::canonical_path(root)).collect();
    roots.sort();
    roots.dedup();
    let mut gates = GATES.get_or_init(Mutex::default).lock();
    gates.retain(|_, gate| gate.strong_count() > 0);
    roots
        .into_iter()
        .map(|root| {
            let entry = gates.entry(root).or_default();
            if let Some(gate) = entry.upgrade() {
                gate
            } else {
                let gate = Arc::new(Mutex::new(()));
                *entry = Arc::downgrade(&gate);
                gate
            }
        })
        .collect()
}

/// The root key is independent of the model and toolchain salts used for
/// index stores. Processes sharing this cache serialize the whole usage
/// calculation, not just its individual LMDB writes.
fn usage_lock_paths(roots: &[PathBuf], cache: &Path) -> Vec<PathBuf> {
    let mut keys: Vec<_> = roots
        .iter()
        .map(|root| {
            let root = Vfs::canonical_path(root);
            let key = vlie_core::ContentHash::of_bytes(root.as_os_str().as_encoded_bytes());
            cache.join("usage-collection").join(format!("{key}.lock"))
        })
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

/// Wait for the lock file at `path`, as [`Permits::hold`] waits.
fn lock_collection(path: &Path, snapshot: &VlieDatabase) -> std::io::Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    loop {
        snapshot.unwind_if_revision_cancelled();
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}
