// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared atomic disk writer for refactoring edits (`SPC-0350`).
//!
//! Takes owned triples of path, expected hash, and new text, plus files to
//! create, delete, and move (each carrying its [`SourceEncoding`]). Enforces
//! pre-flight refusals (hash mismatch on every existing touched file,
//! uncommitted changes, unsaved editor buffers, symlinks, occupied
//! create/move targets, unfinished runs), serializes concurrent writers/recovery
//! under a workspace lock, durably backs up touched files under
//! `.vlie/transactions/<run>/`, writes exclusive sibling temporaries, renames
//! atomically, rolls back on any failure, and provides [`restore`] and
//! [`discard`] recovery entry points.

mod apply;
/// Transaction fs ops operations.
mod fs_ops;
/// Transaction git operations.
mod git;
/// Transaction manifest operations.
mod manifest;
mod preflight;
mod recovery;
mod storage;

pub use storage::{NativeTransactionStorage, TransactionStorage};

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use vlie_core::ContentHash;
use vlie_vfs::SourceEncoding;

pub use fs_ops::{ERROR_SHARING_VIOLATION, retry_on_sharing_violation, sibling_temp_path};
pub use git::{
    GitDirtyStatus, git_dirty_files_with_runner, git_dirty_files_with_trust_dir,
    normalize_for_dirty_check, parse_porcelain_z,
};
pub use manifest::{
    Manifest, ManifestEntry, TRANSACTIONS_DIR, generate_run_id, init_run_dir, read_manifest,
    write_manifest_and_flush_tree,
};
pub use preflight::check_dirty_paths;

use apply::{ApplyState, execute_write, rollback, stage_backups_and_manifest};
use manifest::{
    WorkspaceLock, acquire_lock, init_run_dir_with_storage, list_runs, run_dir, transactions_root,
    validate_run_id,
};
use preflight::{check_unfinished_runs, check_unsaved_buffers, preflight_checks};
use recovery::{discard_unlocked, restore_unlocked};

/// A replacement of an existing file's text, guarded by its expected hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileReplacement {
    /// Path to the existing file on disk.
    pub path: PathBuf,
    /// Hash of the text the edits were computed on (`REQ-0649`).
    pub expected_hash: ContentHash,
    /// Full replacement text to write.
    pub new_text: String,
    /// Source encoding of the file (defaults to UTF-8).
    pub encoding: SourceEncoding,
}

impl FileReplacement {
    /// Construct a UTF-8 file replacement.
    pub fn new(
        path: impl Into<PathBuf>,
        expected_hash: ContentHash,
        new_text: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            expected_hash,
            new_text: new_text.into(),
            encoding: SourceEncoding::utf8(),
        }
    }
}

/// A brand-new file to create on disk (`REQ-0677`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileCreate {
    /// Target path for the new file (must not already exist).
    pub path: PathBuf,
    /// Initial text to write.
    pub text: String,
    /// Source encoding to write the file with (defaults to UTF-8).
    pub encoding: SourceEncoding,
}

impl FileCreate {
    /// Construct a UTF-8 file creation.
    pub fn new(path: impl Into<PathBuf>, text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            text: text.into(),
            encoding: SourceEncoding::utf8(),
        }
    }
}

/// A file move from `from` to `to`, guarded by the source's expected hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMove {
    /// Existing source path on disk.
    pub from: PathBuf,
    /// Destination path on disk (must not already exist).
    pub to: PathBuf,
    /// Hash of `from`'s text when the move was computed (`REQ-0649`).
    pub expected_hash: ContentHash,
    /// Source encoding of the moved file (defaults to UTF-8).
    pub encoding: SourceEncoding,
}

impl FileMove {
    /// Construct a UTF-8 file move.
    pub fn new(
        from: impl Into<PathBuf>,
        to: impl Into<PathBuf>,
        expected_hash: ContentHash,
    ) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            expected_hash,
            encoding: SourceEncoding::utf8(),
        }
    }
}

