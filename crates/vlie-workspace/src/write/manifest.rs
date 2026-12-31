// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Transaction backup directory, workspace coordination lock, and durable
//! manifest persistence under `.vlie/transactions/<run>/`.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use vlie_common::ContentHash;
use vlie_vfs::SourceEncoding;

use super::FaultHook;
use super::fs_ops::{
    atomic_rename, flush_dir, open_exclusive_temp, write_and_sync, write_and_sync_temp,
};

/// Relative directory under a workspace root where transaction runs live.
pub const TRANSACTIONS_DIR: &str = ".vlie/transactions";

const MANIFEST_FILE: &str = "manifest.json";
const FILES_DIR: &str = "files";
const GITIGNORE_FILE: &str = ".gitignore";
const LOCK_FILE: &str = ".lock";

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

fn default_encoding_name() -> String {
    SourceEncoding::utf8().name().to_owned()
}

/// Exclusive OS file lock serializing `write_batch`, `restore`, and `discard`
/// within one workspace.
pub(crate) struct WorkspaceLock {
    _file: File,
}

/// Check a recovery path against the workspace even in a standalone process.
pub(crate) fn check_recovery_path(workspace_root: &Path, path: &Path) -> io::Result<()> {
    let root = workspace_root.canonicalize()?;
    let canonical = vlie_common::filesystem::canonical_target(&std::path::absolute(path)?)?;
    vlie_common::filesystem::require_under(&canonical, [&*root])?;
    vlie_common::filesystem::check_workspace(path)
}

/// Acquire the exclusive workspace transaction lock at
/// `<workspace_root>/.vlie/transactions/.lock`.
pub(crate) fn acquire_lock(workspace_root: &Path) -> io::Result<WorkspaceLock> {
    let tx_root = transactions_root(workspace_root);
    check_recovery_path(workspace_root, &tx_root)?;
    fs::create_dir_all(&tx_root)?;
    check_recovery_path(workspace_root, &tx_root.join(GITIGNORE_FILE))?;
    ensure_gitignore(&tx_root)?;

    let lock_path = tx_root.join(LOCK_FILE);
    check_recovery_path(workspace_root, &lock_path)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)?;
    file.lock()?;
    Ok(WorkspaceLock { _file: file })
}

/// Ensure `<tx_root>/.gitignore` exists and contains `*\n`, synced to disk.
fn ensure_gitignore(tx_root: &Path) -> io::Result<()> {
    let gitignore = tx_root.join(GITIGNORE_FILE);
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&gitignore)
    {
        Ok(mut file) => write_and_sync(&mut file, b"*\n"),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// One file operation recorded in a transaction manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ManifestEntry {
    /// An existing file replaced in place.
    Replace {
        /// Target file path on disk.
        path: PathBuf,
        /// Backup file name inside `<run>/files/`.
        backup: String,
        /// Hash of the original file before this run.
        original_hash: ContentHash,
        /// Hash of the new text written by this run.
        written_hash: ContentHash,
        /// Sibling temporary file path used during the write.
        temp_path: PathBuf,
        /// Source encoding name used to hash and write this file.
        #[serde(default = "default_encoding_name")]
        encoding: String,
    },
    /// A brand-new file created by this run.
    Create {
        /// Target file path on disk.
        path: PathBuf,
        /// Hash of the text written by this run.
        written_hash: ContentHash,
        /// Source encoding name used to hash and write this file.
        #[serde(default = "default_encoding_name")]
        encoding: String,
    },
    /// An existing file moved from `from` to `to`.
    Move {
        /// Original path before the move.
        from: PathBuf,
        /// Destination path after the move.
        to: PathBuf,
        /// Backup file name inside `<run>/files/` holding the pre-run content.
        backup: String,
        /// Hash of the original file before this run.
        original_hash: ContentHash,
        /// Hash of the content present at `to` after the move (the new text's
        /// hash if `from` was also replaced in this run, otherwise the
        /// original hash).
        written_hash: ContentHash,
        /// Source encoding name used to hash this file.
        #[serde(default = "default_encoding_name")]
        encoding: String,
    },
    /// An existing file deleted by this run.
    Delete {
        /// Deleted file path on disk.
        path: PathBuf,
        /// Backup file name inside `<run>/files/`.
        backup: String,
        /// Hash of the original file before deletion.
        original_hash: ContentHash,
        /// Source encoding name used to hash this file.
        #[serde(default = "default_encoding_name")]
        encoding: String,
    },
}

/// On-disk manifest stored at `.vlie/transactions/<run>/manifest.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Manifest {
    /// Unique identifier for this transaction run.
    pub run_id: String,
    /// All operations in this run.
    pub entries: Vec<ManifestEntry>,
}

/// Path to `<workspace_root>/.vlie/transactions`.
pub(crate) fn transactions_root(workspace_root: &Path) -> PathBuf {
    vlie_common::join_path(workspace_root, Path::new(TRANSACTIONS_DIR))
}

/// Path to `<workspace_root>/.vlie/transactions/<run_id>`.
pub(crate) fn run_dir(workspace_root: &Path, run_id: &str) -> PathBuf {
    transactions_root(workspace_root).join(run_id)
}

