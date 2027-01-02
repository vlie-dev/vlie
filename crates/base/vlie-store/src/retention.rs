// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Retention for the salted workspace stores of a repository group.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::lease::{PUBLISHERS_DIR, RecoveryLease, is_publisher_lease_file};
use crate::lock::{LockError, lock_until};
use crate::{Checkout, LeaseKind, Store, StoreError, StoreLease, StoreOptions};

/// How many recently opened stores each checkout keeps, one per toolchain
/// and project model. A store beyond them that a peer has open stays until a
/// later open can remove it.
const RETAINED_STORES: usize = 4;

/// The file of a group whose lock serializes opening and pruning its stores.
const RETENTION_LOCK: &str = "retention.lock";

/// The prefix of the file recording when a checkout last opened a store,
/// which the checkout's id completes.
const OPENED: &str = "opened-";

fn lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}

fn is_digest(value: &str, digits: usize) -> bool {
    value.len() == digits && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Whether `name` is a record of an opening: a checkout's, or the one a
/// store keyed by its project alone holds.
fn is_opening(name: &str) -> bool {
    name == "opened"
        || name
            .strip_prefix(OPENED)
            .is_some_and(|checkout| is_digest(checkout, 32))
}

/// One checkout's last opening of a store.
struct Opening {
    /// Its place in the order of all openings of the group's stores.
    order: u64,
    /// The name of the record, which names the checkout.
    checkout: String,
    /// Whether the checkout's directory still exists.
    live: bool,
}

/// The openings recorded in the store directory `dir`. A record is the
/// opening's order, a newline and the checkout's directory.
fn openings(dir: &Path) -> Vec<Opening> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let checkout = entry.file_name().into_string().ok()?;
            if !checkout.starts_with(OPENED) || !is_opening(&checkout) {
                return None;
            }
            let record = fs::read(entry.path()).ok()?;
            let split = record.iter().position(|&byte| byte == b'\n')?;
            let root = vlie_core::path_from_bytes(&record[split + 1..]);
            Some(Opening {
                order: std::str::from_utf8(&record[..split]).ok()?.parse().ok()?,
                checkout,
                live: root.try_exists().unwrap_or(true),
            })
        })
        .collect()
}

/// The stores of `stores` that some live checkout opened among its latest
/// [`RETAINED_STORES`]. What a deleted checkout opened keeps no store.
fn retained(stores: &[(PathBuf, Vec<Opening>)]) -> FxHashSet<PathBuf> {
    let mut latest: FxHashMap<&str, Vec<(u64, &Path)>> = FxHashMap::default();
    for (dir, openings) in stores {
        for opening in openings.iter().filter(|opening| opening.live) {
            latest
                .entry(&opening.checkout)
                .or_default()
                .push((opening.order, dir));
        }
    }
    let mut retained = FxHashSet::default();
    for mut opened in latest.into_values() {
        opened.sort_unstable_by(|a, b| b.cmp(a));
        opened.truncate(RETAINED_STORES);
        retained.extend(opened.into_iter().map(|(_, dir)| dir.to_path_buf()));
    }
    retained
}

impl Store {
    /// Open the salted store at `dir`, `<group>/<salt>`, for `checkout` as a
    /// [`LeaseKind::Worktree`] [`StoreLease`], and prune the unused stores of
    /// the group that no live checkout opened recently.
    ///
    /// Each live checkout keeps the four stores it opened last, this one
    /// included, so worktrees on different project models never evict each
    /// other's, and what a deleted one opened counts for nothing.
    ///
    /// # Errors
    /// Returns an error for invalid limits, if the directory or group lock
    /// cannot be opened, or if the store itself cannot be opened.
    pub fn open_worktree(dir: &Path, checkout: &Checkout) -> Result<StoreLease, StoreError> {
        StoreOptions::default().open_worktree(dir, checkout)
    }

    /// Discard the unused stores under `cache` that are keyed by the
    /// directory `project_root` alone, which no build of this format opens,
    /// once nothing has opened or written one for `idle`: a build of an
    /// earlier format may run beside this one and keeps its store
    /// (REQ-0772). Refuse redirected paths and preserve files that do not
    /// belong to a store.
    pub fn remove_project_keyed_stores(cache: &Path, project_root: &Path, idle: Duration) {
        if let Err(error) = remove_project_keyed(cache, project_root, idle) {
            tracing::trace!(%error, "kept the stores keyed by a project");
        }
    }

    /// Discard recognized, unused project-local workspace formats. Refuse
    /// redirected paths and preserve files that do not belong to the store.
    pub fn remove_legacy_workspace_store(project_root: &Path) {
        if let Err(error) = remove_project_local(project_root) {
            tracing::trace!(%error, "kept the store of a project directory");
        }
    }
}