/// A file deletion, guarded by the file's expected hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDelete {
    /// Existing path on disk to delete.
    pub path: PathBuf,
    /// Hash of the file's text when the deletion was computed (`REQ-0649`).
    pub expected_hash: ContentHash,
    /// Source encoding of the deleted file (defaults to UTF-8).
    pub encoding: SourceEncoding,
}

impl FileDelete {
    /// Construct a UTF-8 file deletion.
    pub fn new(path: impl Into<PathBuf>, expected_hash: ContentHash) -> Self {
        Self {
            path: path.into(),
            expected_hash,
            encoding: SourceEncoding::utf8(),
        }
    }
}

/// A batch of filesystem edits to apply all or nothing (`REQ-0648`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteBatch {
    /// Existing files to replace, each guarded by its expected content hash.
    pub replacements: Vec<FileReplacement>,
    /// New files to create (refused if any target already exists).
    pub creates: Vec<FileCreate>,
    /// Existing files to delete, each guarded by its expected content hash.
    pub deletes: Vec<FileDelete>,
    /// Existing files to move to new unoccupied paths, each guarded by its
    /// expected content hash.
    pub moves: Vec<FileMove>,
}

impl WriteBatch {
    /// Every file the transaction touches, including both endpoints of a move.
    pub fn touched_paths(&self) -> impl Iterator<Item = &Path> {
        self.replacements
            .iter()
            .map(|r| r.path.as_path())
            .chain(self.creates.iter().map(|c| c.path.as_path()))
            .chain(self.deletes.iter().map(|d| d.path.as_path()))
            .chain(
                self.moves
                    .iter()
                    .flat_map(|m| [m.from.as_path(), m.to.as_path()]),
            )
    }

    /// Whether the batch makes no filesystem changes.
    pub fn is_empty(&self) -> bool {
        self.replacements.is_empty()
            && self.creates.is_empty()
            && self.deletes.is_empty()
            && self.moves.is_empty()
    }
}

/// Options controlling how [`write_batch`] guards its writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteOptions {
    /// Allow writing to files with uncommitted changes or in a workspace
    /// without version control (`REQ-0656`).
    pub allow_dirty: bool,
    /// Explicit per-user config directory for workspace trust lookup; `None`
    /// uses `vlie_core::user_config_dir()`.
    pub trust_config_dir: Option<PathBuf>,
}

/// A touched file that an editor session holds with unsaved changes
/// (`REQ-0650`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsavedBuffer {
    /// The file, as the query was asked about it.
    pub path: PathBuf,
    /// A description of the session that holds the buffer, for the user.
    pub session: String,
}

/// Summary of a completed atomic write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteOutcome {
    /// Number of existing files replaced.
    pub replaced: usize,
    /// Number of new files created.
    pub created: usize,
    /// Number of files moved.
    pub moved: usize,
    /// Number of files deleted.
    pub deleted: usize,
}

/// Summary of [`restore`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestoreOutcome {
    /// Paths restored to their pre-run state.
    pub restored: Vec<PathBuf>,
    /// Paths skipped due to post-stop edits, recreated move sources, or
    /// missing files. When non-empty, the run directory is preserved until the
    /// caller runs [`discard`].
    pub skipped: Vec<PathBuf>,
}