/// Path to `<run_dir>/files`.
pub(crate) fn files_dir(dir: &Path) -> PathBuf {
    dir.join(FILES_DIR)
}

/// Path to the backup copy `<run_dir>/files/<backup_name>`.
pub(crate) fn backup_path(run_dir: &Path, backup_name: &str) -> PathBuf {
    files_dir(run_dir).join(backup_name)
}

/// Generate a collision-free run directory name.
pub(crate) fn generate_run_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let pid = std::process::id();
    let seq = RUN_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{millis}-{pid}-{seq}")
}

/// List any unfinished run IDs under `<workspace_root>/.vlie/transactions/`.
pub(crate) fn list_runs(workspace_root: &Path) -> io::Result<Vec<String>> {
    let root = transactions_root(workspace_root);
    check_recovery_path(workspace_root, &root)?;
    let read_dir = match fs::read_dir(&root) {
        Ok(rd) => rd,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut runs = Vec::new();
    for entry in read_dir {
        let entry = entry?;
        let name = entry.file_name();
        if name == GITIGNORE_FILE || name == LOCK_FILE {
            continue;
        }
        if entry.file_type()?.is_dir() {
            runs.push(name.to_string_lossy().into_owned());
        }
    }
    runs.sort();
    Ok(runs)
}

/// Ensure `.vlie/transactions/`, its `.gitignore` containing `*`, and
/// `<run>/files/` exist.
pub(crate) fn init_run_dir(workspace_root: &Path, run_id: &str) -> io::Result<PathBuf> {
    let tx_root = transactions_root(workspace_root);
    check_recovery_path(workspace_root, &tx_root)?;
    fs::create_dir_all(&tx_root)?;
    check_recovery_path(workspace_root, &tx_root.join(GITIGNORE_FILE))?;
    ensure_gitignore(&tx_root)?;

    let dir = tx_root.join(run_id);
    check_recovery_path(workspace_root, &dir)?;
    fs::create_dir_all(files_dir(&dir))?;
    Ok(dir)
}

/// Write already-verified `bytes` and `perms` into
/// `<run_dir>/files/<backup_name>` with `sync_all()` so the backup copy is
/// durable before source mutation without re-reading disk.
pub(crate) fn write_backup_bytes<H: FaultHook>(
    bytes: &[u8],
    perms: &fs::Permissions,
    dir: &Path,
    backup_name: &str,
    hook: &mut H,
) -> io::Result<()> {
    let dst = backup_path(dir, backup_name);
    let mut file = open_exclusive_temp(&dst)?;
    write_and_sync_temp(&mut file, bytes, perms)?;
    hook.on_backup_synced(&dst);
    Ok(())
}

/// Persist `manifest` atomically into `<run_dir>/manifest.json` and flush the
/// entire backup directory hierarchy (`<run>/files`, `<run>`,
/// `.vlie/transactions`, `.vlie`) before any source file is mutated.
pub(crate) fn write_manifest_and_flush_tree<H: FaultHook>(
    workspace_root: &Path,
    dir: &Path,
    manifest: &Manifest,
    hook: &mut H,
) -> io::Result<()> {
    let path = dir.join(MANIFEST_FILE);
    let tmp = dir.join(".manifest.json.vlie-tmp");
    let json = serde_json::to_vec_pretty(manifest).map_err(io::Error::other)?;
    // It stands for no other file, so it keeps what the system gives a new one.
    let mut file = open_exclusive_temp(&tmp)?;
    write_and_sync(&mut file, &json)?;
    drop(file);
    atomic_rename(&tmp, &path)?;

    let fdir = files_dir(dir);
    let tx_root = transactions_root(workspace_root);
    let vlie_dir = workspace_root.join(".vlie");
    for d in [fdir.as_path(), dir, tx_root.as_path(), vlie_dir.as_path()] {
        flush_dir(d)?;
        hook.on_dir_flush(d);
    }
    Ok(())
}

/// Read `<run_dir>/manifest.json`.
pub(crate) fn read_manifest(dir: &Path) -> io::Result<Manifest> {
    let path = dir.join(MANIFEST_FILE);
    vlie_common::filesystem::check_read(&path)?;
    let bytes = vlie_vfs::read_bytes(&path)?;
    serde_json::from_slice(&bytes)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))
}

/// Validate that a caller-supplied `run_id` is a single normal path component
/// and cannot escape `.vlie/transactions/`.
pub(crate) fn validate_run_id(run_id: &str) -> io::Result<()> {
    if run_id.is_empty() || run_id == "." || run_id == ".." || run_id.contains(['/', '\\', '\0']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid transaction run id: {run_id}"),
        ));
    }
    Ok(())
}

/// Validate that a manifest `backup` filename is a single normal path component
/// inside `<run>/files/`.
pub(crate) fn validate_backup_name(backup: &str) -> io::Result<()> {
    if backup.is_empty() || backup == "." || backup == ".." || backup.contains(['/', '\\', '\0']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid manifest backup filename: {backup}"),
        ));
    }
    Ok(())
}
