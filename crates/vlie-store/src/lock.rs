// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The write lock the writers of every process share (REQ-8634, REQ-8635).

use std::io::Write as _;
use std::time::Duration;

use parking_lot::MutexGuard;

/// How long a write waits for the write lock a peer holds before the store
/// runs read-only (REQ-8634).
pub(crate) const WRITE_LOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// How often a write that waits for the write lock tries it again.
pub(crate) const WRITE_LOCK_POLL: Duration = Duration::from_millis(5);

/// The file whose lock serializes the writers of every process sharing one
/// store, and which names the process that holds it.
pub(crate) const WRITE_LOCK_FILE: &str = "writer.lock";

/// The write lock, held by one writer of one process at a time.
pub(crate) struct WriterLock<'a> {
    pub(crate) file: MutexGuard<'a, std::fs::File>,
}

impl WriterLock<'_> {
    /// Write this process's id into the lock file, for a peer that waits.
    /// A failure leaves the lock held and the file naming no one.
    pub(crate) fn record_holder(&self) {
        let mut file: &std::fs::File = &self.file;
        let recorded = self
            .file
            .set_len(0)
            .and_then(|()| std::io::Seek::rewind(&mut file))
            .and_then(|()| write!(file, "{}", std::process::id()));
        if let Err(error) = recorded {
            tracing::debug!(%error, "could not record the write lock's holder");
        }
    }
}

impl Drop for WriterLock<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.file.unlock() {
            tracing::warn!(%error, "could not release the store's write lock");
        }
    }
}