/// Why an atomic write, restore, or discard was refused or failed.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// An unfinished transaction run exists under `.vlie/transactions/`.
    #[error(
        "unfinished transaction run(s) under {TRANSACTIONS_DIR}/ ({}); \
         run restore or discard before writing",
        format_runs(.runs)
    )]
    UnfinishedRun {
        /// Run directory names found under `.vlie/transactions/`.
        runs: Vec<String>,
    },
    /// A touched path is a symbolic link.
    #[error("{} is a symbolic link pointing to {}", .path.display(), .target.display())]
    Symlink {
        /// The symbolic link path.
        path: PathBuf,
        /// The link's target.
        target: PathBuf,
    },
    /// A file's on-disk content does not hash to the text the edits were
    /// computed on (`REQ-0649`).
    #[error(
        "{} changed on disk since the edits were computed (expected {expected}, found {actual})",
        .path.display()
    )]
    HashMismatch {
        /// The changed file path.
        path: PathBuf,
        /// Hash expected by the caller.
        expected: ContentHash,
        /// Hash currently on disk.
        actual: ContentHash,
    },
    /// One or more touched files have uncommitted changes (`REQ-0656`).
    #[error(
        "refusing to write dirty file(s) ({}); commit or pass allow_dirty",
        format_paths(.paths)
    )]
    DirtyFiles {
        /// Dirty paths that blocked the write.
        paths: Vec<PathBuf>,
    },
    /// The workspace is not under version control, so every file counts as
    /// uncommitted (`REQ-0656`).
    #[error(
        "workspace {} is not under version control, so every file counts as uncommitted; \
         pass allow_dirty to write anyway",
        .workspace_root.display()
    )]
    NotVersionControlled {
        /// The workspace root checked.
        workspace_root: PathBuf,
    },
    /// The workspace is not trusted, so `git status` was not run.
    #[error(
        "workspace {} is not trusted, so git status was not run; \
         trust the workspace or pass allow_dirty",
        .workspace_root.display()
    )]
    UntrustedWorkspace {
        /// The untrusted workspace root.
        workspace_root: PathBuf,
    },
    /// Editor sessions hold unsaved changes to touched files (`REQ-0650`).
    #[error(
        "refusing to write over unsaved editor changes: {}; save or close the file in the editor",
        format_buffers(.buffers)
    )]
    UnsavedBuffers {
        /// Each touched file with unsaved changes, and the session holding it.
        buffers: Vec<UnsavedBuffer>,
    },
    /// The open-buffer query failed, so unsaved changes can't be ruled out.
    #[error("cannot check for unsaved editor changes")]
    UnsavedQuery {
        /// Why the query failed.
        #[source]
        source: io::Error,
    },
    /// A create target, move destination, or sibling temporary already exists
    /// on disk (`REQ-0677`).
    #[error("cannot write {}: target already exists", .path.display())]
    TargetExists {
        /// The colliding target path.
        path: PathBuf,
    },
    /// Two operations in the batch conflict with each other.
    #[error("invalid write batch for {}: {reason}", .path.display())]
    InvalidBatch {
        /// The conflicting path.
        path: PathBuf,
        /// Why the batch is inconsistent.
        reason: &'static str,
    },
    /// A requested run ID does not exist under `.vlie/transactions/`.
    #[error("transaction run {run_id} not found under {TRANSACTIONS_DIR}/")]
    RunNotFound {
        /// The missing run ID.
        run_id: String,
    },
    /// A write failed and all source changes were restored.
    #[error("write rolled back: {source}")]
    RolledBack {
        /// The failure that caused the rollback.
        #[source]
        source: Box<WriteError>,
    },
    /// Rollback or restore failed partway through and left copies intact.
    #[error(
        "restore incomplete: {} still holds the new text; run vlie fix --restore {run_id}",
        .path.display()
    )]
    RestoreIncomplete {
        /// Path that could not be restored or cleaned up.
        path: PathBuf,
        /// Run ID whose backup copies were kept under `.vlie/transactions/`.
        run_id: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// All edits were committed to disk, but removing `.vlie/transactions/<run>/`
    /// failed; the run directory remains until discarded.
    #[error(
        "edits committed, but failed to remove {}; run vlie fix --discard {run_id}: {source}",
        .path.display()
    )]
    CleanupFailed {
        /// Run directory that could not be removed.
        path: PathBuf,
        /// Run ID to pass to `discard`.
        run_id: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// An I/O error during pre-flight checks, writing, or recovery.
    #[error("I/O error for {}: {source}", .path.display())]
    Io {
        /// Path associated with the failure.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
}

fn format_runs(runs: &[String]) -> String {
    runs.join(", ")
}

fn format_buffers(buffers: &[UnsavedBuffer]) -> String {
    let mut out = String::new();
    for (i, buffer) in buffers.iter().enumerate() {
        let separator = if i > 0 { "; " } else { "" };
        let _ = fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "{separator}{} is modified in {}",
                buffer.path.display(),
                buffer.session
            ),
        );
    }
    out
}