impl StoreOptions {
    /// The store at `dir` as [`Store::open_worktree`] opens it, within these
    /// limits. Another opening of the group is waited for as long as a write
    /// waits for its lock.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid limits, if the directory or group lock
    /// cannot be opened, or if the store itself cannot be opened.
    pub fn open_worktree(self, dir: &Path, checkout: &Checkout) -> Result<StoreLease, StoreError> {
        crate::require_unconfined()?;
        self.validate()?;
        let group = dir
            .parent()
            .ok_or_else(|| io::Error::other("missing cache parent"))?;
        let salt = dir
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|salt| is_digest(salt, 16))
            .ok_or_else(|| io::Error::other("invalid store salt"))?;
        if !group
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| is_digest(name, 64))
        {
            return Err(io::Error::other("invalid repository group").into());
        }
        fs::create_dir_all(group)?;
        let group = group.canonicalize()?;
        let dir = group.join(salt);
        // Serialize opens and pruning so a peer cannot enter a candidate
        // between checking its recovery leases and removing it.
        let gate = lock_file(&group.join(RETENTION_LOCK))?;
        lock_until(&gate, crate::lock::deadline(self.writer_wait)?).map_err(
            |error| match error {
                LockError::Contended => {
                    io::Error::new(io::ErrorKind::TimedOut, "workspace retention lock is busy")
                }
                LockError::Io(error) => error,
            },
        )?;
        let store = self.open(&dir)?;
        let mut stores = Vec::new();
        for entry in fs::read_dir(&group)?.flatten() {
            let salted = entry
                .file_name()
                .to_str()
                .is_some_and(|name| is_digest(name, 16));
            if salted && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let path = entry.path();
                let openings = openings(&path);
                stores.push((path, openings));
            }
        }
        // A sequence under the group gate orders even opens in the same
        // filesystem clock tick and survives wall-clock corrections.
        let latest = stores
            .iter()
            .flat_map(|(_, openings)| openings)
            .map(|opening| opening.order)
            .max()
            .unwrap_or_default();
        let opening = Opening {
            order: latest.saturating_add(1),
            checkout: format!("{OPENED}{:032x}", u128::from_be_bytes(checkout.id())),
            live: true,
        };
        let mut record = format!("{}\n", opening.order).into_bytes();
        record.extend_from_slice(checkout.root().as_os_str().as_encoded_bytes());
        fs::write(dir.join(&opening.checkout), record)?;
        for (path, openings) in &mut stores {
            if *path == dir {
                openings.retain(|earlier| earlier.checkout != opening.checkout);
                openings.push(opening);
                break;
            }
        }

        let retained = retained(&stores);
        for (path, _) in &stores {
            // This one is open, whatever the listing found.
            if *path != dir && !retained.contains(path) {
                discard(path, true);
            }
        }
        Ok(store.lease(LeaseKind::Worktree))
    }
}

fn remove_project_keyed(
    cache: &Path,
    project_root: &Path,
    idle: Duration,
) -> Result<(), StoreError> {
    crate::require_unconfined()?;
    let index = cache.canonicalize()?.join("index");
    let root = project_root.canonicalize()?;
    unredirected(&index)?;
    let key = xxhash_rust::xxh3::xxh3_64(root.as_os_str().as_encoded_bytes());
    let key = format!("{key:016x}");
    let gate_path = index.join(format!("{key}.lock"));
    let gate = OpenOptions::new().read(true).write(true).open(&gate_path)?;
    // A peer that holds the gate is opening one of these stores.
    gate.try_lock().map_err(io::Error::from)?;
    let mut emptied = true;
    for entry in fs::read_dir(&index)?.flatten() {
        let name = entry.file_name();
        let salted = name
            .to_str()
            .and_then(|name| name.split_once('-'))
            .is_some_and(|(project, salt)| project == key && is_digest(salt, 16));
        if salted {
            let store = entry.path();
            emptied &= is_idle(&store, idle) && discard(&store, true);
        }
    }
    if emptied {
        fs::remove_file(gate_path)?;
        // Fails while another project still has a store here.
        fs::remove_dir(index)?;
    }
    Ok(())
}

fn remove_project_local(project_root: &Path) -> Result<(), StoreError> {
    crate::require_unconfined()?;
    let mut dir = project_root.canonicalize()?;
    for component in [".vlie", "cache", "index"] {
        dir = dir.join(component);
        unredirected(&dir)?;
    }
    discard(&dir, false);
    Ok(())
}

/// The exact directory must exist and must resolve without following a link
/// in any component. The caller starts at a canonical project or cache root.
fn real_directory(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|metadata| metadata.is_dir())
        && dir.canonicalize().is_ok_and(|canonical| canonical == dir)
}

