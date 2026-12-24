// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Retention for toolchain-salted workspace environments.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use crate::lock::{LockError, WRITE_LOCK_TIMEOUT, lock_until};
use crate::{Store, StoreError};

/// Keep four recent toolchains, with excess live environments retained until
/// a later open can remove them.
const RETAINED_STORES: usize = 4;

fn lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}

fn is_digest(value: &str) -> bool {
    value.len() == 16 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn opening_order(dir: &Path) -> u64 {
    fs::read_to_string(dir.join("opened"))
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or_default()
}

impl Store {
    /// Open a salted workspace directory and prune unused siblings of the same project.
    ///
    /// # Errors
    /// Returns an error if the directory or project lock cannot be opened, or
    /// the store itself cannot be opened.
    pub fn shared_retained(dir: &Path) -> Result<Arc<Self>, StoreError> {
        let parent = dir
            .parent()
            .ok_or_else(|| io::Error::other("missing cache parent"))?;
        let name = dir
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| io::Error::other("invalid salted store name"))?;
        let (project, _salt) = name
            .split_once('-')
            .filter(|(project, salt)| is_digest(project) && is_digest(salt))
            .ok_or_else(|| io::Error::other("invalid project key or store salt"))?;
        fs::create_dir_all(parent)?;
        let parent = parent.canonicalize()?;
        let dir = parent.join(name);
        // Serialize opens and pruning so a peer cannot enter a candidate
        // between checking its recovery leases and removing it.
        let gate = lock_file(&parent.join(format!("{project}.lock")))?;
        lock_until(&gate, Instant::now() + WRITE_LOCK_TIMEOUT).map_err(|error| match error {
            LockError::Contended => {
                io::Error::new(io::ErrorKind::TimedOut, "workspace retention lock is busy")
            }
            LockError::Io(error) => error,
        })?;
        let store = Self::shared(&dir)?;
        let mut latest = opening_order(&dir);
        let mut siblings = Vec::new();
        for entry in fs::read_dir(&parent)?.flatten() {
            let path = entry.path();
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) || path == dir {
                continue;
            }
            let sibling = entry.file_name();
            let Some((key, salt)) = sibling.to_str().and_then(|name| name.split_once('-')) else {
                continue;
            };
            if key != project || !is_digest(salt) {
                continue;
            }
            let opened = opening_order(&path);
            latest = latest.max(opened);
            siblings.push((opened, path));
        }
        // A sequence under the project gate orders even opens in the same
        // filesystem clock tick and survives wall-clock corrections.
        fs::write(dir.join("opened"), latest.saturating_add(1).to_string())?;
        siblings.sort();
        let mut excess = (siblings.len() + 1).saturating_sub(RETAINED_STORES);
        for (_, path) in siblings {
            if excess == 0 {
                break;
            }
            if remove_unused(&path, true) {
                excess -= 1;
            }
        }
        Ok(store)
    }

    /// Discard recognized, unused project-local workspace formats. Refuse
    /// redirected paths and preserve files that do not belong to the store.
    pub fn remove_legacy_workspace_store(project_root: &Path) {
        let Ok(root) = project_root.canonicalize() else {
            return;
        };
        let mut dir = root;
        for component in [".vlie", "cache", "index"] {
            dir = dir.join(component);
            if !real_directory(&dir) {
                return;
            }
        }
        remove_unused(&dir, false);
    }
}

/// The exact directory must exist and must resolve without following a link
/// in any component. The caller starts at a canonical project or cache root.
fn real_directory(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|metadata| metadata.is_dir())
        && dir.canonicalize().is_ok_and(|canonical| canonical == dir)
}

/// Files in an LMDB format. A directory with extra entries is left alone,
/// even if its name looks like a format directory.
const FORMAT_FILES: &[&str] = &[
    "data.mdb",
    "lock.mdb",
    "recovery.lock",
    "writer.lock",
    "turnstile.lock",
    "corrupt",
];

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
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
                    entry.file_type().is_ok_and(|kind| kind.is_file())
                        && entry
                            .file_name()
                            .to_str()
                            .is_some_and(|name| FORMAT_FILES.contains(&name))
                })
            })
        })
}

fn remove_format(dir: &Path) {
    if !is_format(dir) {
        return;
    }
    let lease_path = dir.join("recovery.lock");
    let Ok(lease) = OpenOptions::new().read(true).write(true).open(&lease_path) else {
        return;
    };
    if lease.try_lock().is_err() || !is_format(dir) {
        return;
    }
    // Remove only the known files, with the recovery lease held. Never
    // recursively delete contents supplied by a workspace or cache user.
    for name in FORMAT_FILES
        .iter()
        .copied()
        .filter(|name| *name != "recovery.lock")
    {
        if !real_directory(dir) {
            return;
        }
        let path = dir.join(name);
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return,
        }
    }
    if real_directory(dir) && fs::remove_file(lease_path).is_ok() {
        drop(lease);
        if real_directory(dir) {
            let _ = fs::remove_dir(dir);
        }
    }
}

fn remove_unused(dir: &Path, salted: bool) -> bool {
    if !real_directory(dir) {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        remove_format(&entry.path());
    }
    if !real_directory(dir) {
        return false;
    }
    // Keep the opening order if an active or unrecognized format remains.
    let marker = dir.join("opened");
    if salted
        && fs::read_dir(dir).is_ok_and(|mut entries| {
            entries.all(|entry| {
                entry.is_ok_and(|entry| {
                    entry.path() == marker && entry.file_type().is_ok_and(|kind| kind.is_file())
                })
            })
        })
        && regular_file(&marker)
    {
        let _ = fs::remove_file(marker);
    }
    fs::remove_dir(dir).is_ok()
}