fn format_paths(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for (i, path) in paths.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let _ = fmt::Write::write_fmt(&mut out, format_args!("{}", path.display()));
    }
    out
}

/// Check the disk part of a prospective transaction without modifying source
/// files. The eventual writer repeats these checks under its exclusive lock.
/// # Errors
/// Returns the filesystem and Git preflight refusals of [`write_batch`].
/// The caller checks unsaved buffers using its own editor coordination.
pub fn preflight_batch(
    workspace_root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
) -> Result<(), WriteError> {
    if batch.is_empty() {
        return Ok(());
    }
    let _lock = acquire_lock(workspace_root, &mut NativeTransactionStorage).map_err(|source| {
        WriteError::Io {
            path: transactions_root(workspace_root),
            source,
        }
    })?;
    check_unfinished_runs(workspace_root)?;
    preflight_checks(workspace_root, batch, options).map(drop)
}

/// Apply `batch` to disk atomically under `workspace_root`.
///
/// Serializes against concurrent writers, restores, and discards using an
/// exclusive lock under `.vlie/transactions/.lock`. Before writing anything,
/// refuses the whole batch if an unfinished run exists, any touched path is a
/// symbolic link, any create target or move destination already exists
/// (`REQ-0677`), any existing touched file's on-disk hash differs from its
/// `expected_hash` (`REQ-0649`), or any touched file has uncommitted changes
/// when `options.allow_dirty` is false (`REQ-0656`), or `unsaved_buffers`
/// reports a touched file (`REQ-0650`). That query runs once, after every
/// other check, with the path of each replaced, created, deleted and moved
/// file and each move destination. An error from it refuses the batch.
///
/// # Errors
///
/// Returns [`WriteError`] on any pre-flight refusal, write failure, incomplete
/// rollback, or post-commit cleanup failure.
pub fn write_batch(
    workspace_root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
    unsaved_buffers: impl FnOnce(&[PathBuf]) -> io::Result<Vec<UnsavedBuffer>>,
) -> Result<WriteOutcome, WriteError> {
    commit_batch(workspace_root, batch, options, unsaved_buffers)?.finish()
}

/// List unfinished transaction run IDs under
/// `<workspace_root>/.vlie/transactions/`.
///
/// # Errors
///
/// Returns [`WriteError::Io`] if `.vlie/transactions/` cannot be read.
pub fn list_unfinished_runs(workspace_root: &Path) -> Result<Vec<String>, WriteError> {
    list_runs(workspace_root).map_err(|source| WriteError::Io {
        path: transactions_root(workspace_root),
        source,
    })
}

/// Restore an interrupted run from `.vlie/transactions/<run_id>/`.
///
/// Serializes against concurrent writers and discards. Restores only files
/// whose current on-disk state matches what the run wrote, sparing post-stop
/// edits, recreated move sources, and missing files (listing them in
/// [`RestoreOutcome::skipped`]). Removes the run directory when no conflicts
/// remain; preserves it until [`discard`] when `skipped` is non-empty.
///
/// # Errors
///
/// Returns [`WriteError::RunNotFound`] if `run_id` does not exist,
/// [`WriteError::RestoreIncomplete`] if restoring a file fails (keeping the
/// backup copies intact), or [`WriteError::Io`] if the manifest cannot be read.
pub fn restore(workspace_root: &Path, run_id: &str) -> Result<RestoreOutcome, WriteError> {
    restore_with_storage(workspace_root, run_id, &mut NativeTransactionStorage)
}

