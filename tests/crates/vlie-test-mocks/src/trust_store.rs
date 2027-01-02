// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted trust storage and exclusive update leases.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use vlie_project_model::discovery::PathIdentitySource;
use vlie_project_model::trust::{TrustError, TrustStore};

use crate::MemoryWorkspaceSource;

/// Trust storage independent of the disk, clock and process permissions.
pub struct MemoryTrustStore {
    pub paths: MemoryWorkspaceSource,
    pub denied: Cell<bool>,
    pub read_error: Cell<Option<io::ErrorKind>>,
    pub write_error: Cell<Option<io::ErrorKind>>,
    pub lock_error: Cell<Option<io::ErrorKind>>,
    pub timestamp: RefCell<String>,
    files: RefCell<BTreeMap<PathBuf, String>>,
    locked: Rc<Cell<bool>>,
}

/// Simulated exclusive lease.
pub struct MemoryTrustLease(Rc<Cell<bool>>);

impl Drop for MemoryTrustLease {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl MemoryTrustStore {
    pub fn new(paths: MemoryWorkspaceSource) -> Self {
        Self {
            paths,
            denied: Cell::new(false),
            read_error: Cell::new(None),
            write_error: Cell::new(None),
            lock_error: Cell::new(None),
            timestamp: RefCell::new("2027-01-02T00:00:00Z".into()),
            files: RefCell::new(BTreeMap::new()),
            locked: Rc::new(Cell::new(false)),
        }
    }

    pub fn insert(&self, path: impl Into<PathBuf>, text: impl Into<String>) {
        self.files.borrow_mut().insert(path.into(), text.into());
    }

    pub fn contents(&self, path: &Path) -> Option<String> {
        self.files.borrow().get(path).cloned()
    }
}

impl TrustStore for MemoryTrustStore {
    type Lock = MemoryTrustLease;

    fn identity(&self) -> &dyn PathIdentitySource {
        &self.paths
    }

    fn require_access(&self) -> Result<(), TrustError> {
        if self.denied.get() {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied).into());
        }
        Ok(())
    }

    fn lock(&self, _path: &Path) -> io::Result<Self::Lock> {
        if let Some(kind) = self.lock_error.get() {
            return Err(kind.into());
        }
        assert!(!self.locked.replace(true), "exclusive lease already held");
        Ok(MemoryTrustLease(Rc::clone(&self.locked)))
    }

    fn read(&self, path: &Path) -> io::Result<String> {
        if let Some(kind) = self.read_error.get() {
            return Err(kind.into());
        }
        self.contents(path)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        assert!(
            self.locked.get(),
            "trust publication requires an exclusive lease"
        );
        if let Some(kind) = self.write_error.get() {
            return Err(kind.into());
        }
        self.insert(path, text);
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        self.files.borrow().contains_key(path)
    }
    fn now(&self) -> String {
        self.timestamp.borrow().clone()
    }
}
