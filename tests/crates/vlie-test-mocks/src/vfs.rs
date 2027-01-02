// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory observations of VFS disk staging.

use std::cell::RefCell;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_vfs::{
    DiskRead, DiskReader, FileLanguage,
    validate::{DiskStageSource, Walk},
};

/// The disk staging port backed by explicit directory and file observations.
/// A listed file may fail its subsequent read to model changes during a walk.
pub struct MemoryDiskStageSource {
    reader: DiskReader,
    directories: FxHashSet<PathBuf>,
    files: FxHashMap<PathBuf, Result<Vec<u8>, ErrorKind>>,
    unread: FxHashMap<PathBuf, Vec<PathBuf>>,
    reads: RefCell<FxHashMap<PathBuf, usize>>,
    walks: RefCell<FxHashMap<PathBuf, usize>>,
    directory_queries: RefCell<FxHashMap<PathBuf, usize>>,
}

impl MemoryDiskStageSource {
    /// A source with no observations, using the supplied admission policy.
    pub fn new(reader: DiskReader) -> Self {
        Self {
            reader,
            directories: FxHashSet::default(),
            files: FxHashMap::default(),
            unread: FxHashMap::default(),
            reads: RefCell::default(),
            walks: RefCell::default(),
            directory_queries: RefCell::default(),
        }
    }

    /// Records a directory, including its ancestors.
    pub fn directory(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        self.directories
            .extend(path.ancestors().map(Path::to_path_buf));
    }

    /// Records a regular file with bytes or an I/O failure during its read.
    pub fn file(&mut self, path: impl Into<PathBuf>, data: Result<Vec<u8>, ErrorKind>) {
        let path = path.into();
        if let Some(parent) = path.parent() {
            self.directory(parent);
        }
        self.files.insert(path, data);
    }

    /// Records an incomplete directory walk and the unread path it reports.
    pub fn unread_walk(&mut self, directory: impl Into<PathBuf>, unread: impl Into<PathBuf>) {
        let directory = directory.into();
        self.directory(directory.clone());
        self.unread
            .entry(directory)
            .or_default()
            .push(unread.into());
    }

    /// Number of source reads requested for a canonical path.
    pub fn read_count(&self, path: &Path) -> usize {
        self.reads.borrow().get(path).copied().unwrap_or(0)
    }

    /// Number of directory-type observations requested for a canonical path.
    pub fn directory_queries(&self, path: &Path) -> usize {
        self.directory_queries
            .borrow()
            .get(path)
            .copied()
            .unwrap_or(0)
    }

    /// Number of directory observations requested for a canonical path.
    pub fn walk_count(&self, path: &Path) -> usize {
        self.walks.borrow().get(path).copied().unwrap_or(0)
    }
}

impl DiskStageSource for MemoryDiskStageSource {
    fn is_directory(&self, path: &Path) -> bool {
        *self
            .directory_queries
            .borrow_mut()
            .entry(path.to_path_buf())
            .or_default() += 1;
        self.directories.contains(path)
    }

    fn walk_sources(&self, path: &Path) -> Walk {
        *self
            .walks
            .borrow_mut()
            .entry(path.to_path_buf())
            .or_default() += 1;
        if self.reader.prunes(path) {
            return Walk {
                files: Vec::new(),
                complete: true,
                unread: Vec::new(),
            };
        }
        let unread = self.unread.get(path).cloned().unwrap_or_default();
        let mut files: Vec<_> = self
            .files
            .keys()
            .filter(|file| file.starts_with(path))
            .filter(|file| FileLanguage::from_path(file) != FileLanguage::Unknown)
            .filter(|file| self.reader.admits_file_path(file))
            .filter(|file| !unread.iter().any(|dir| file.starts_with(dir)))
            .cloned()
            .collect();
        files.sort();
        Walk {
            files,
            complete: unread.is_empty(),
            unread,
        }
    }