/// Restore an interrupted run with the supplied durable storage adapter.
///
/// # Errors
/// Returns the same validation, I/O, and recovery errors as [`restore`].
pub fn restore_with_storage(
    workspace_root: &Path,
    run_id: &str,
    storage: &mut impl TransactionStorage,
) -> Result<RestoreOutcome, WriteError> {
    validate_run_id(run_id).map_err(|source| WriteError::Io {
        path: run_dir(workspace_root, run_id),
        source,
    })?;
    let _lock = acquire_lock(workspace_root, storage).map_err(|source| WriteError::Io {
        path: transactions_root(workspace_root),
        source,
    })?;
    restore_unlocked(workspace_root, run_id, storage)
}

/// Delete the backup copies and manifest for `run_id` under
/// `.vlie/transactions/<run_id>/`.
///
/// # Errors
///
/// Returns [`WriteError::RunNotFound`] if `run_id` does not exist, or
/// [`WriteError::Io`] if removing the run directory fails.
pub fn discard(workspace_root: &Path, run_id: &str) -> Result<(), WriteError> {
    discard_with_storage(workspace_root, run_id, &mut NativeTransactionStorage)
}

/// Discard a run using the supplied durable storage adapter.
///
/// # Errors
/// Returns the same validation and I/O errors as [`discard`].
pub fn discard_with_storage(
    workspace_root: &Path,
    run_id: &str,
    storage: &mut impl TransactionStorage,
) -> Result<(), WriteError> {
    validate_run_id(run_id).map_err(|source| WriteError::Io {
        path: run_dir(workspace_root, run_id),
        source,
    })?;
    let _lock = acquire_lock(workspace_root, storage).map_err(|source| WriteError::Io {
        path: transactions_root(workspace_root),
        source,
    })?;
    discard_unlocked(workspace_root, run_id, storage)
}

/// A durable commit whose journal still needs cleanup. The workspace lock
/// remains held until this value is finished or dropped, so recovery cannot
/// race with cleanup. Dropping it leaves the committed journal available.
#[must_use = "finish the committed transaction or explicitly retain its journal"]
pub struct CommittedWrite {
    outcome: WriteOutcome,
    journal: Option<CommittedJournal>,
}

struct CommittedJournal {
    _lock: WorkspaceLock,
    dir: PathBuf,
    run_id: String,
}

impl CommittedWrite {
    /// Remove the committed journal and return the write outcome.
    ///
    /// # Errors
    /// Returns [`WriteError::CleanupFailed`] if the journal cannot be removed.
    pub fn finish(self) -> Result<WriteOutcome, WriteError> {
        self.finish_with_storage(&mut NativeTransactionStorage)
    }

    /// Retain the committed journal after an interruption at the cleanup
    /// boundary. A batch that was empty has no recovery journal.
    ///
    /// # Errors
    /// Returns [`WriteError::CleanupFailed`] for an interrupted committed run.
    pub fn interrupt_cleanup(self, source: io::Error) -> Result<WriteOutcome, WriteError> {
        if let Some(journal) = self.journal {
            return Err(WriteError::CleanupFailed {
                path: journal.dir,
                run_id: journal.run_id,
                source,
            });
        }
        Ok(self.outcome)
    }

    fn finish_with_storage(
        self,
        storage: &mut impl TransactionStorage,
    ) -> Result<WriteOutcome, WriteError> {
        if let Some(journal) = &self.journal
            && let Err(source) = storage.remove_directory_tree(&journal.dir)
        {
            return self.interrupt_cleanup(source);
        }
        Ok(self.outcome)
    }
}

