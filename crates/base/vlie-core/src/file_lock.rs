// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, TryLockError};
use std::io;

/// Owns an OS file lock and explicitly releases it on drop. Closing the
/// descriptor alone can leave a Unix flock held by a child awaiting exec.
#[must_use]
pub struct OwnedFileLock(File);

impl OwnedFileLock {
    /// Take ownership of a file whose lock the caller has already acquired.
    pub fn from_locked(file: File) -> Self {
        Self(file)
    }

    /// Acquire an exclusive lock on the file.
    ///
    /// # Errors
    /// Returns the operating system's lock error.
    pub fn lock(file: File) -> io::Result<Self> {
        file.lock()?;
        Ok(Self(file))
    }

    /// Acquire a shared lock on the file.
    ///
    /// # Errors
    /// Returns the operating system's lock error.
    pub fn lock_shared(file: File) -> io::Result<Self> {
        file.lock_shared()?;
        Ok(Self(file))
    }

    /// Attempt to acquire an exclusive lock without waiting.
    ///
    /// # Errors
    /// Returns contention or the operating system's lock error.
    pub fn try_lock(file: File) -> Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }

    /// Attempt to acquire a shared lock without waiting.
    ///
    /// # Errors
    /// Returns contention or the operating system's lock error.
    pub fn try_lock_shared(file: File) -> Result<Self, TryLockError> {
        file.try_lock_shared()?;
        Ok(Self(file))
    }

    /// Borrow the locked file without transferring ownership of the lock.
    pub fn file(&self) -> &File {
        &self.0
    }
}

impl Drop for OwnedFileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
