// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted model publication, including failure before atomic replacement.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use vlie_project_model::discovery::PathIdentitySource;
use vlie_project_model::model_file::{ModelFileStore, ModelWriteError};
use vlie_project_model::path_map::SessionPaths;

use crate::MemoryWorkspaceSource;

pub struct MemoryModelFileStore {
    pub paths: MemoryWorkspaceSource,
    pub session: Option<SessionPaths>,
    pub session_error: Cell<Option<io::ErrorKind>>,
    pub read_error: Cell<Option<io::ErrorKind>>,
    pub write_error: Cell<Option<io::ErrorKind>>,
    pub remove_error: Cell<Option<io::ErrorKind>>,
    files: RefCell<BTreeMap<PathBuf, Vec<u8>>>,
}

impl MemoryModelFileStore {
    pub fn new(paths: MemoryWorkspaceSource) -> Self {
        Self {
            paths,
            session: None,
            session_error: Cell::new(None),
            read_error: Cell::new(None),
            write_error: Cell::new(None),
            remove_error: Cell::new(None),
            files: RefCell::new(BTreeMap::new()),
        }
    }

    pub fn insert(&self, path: impl Into<PathBuf>, bytes: impl AsRef<[u8]>) {
        self.files
            .borrow_mut()
            .insert(path.into(), bytes.as_ref().to_vec());
    }

    pub fn contents(&self, path: &Path) -> Option<Vec<u8>> {
        self.files.borrow().get(path).cloned()
    }
}

impl ModelFileStore for MemoryModelFileStore {
    fn identity(&self) -> &dyn PathIdentitySource {
        &self.paths
    }
    fn session(&self) -> io::Result<Option<&SessionPaths>> {
        if let Some(kind) = self.session_error.get() {
            return Err(kind.into());
        }
        Ok(self.session.as_ref())
    }
    fn read(&self, path: &Path) -> io::Result<String> {
        if let Some(kind) = self.read_error.get() {
            return Err(kind.into());
        }
        let bytes = self
            .contents(path)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
    fn write_atomic(
        &self,
        path: &Path,
        write: &mut dyn FnMut(&mut dyn Write) -> Result<(), ModelWriteError>,
    ) -> Result<(), ModelWriteError> {
        let mut bytes = Vec::new();
        write(&mut bytes)?;
        if let Some(kind) = self.write_error.get() {
            return Err(io::Error::from(kind).into());
        }
        self.insert(path, bytes);
        Ok(())
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        if let Some(kind) = self.remove_error.get() {
            return Err(kind.into());
        }
        self.files
            .borrow_mut()
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}
