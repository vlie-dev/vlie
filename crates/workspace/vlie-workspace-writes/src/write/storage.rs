// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Durable transaction mutation operations.

use std::fs::{File, Permissions};
use std::io;
use std::path::Path;

use vlie_runtime::filesystem;

use super::fs_ops::{atomic_move_new, atomic_rename, flush_dir, write_and_sync};

/// The durable filesystem operations of a transaction. Implementations must
/// preserve exclusive creation, permissions and workspace grants.
pub trait TransactionStorage {
    /// Open an exclusively owned new file at `path`.
    ///
    /// # Errors
    /// Returns an I/O failure, including `AlreadyExists` for an occupied path.
    fn create_new(&mut self, path: &Path) -> io::Result<File> {
        filesystem::create_new(path)
    }

    /// Write and sync an already-opened file, applying permissions when supplied.
    ///
    /// # Errors
    /// Returns an I/O failure of this operation.
    fn write_file(
        &mut self,
        _path: &Path,
        file: &mut File,
        bytes: &[u8],
        permissions: Option<&Permissions>,
    ) -> io::Result<()> {
        if let Some(permissions) = permissions {
            file.set_permissions(permissions.clone())?;
        }
        write_and_sync(file, bytes)
    }

    /// Atomically rename a file, replacing its destination if present.
    ///
    /// # Errors
    /// Returns an I/O failure of this operation.
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        atomic_rename(from, to)
    }

    /// Atomically rename a file into an unoccupied destination.
    ///
    /// # Errors
    /// Returns an I/O failure, including `AlreadyExists` for an occupied destination.
    fn rename_no_replace(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        atomic_move_new(from, to)
    }

    /// Remove a file.
    ///
    /// # Errors
    /// Returns an I/O failure of this operation.
    fn remove_file(&mut self, path: &Path) -> io::Result<()> {
        filesystem::remove_file(path)
    }

    /// Create a directory.
    ///
    /// # Errors
    /// Returns an I/O failure of this operation.
    fn create_directory(&mut self, path: &Path) -> io::Result<()> {
        filesystem::create_directory(path)
    }

    /// Ensure a directory and its ancestors exist.
    ///
    /// # Errors
    /// Returns an I/O failure of this operation.
    fn create_directories(&mut self, path: &Path) -> io::Result<()> {
        filesystem::create_directories(path)
    }

    /// Remove an empty directory.
    ///
    /// # Errors
    /// Returns an I/O failure of this operation.
    fn remove_directory(&mut self, path: &Path) -> io::Result<()> {
        filesystem::remove_directory(path)
    }

    /// Remove a directory and its contents.
    ///
    /// # Errors
    /// Returns an I/O failure of this operation.
    fn remove_directory_tree(&mut self, path: &Path) -> io::Result<()> {
        filesystem::remove_directory_tree(path)
    }

    /// Make changed directory entries durable.
    ///
    /// # Errors
    /// Returns an I/O failure of this operation.
    fn flush_directory(&mut self, path: &Path) -> io::Result<()> {
        flush_dir(path)
    }
}

/// Workspace-authorized native transaction I/O.
pub struct NativeTransactionStorage;
impl TransactionStorage for NativeTransactionStorage {}