    fn read_source(&self, path: &Path) -> io::Result<DiskRead> {
        *self
            .reads
            .borrow_mut()
            .entry(path.to_path_buf())
            .or_default() += 1;
        match self.files.get(path) {
            Some(Ok(bytes)) => Ok(self.reader.decode_bytes(path, bytes)),
            Some(Err(kind)) => Err((*kind).into()),
            None if self.directories.contains(path) => Err(ErrorKind::InvalidInput.into()),
            None => Err(ErrorKind::NotFound.into()),
        }
    }
}

use notify::RecursiveMode;
use parking_lot::Mutex;
use std::sync::Arc;
use vlie_vfs::watcher::{NotifyWatchFactory, WatchBackend, WatchFactory, WatchHandler};

#[derive(Default)]
struct WatchState {
    handler: Option<WatchHandler>,
    native_errors: FxHashMap<PathBuf, notify::Error>,
    polling_errors: FxHashMap<PathBuf, notify::Error>,
    registrations: FxHashMap<PathBuf, RecursiveMode>,
    starts: Vec<bool>,
}

/// Shared watch backend fixture that records registrations and forwards
/// supplied backend notifications. Failure observations are keyed by path.
#[derive(Clone, Default)]
pub struct MemoryWatchFactory {
    state: Arc<Mutex<WatchState>>,
    real_polling: bool,
}

impl MemoryWatchFactory {
    /// A factory whose native startup fails and whose polling adapter is
    /// the real notify backend. This exercises the actual adapter contract.
    pub fn real_polling() -> Self {
        Self {
            real_polling: true,
            ..Self::default()
        }
    }

    /// Dispatch an event through the active backend callback.
    pub fn emit(&self, event: notify::Result<notify::Event>) {
        let handler = self
            .state
            .lock()
            .handler
            .clone()
            .expect("watcher has started");
        handler(event);
    }

    /// Make a registration return one given backend error.
    pub fn fail_watch(&self, path: impl Into<PathBuf>, polling: bool, error: notify::Error) {
        let mut state = self.state.lock();
        if polling {
            state.polling_errors.insert(path.into(), error);
        } else {
            state.native_errors.insert(path.into(), error);
        }
    }

    /// Current backend registration for a path.
    pub fn registration(&self, path: &Path) -> Option<RecursiveMode> {
        self.state.lock().registrations.get(path).copied()
    }

    /// Simulates removal of a backend registration when its path vanishes.
    pub fn forget_registration(&self, path: &Path) {
        self.state.lock().registrations.remove(path);
    }

    /// The backend modes the factory was asked to start.
    pub fn starts(&self) -> Vec<bool> {
        self.state.lock().starts.clone()
    }
}

impl WatchFactory for MemoryWatchFactory {
    fn start(
        &self,
        handler: &WatchHandler,
        polling: bool,
    ) -> notify::Result<Box<dyn WatchBackend>> {
        let mut state = self.state.lock();
        state.starts.push(polling);
        state.handler = Some(handler.clone());
        state.registrations.clear();
        drop(state);
        if self.real_polling {
            if polling {
                return NotifyWatchFactory.start(handler, true);
            }
            return Err(notify::Error::generic("native watcher unavailable"));
        }
        Ok(Box::new(MemoryWatchBackend {
            state: self.state.clone(),
            polling,
        }))
    }
}

struct MemoryWatchBackend {
    state: Arc<Mutex<WatchState>>,
    polling: bool,
}

impl WatchBackend for MemoryWatchBackend {
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        let mut state = self.state.lock();
        let error = if self.polling {
            state.polling_errors.remove(path)
        } else {
            state.native_errors.remove(path)
        };
        if let Some(error) = error {
            return Err(error);
        }
        state.registrations.insert(path.to_path_buf(), mode);
        Ok(())
    }

    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        self.state
            .lock()
            .registrations
            .remove(path)
            .map_or_else(|| Err(notify::Error::path_not_found()), |_| Ok(()))
    }
}