/// Fails unless `dir` is a [`real_directory`].
fn unredirected(dir: &Path) -> io::Result<()> {
    if real_directory(dir) {
        Ok(())
    } else {
        Err(io::Error::other("the store directory is missing or a link"))
    }
}

/// Whether nothing has changed a file of the store directory `dir` for
/// `limit`. Opening a store writes its record and a commit its data, so the
/// files tell when a build last used it. A time that can't be read, or that
/// lies ahead of the clock, counts as now.
fn is_idle(dir: &Path, limit: Duration) -> bool {
    let within = |dir: &Path| {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
    };
    within(dir)
        .flat_map(|path| within(&path).chain([path.clone()]).collect::<Vec<_>>())
        .filter(|path| regular_file(path))
        .all(|path| {
            let modified = fs::metadata(path).and_then(|metadata| metadata.modified());
            let age = modified.ok().and_then(|time| time.elapsed().ok());
            age.unwrap_or_default() >= limit
        })
}

/// Files in an LMDB format, in the order they are removed. A directory with
/// extra entries is left alone, even if its name looks like a format
/// directory. `recovery.lock` goes last, because it is locked meanwhile.
const FORMAT_FILES: &[&str] = &[
    "data.mdb",
    "lock.mdb",
    "writer.lock",
    "turnstile.lock",
    "waiters.lock",
    "corrupt",
    "recovery.lock",
];

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

fn is_publishers_dir(dir: &Path) -> bool {
    real_directory(dir)
        && fs::read_dir(dir).is_ok_and(|mut entries| {
            entries.all(|entry| {
                entry.is_ok_and(|entry| {
                    entry.file_type().is_ok_and(|kind| kind.is_file())
                        && entry
                            .file_name()
                            .to_str()
                            .is_some_and(is_publisher_lease_file)
                })
            })
        })
}

fn is_format(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("format-"))
        .is_some_and(|version| {
            version
                .parse::<u32>()
                .is_ok_and(|version_number| version == version_number.to_string())
        })
        && real_directory(dir)
        && ["data.mdb", "lock.mdb", "recovery.lock"]
            .iter()
            .all(|name| regular_file(&dir.join(name)))
        && fs::read_dir(dir).is_ok_and(|mut entries| {
            entries.all(|entry| {
                entry.is_ok_and(|entry| {
                    let name = entry.file_name();
                    let Some(name) = name.to_str() else {
                        return false;
                    };
                    if name == PUBLISHERS_DIR {
                        return entry.file_type().is_ok_and(|kind| kind.is_dir())
                            && is_publishers_dir(&entry.path());
                    }
                    entry.file_type().is_ok_and(|kind| kind.is_file())
                        && FORMAT_FILES.contains(&name)
                })
            })
        })
}

/// Remove the format directory `dir` if nothing has it open. Anything that
/// isn't one stays as it is.
fn remove_format(dir: &Path) -> io::Result<()> {
    let Some(lease) = RecoveryLease::try_lock_existing_exclusive(dir) else {
        return Ok(());
    };
    // Checked with the lease held, so no build is opening it now.
    if !is_format(dir) {
        return Ok(());
    }
    let publishers = dir.join(PUBLISHERS_DIR);
    if real_directory(&publishers) {
        for entry in fs::read_dir(&publishers)? {
            fs::remove_file(entry?.path())?;
        }
        fs::remove_dir(&publishers)?;
    }
    // Remove only the known files. Never recursively delete contents
    // supplied by a workspace or cache user.
    for name in FORMAT_FILES {
        unredirected(dir)?;
        match fs::remove_file(dir.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    drop(lease);
    unredirected(dir)?;
    fs::remove_dir(dir)
}

/// Remove the unused formats of the store directory `dir`, and the directory
/// with its records of openings once no format remains. Returns whether the
/// directory is gone.
fn discard(dir: &Path, salted: bool) -> bool {
    remove_unused(dir, salted)
        .inspect_err(|error| tracing::trace!(%error, path = %dir.display(), "kept a store"))
        .is_ok()
}

fn remove_unused(dir: &Path, salted: bool) -> io::Result<()> {
    unredirected(dir)?;
    for entry in fs::read_dir(dir)?.flatten() {
        // A format that stays keeps the directory below.
        let _ = remove_format(&entry.path());
    }
    unredirected(dir)?;
    if salted {
        // Keep the opening order if an active or unrecognized format remains.
        let mut records = Vec::new();
        for entry in fs::read_dir(dir)?.flatten() {
            let recognized = entry.file_name().to_str().is_some_and(is_opening)
                && entry.file_type().is_ok_and(|kind| kind.is_file());
            if !recognized {
                return Err(io::Error::other("the directory holds more than a store"));
            }
            records.push(entry.path());
        }
        for record in records {
            fs::remove_file(record)?;
        }
    }
    fs::remove_dir(dir)
}
