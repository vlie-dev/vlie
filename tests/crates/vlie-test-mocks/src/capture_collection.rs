// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capture collection observations and publication effects without disk I/O.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};

use vlie_sync_core::capture::{
    CAPTURED_VERSION, CaptureKit, CapturedModel, collect::CaptureCollectionSource,
};
use vlie_sync_inputs::hashes::BuildDiscoverySource;

use crate::MemoryWorkspaceSource;

/// Capture and source files backed by the common in-memory workspace, with
/// recorded reads, removals, capture cleanup and published capture records.
pub struct MemoryCaptureCollection {
    pub files: RefCell<MemoryWorkspaceSource>,
    pub reads: RefCell<Vec<PathBuf>>,
    pub removed: RefCell<BTreeSet<PathBuf>>,
    pub discarded: RefCell<BTreeSet<PathBuf>>,
    pub records: RefCell<BTreeMap<PathBuf, CapturedModel>>,
    pub listing_errors: RefCell<BTreeMap<PathBuf, io::ErrorKind>>,
    pub write_errors: RefCell<BTreeMap<PathBuf, io::ErrorKind>>,
}

impl MemoryCaptureCollection {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            files: RefCell::new(MemoryWorkspaceSource::new(root)),
            reads: RefCell::new(Vec::new()),
            removed: RefCell::new(BTreeSet::new()),
            discarded: RefCell::new(BTreeSet::new()),
            records: RefCell::new(BTreeMap::new()),
            listing_errors: RefCell::new(BTreeMap::new()),
            write_errors: RefCell::new(BTreeMap::new()),
        }
    }

    fn was_removed(&self, path: &Path) -> bool {
        self.removed.borrow().contains(path)
            || self
                .discarded
                .borrow()
                .iter()
                .any(|dir| path.starts_with(dir))
    }
}

impl CaptureCollectionSource for MemoryCaptureCollection {
    fn entries(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        if let Some(error) = self.listing_errors.borrow_mut().remove(directory) {
            return Err(error.into());
        }
        if self.was_removed(directory) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let files = self.files.borrow();
        files.entry_no_follow(directory)?;
        if !files.is_directory(directory) {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(files
            .entries(directory)
            .into_iter()
            .filter(|path| !self.was_removed(path))
            .collect())
    }

    fn open_regular(&self, path: &Path) -> io::Result<Box<dyn Read>> {
        self.reads.borrow_mut().push(path.to_path_buf());
        if self.was_removed(path) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let files = self.files.borrow();
        files.entry_no_follow(path)?;
        if !files.is_regular_file_no_follow(path) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let bytes = BuildDiscoverySource::read_bytes(&*files, path)
            .ok_or_else(|| io::Error::from(io::ErrorKind::PermissionDenied))?;
        Ok(Box::new(Cursor::new(bytes)))
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        if self.was_removed(path) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let canonical = self.files.borrow().canonicalize(path)?;
        if self.was_removed(&canonical) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(canonical)
    }

    fn is_regular(&self, path: &Path) -> bool {
        !self.was_removed(path) && self.files.borrow().is_regular_file_no_follow(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        if self.was_removed(path) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let files = self.files.borrow();
        files.entry_no_follow(path)?;
        if files.is_directory_no_follow(path) {
            return Err(io::ErrorKind::IsADirectory.into());
        }
        self.removed.borrow_mut().insert(path.to_path_buf());
        Ok(())
    }

    fn discard_capture(&self, kit: &CaptureKit) {
        self.discarded.borrow_mut().insert(kit.dir.clone());
    }

    fn load_record(&self, root: &Path) -> Option<CapturedModel> {
        self.records
            .borrow()
            .get(root)
            .filter(|record| record.version == CAPTURED_VERSION)
            .cloned()
    }

    fn write_record(&self, root: &Path, model: &CapturedModel) -> io::Result<()> {
        if let Some(error) = self.write_errors.borrow_mut().remove(root) {
            return Err(error.into());
        }
        self.records
            .borrow_mut()
            .insert(root.to_path_buf(), model.clone());
        Ok(())
    }
}
