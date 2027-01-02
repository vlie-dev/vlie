// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Transaction backup directory, workspace coordination lock, and durable
//! manifest persistence under `.vlie/transactions/<run>/`.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use vlie_core::ContentHash;
use vlie_runtime::filesystem;
use vlie_vfs::SourceEncoding;

use super::{NativeTransactionStorage, TransactionStorage};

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
    let canonical = vlie_core::canonical_target(&std::path::absolute(path)?)?;
    vlie_core::require_under(&canonical, [&*root])?;
    filesystem::validate_workspace_target(path)
}

/// Acquire the exclusive workspace transaction lock at
/// `<workspace_root>/.vlie/transactions/.lock`.
pub(crate) fn acquire_lock(
    workspace_root: &Path,
    storage: &mut impl TransactionStorage,
) -> io::Result<WorkspaceLock> {
    let tx_root = transactions_root(workspace_root);
    check_recovery_path(workspace_root, &tx_root)?;
    storage.create_directories(&tx_root)?;

    let lock_path = tx_root.join(LOCK_FILE);
    check_recovery_path(workspace_root, &lock_path)?;
    let file = filesystem::open_write(&lock_path)?;
    file.lock()?;
    check_recovery_path(workspace_root, &tx_root.join(GITIGNORE_FILE))?;
    ensure_gitignore(&tx_root, storage)?;
    Ok(WorkspaceLock { _file: file })
}

/// Ensure `<tx_root>/.gitignore` exists and contains `*\n`, synced to disk.
fn ensure_gitignore(tx_root: &Path, storage: &mut impl TransactionStorage) -> io::Result<()> {
    let gitignore = tx_root.join(GITIGNORE_FILE);
    match storage.create_new(&gitignore) {
        Ok(mut file) => {
            let result = storage.write_file(&gitignore, &mut file, b"*\n", None);
            drop(file);
            if result.is_err() {
                storage.remove_file(&gitignore)?;
            }
            result
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// One file operation recorded in a transaction manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ManifestEntry {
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
pub struct Manifest {
    /// Unique identifier for this transaction run.
    pub run_id: String,
    /// All operations in this run.
    pub entries: Vec<ManifestEntry>,
}

/// Path to `<workspace_root>/.vlie/transactions`.
pub(crate) fn transactions_root(workspace_root: &Path) -> PathBuf {
    vlie_core::join_path(workspace_root, Path::new(TRANSACTIONS_DIR))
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
pub fn generate_run_id() -> String {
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
    let read_dir = match filesystem::read_directory(&root) {
        Ok(rd) => rd,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut runs = Vec::new();
    for entry in read_dir {
        let name = entry.name;
        if name == GITIGNORE_FILE || name == LOCK_FILE {
            continue;
        }
        if entry.kind == filesystem::EntryKind::Directory {
            runs.push(name.to_string_lossy().into_owned());
        }
    }
    runs.sort();
    Ok(runs)
}

/// Ensure `.vlie/transactions/`, its `.gitignore` containing `*`, and
/// `<run>/files/` exist.
pub fn init_run_dir(workspace_root: &Path, run_id: &str) -> io::Result<PathBuf> {
    validate_run_id(run_id)?;
    let mut storage = NativeTransactionStorage;
    let _lock = acquire_lock(workspace_root, &mut storage)?;
    init_run_dir_with_storage(workspace_root, run_id, &mut storage).map_err(|error| error.source)
}

pub(crate) struct RunInitError {
    pub source: io::Error,
    pub journal_retained: bool,
}

impl From<io::Error> for RunInitError {
    fn from(source: io::Error) -> Self {
        Self {
            source,
            journal_retained: false,
        }
    }
}

pub(crate) fn init_run_dir_with_storage(
    workspace_root: &Path,
    run_id: &str,
    storage: &mut impl TransactionStorage,
) -> Result<PathBuf, RunInitError> {
    validate_run_id(run_id)?;
    let dir = transactions_root(workspace_root).join(run_id);
    check_recovery_path(workspace_root, &dir)?;
    // Own the run directory before creating its contents. An occupied name
    // is never a directory this attempt is authorized to clean up.
    storage.create_directory(&dir)?;
    if let Err(source) = storage.create_directory(&files_dir(&dir)) {
        match storage.remove_directory_tree(&dir) {
            Ok(()) => return Err(source.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(source.into()),
            Err(source) => {
                return Err(RunInitError {
                    source,
                    journal_retained: true,
                });
            }
        }
    }
    Ok(dir)
}

/// Write already-verified `bytes` and `perms` into
/// `<run_dir>/files/<backup_name>` with `sync_all()` so the backup copy is
/// durable before source mutation without re-reading disk.
pub(crate) fn write_backup_bytes<H: TransactionStorage>(
    bytes: &[u8],
    perms: &std::fs::Permissions,
    dir: &Path,
    backup_name: &str,
    storage: &mut H,
) -> io::Result<()> {
    let dst = backup_path(dir, backup_name);
    let mut file = storage.create_new(&dst)?;
    storage.write_file(&dst, &mut file, bytes, Some(perms))
}

/// Persist `manifest` atomically into `<run_dir>/manifest.json` and flush the
/// entire backup directory hierarchy (`<run>/files`, `<run>`,
/// `.vlie/transactions`, `.vlie`) before any source file is mutated.
pub fn write_manifest_and_flush_tree<H: TransactionStorage>(
    workspace_root: &Path,
    dir: &Path,
    manifest: &Manifest,
    storage: &mut H,
) -> io::Result<()> {
    let path = dir.join(MANIFEST_FILE);
    let tmp = dir.join(".manifest.json.vlie-tmp");
    let json = serde_json::to_vec_pretty(manifest).map_err(io::Error::other)?;
    // It stands for no other file, so it keeps what the system gives a new one.
    let mut file = storage.create_new(&tmp)?;
    storage.write_file(&tmp, &mut file, &json, None)?;
    drop(file);
    storage.rename(&tmp, &path)?;

    let fdir = files_dir(dir);
    let tx_root = transactions_root(workspace_root);
    let vlie_dir = workspace_root.join(".vlie");
    for d in [fdir.as_path(), dir, tx_root.as_path(), vlie_dir.as_path()] {
        storage.flush_directory(d)?;
    }
    Ok(())
}

/// Read `<run_dir>/manifest.json`.
pub fn read_manifest(dir: &Path) -> io::Result<Manifest> {
    let path = dir.join(MANIFEST_FILE);
    let mut bytes = Vec::new();
    filesystem::open_workspace_read(&path)?.read_to_end(&mut bytes)?;
    serde_json::from_slice(&bytes)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))
}

/// Validate that a caller-supplied `run_id` is a single unambiguous path
/// component and cannot escape or alias entries in `.vlie/transactions/`.
pub(crate) fn validate_run_id(run_id: &str) -> io::Result<()> {
    if !is_normal_file_name(run_id)
        || run_id.eq_ignore_ascii_case(GITIGNORE_FILE)
        || run_id.eq_ignore_ascii_case(LOCK_FILE)
    {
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
    if !is_normal_file_name(backup) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid manifest backup filename: {backup}"),
        ));
    }
    Ok(())
}

fn is_normal_file_name(name: &str) -> bool {
    // Windows strips trailing dots and spaces and interprets colons as
    // alternate data stream separators. Reject these spellings on every
    // platform so a journal has the same identity wherever it is opened.
    !name.contains(['/', '\\', '\0', ':'])
        && !name.ends_with(['.', ' '])
        && matches!(
            Path::new(name).components().next(),
            Some(std::path::Component::Normal(_))
        )
}