/// Apply a batch durably, holding its journal and lock through the commit
/// boundary so the caller can finish or retain the journal.
///
/// # Errors
/// Returns the same refusal, execution, and rollback errors as [`write_batch`].
pub fn commit_batch(
    workspace_root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
    unsaved_buffers: impl FnOnce(&[PathBuf]) -> io::Result<Vec<UnsavedBuffer>>,
) -> Result<CommittedWrite, WriteError> {
    commit_batch_with_storage(
        workspace_root,
        batch,
        options,
        unsaved_buffers,
        &mut NativeTransactionStorage,
    )
}

/// Apply the same atomic transaction with a supplied durable I/O adapter.
/// # Errors
/// Returns the preflight, execution, rollback, or cleanup failures of `write_batch`.
pub fn write_batch_with_storage<H: TransactionStorage>(
    workspace_root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
    unsaved_buffers: impl FnOnce(&[PathBuf]) -> io::Result<Vec<UnsavedBuffer>>,
    storage: &mut H,
) -> Result<WriteOutcome, WriteError> {
    commit_batch_with_storage(workspace_root, batch, options, unsaved_buffers, storage)?
        .finish_with_storage(storage)
}

fn commit_batch_with_storage<H: TransactionStorage>(
    workspace_root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
    unsaved_buffers: impl FnOnce(&[PathBuf]) -> io::Result<Vec<UnsavedBuffer>>,
    storage: &mut H,
) -> Result<CommittedWrite, WriteError> {
    if batch.is_empty() {
        return Ok(CommittedWrite {
            outcome: WriteOutcome::default(),
            journal: None,
        });
    }

    let lock = acquire_lock(workspace_root, storage).map_err(|source| WriteError::Io {
        path: transactions_root(workspace_root),
        source,
    })?;

    // Pre-flight refusals: check everything before mutating the filesystem.
    check_unfinished_runs(workspace_root)?;
    let prepared = preflight_checks(workspace_root, batch, options)?;
    check_unsaved_buffers(batch, unsaved_buffers)?;

    // Step 1: durably back up touched files and flush manifest + backup tree.
    let run_id = generate_run_id();
    let dir = init_run_dir_with_storage(workspace_root, &run_id, storage).map_err(|error| {
        let path = run_dir(workspace_root, &run_id);
        if error.journal_retained {
            WriteError::RestoreIncomplete {
                path,
                run_id: run_id.clone(),
                source: error.source,
            }
        } else {
            WriteError::Io {
                path,
                source: error.source,
            }
        }
    })?;

    let manifest = match stage_backups_and_manifest(
        workspace_root,
        &dir,
        &run_id,
        batch,
        &prepared,
        storage,
    ) {
        Ok(manifest) => manifest,
        Err(err) => {
            if let Err(source) = storage.remove_directory_tree(&dir)
                && source.kind() != io::ErrorKind::NotFound
            {
                return Err(WriteError::RestoreIncomplete {
                    path: dir,
                    run_id,
                    source,
                });
            }
            return Err(err);
        }
    };

    // Steps 2 & 3: write sibling temporaries, rename, create, move, delete, flush.
    let mut state = ApplyState::default();
    if let Err(err) = execute_write(batch, &prepared, &mut state, storage) {
        rollback(&dir, &run_id, &manifest, &state, storage)?;
        // Full rollback succeeded; remove the run directory so future writes
        // are not blocked. If cleanup fails, report RestoreIncomplete so the
        // leftover directory is not silently ignored.
        if let Err(source) = storage.remove_directory_tree(&dir) {
            return Err(WriteError::RestoreIncomplete {
                path: dir,
                run_id,
                source,
            });
        }
        return Err(WriteError::RolledBack {
            source: Box::new(err),
        });
    }

    // Step 4 is owned by CommittedWrite. Edits are durable at this boundary.
    Ok(CommittedWrite {
        outcome: WriteOutcome {
            replaced: batch.replacements.len(),
            created: batch.creates.len(),
            moved: batch.moves.len(),
            deleted: batch.deletes.len(),
        },
        journal: Some(CommittedJournal {
            _lock: lock,
            dir,
            run_id,
        }),
    })
}
