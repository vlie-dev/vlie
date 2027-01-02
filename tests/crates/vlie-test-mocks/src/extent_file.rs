// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vlie_store::ExtentFile;

/// In-memory backing-file extent for exercising publication decisions.
#[derive(Default)]
pub struct MemoryExtentFile {
    length: AtomicU64,
    refuse_resize: AtomicBool,
    refuse_metadata: AtomicBool,
}

impl MemoryExtentFile {
    /// A backing file of the given length.
    pub fn new(length: u64) -> Self {
        Self {
            length: AtomicU64::new(length),
            ..Self::default()
        }
    }

    /// Make subsequent length queries fail with permission denied.
    pub fn refuse_metadata(&self) {
        self.refuse_metadata.store(true, Ordering::Relaxed);
    }

    /// Make subsequent length changes fail with permission denied.
    pub fn refuse_resize(&self) {
        self.refuse_resize.store(true, Ordering::Relaxed);
    }
}

impl ExtentFile for MemoryExtentFile {
    fn length(&self) -> io::Result<u64> {
        if self.refuse_metadata.load(Ordering::Relaxed) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(self.length.load(Ordering::Relaxed))
    }

    fn set_length(&self, length: u64) -> io::Result<()> {
        if self.refuse_resize.load(Ordering::Relaxed) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        self.length.store(length, Ordering::Relaxed);
        Ok(())
    }
}
