// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory LSP build-observation, model-freshness, and saved-file reader
//! substitutes.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::ContentHash;
use vlie_lsp_build_state::observations::ObservationReader;
use vlie_lsp_build_state::staleness::{Folder, ModelCheck};
use vlie_lsp_editor_state::read_selection::SavedFileReader;
use vlie_sync_dispatch::{BuildInput, BuildInputs};
use vlie_vfs::{DiskRead, DiskReader};

/// In-memory [`ModelCheck`] substitute that evaluates scripted folder verdicts,
/// counts per-root checks, optionally injects panics, and holds checks until
/// the test releases them without touching the filesystem.
#[derive(Default)]
pub struct HeldModelCheck {
    verdicts: Mutex<FxHashMap<PathBuf, Folder>>,
    per_root: Mutex<FxHashMap<PathBuf, usize>>,
    gate: Mutex<Option<mpsc::Sender<mpsc::Sender<()>>>>,
    panic_next: AtomicBool,
    calls: AtomicUsize,
}

impl HeldModelCheck {
    /// Creates an unheld in-memory model-check substitute.
    pub fn new() -> Self {
        Self::default()
    }

    /// Scripts the [`Folder`] verdict returned when checking `root`.
    pub fn set_verdict(&self, root: impl Into<PathBuf>, folder: Folder) {
        self.verdicts.lock().insert(root.into(), folder);
    }

    /// Configures whether subsequent [`ModelCheck::check`] calls panic to test
    /// worker failure isolation.
    pub fn set_panic_next(&self, panic: bool) {
        self.panic_next.store(panic, Ordering::Release);
    }

    /// Holds every subsequent [`ModelCheck::check`] call, sending a release
    /// handle through the returned receiver.
    pub fn hold(&self) -> mpsc::Receiver<mpsc::Sender<()>> {
        let (entered, running) = mpsc::channel();
        *self.gate.lock() = Some(entered);
        running
    }

    /// Stops holding subsequent checks.
    pub fn clear_hold(&self) {
        *self.gate.lock() = None;
    }

    /// Number of [`ModelCheck::check`] calls executed so far.
    pub fn call_count(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }

    /// Number of [`ModelCheck::check`] calls executed for `root`.
    pub fn count_for(&self, root: &Path) -> usize {
        self.per_root.lock().get(root).copied().unwrap_or(0)
    }

    fn default_verdict(root: &Path) -> Folder {
        let model = root.join(".vlie/project.json");
        let inputs = BuildInputs::default()
            .with_build_tree(root.to_path_buf(), false)
            .with_file(model.clone());
        Folder::new(root.to_path_buf(), vec![model], Arc::new(inputs))
    }
}

impl ModelCheck for HeldModelCheck {
    fn check(&self, root: PathBuf) -> (PathBuf, Folder) {
        self.calls.fetch_add(1, Ordering::AcqRel);
        *self.per_root.lock().entry(root.clone()).or_insert(0) += 1;
        assert!(
            !self.panic_next.load(Ordering::Acquire),
            "scripted model-check panic"
        );
        let folder = self
            .verdicts
            .lock()
            .get(&root)
            .cloned()
            .unwrap_or_else(|| Self::default_verdict(&root));
        let gate = self.gate.lock().clone();
        if let Some(entered) = gate {
            let (release, released) = mpsc::channel();
            if entered.send(release).is_ok() {
                let _ = released.recv();
            }
        }
        (root, folder)
    }
}

/// In-memory [`SavedFileReader`] substitute that serves pre-seeded file bytes,
/// enforces [`DiskReader::max_file_size`] and [`DiskReader::encoding_for`],
/// counts reads per path, and injects scripted I/O failures without touching
/// the filesystem.
#[derive(Default)]
pub struct CountingSavedFileReader {
    files: Mutex<FxHashMap<PathBuf, Vec<u8>>>,
    reads: AtomicUsize,
    per_path: Mutex<FxHashMap<PathBuf, usize>>,
    failures: Mutex<FxHashMap<PathBuf, io::ErrorKind>>,
}

impl CountingSavedFileReader {
    /// Creates an empty in-memory counting reader.
    pub fn new() -> Self {
        Self::default()
    }

    /// Seeds saved UTF-8 `text` at `path`.
    pub fn set_saved(&self, path: impl Into<PathBuf>, text: impl AsRef<str>) {
        self.set_saved_bytes(path, text.as_ref().as_bytes().to_vec());
    }

    /// Seeds raw saved `bytes` at `path` (including non-UTF-8 sequences).
    pub fn set_saved_bytes(&self, path: impl Into<PathBuf>, bytes: impl Into<Vec<u8>>) {
        let path = path.into();
        self.failures.lock().remove(&path);
        self.files.lock().insert(path, bytes.into());
    }

    /// Marks `path` as absent from the saved file store.
    pub fn remove_saved(&self, path: &Path) {
        self.files.lock().remove(path);
    }

    /// Scripts an I/O failure for `path`.
    pub fn fail_path(&self, path: impl Into<PathBuf>, kind: io::ErrorKind) {
        self.failures.lock().insert(path.into(), kind);
    }

    /// Clears any scripted failure for `path`.
    pub fn clear_failure(&self, path: &Path) {
        self.failures.lock().remove(path);
    }

    /// Total number of [`SavedFileReader::read_saved`] invocations.
    pub fn read_count(&self) -> usize {
        self.reads.load(Ordering::Acquire)
    }

    /// Number of [`SavedFileReader::read_saved`] invocations for `path`.
    pub fn reads_of(&self, path: &Path) -> usize {
        self.per_path.lock().get(path).copied().unwrap_or(0)
    }
}

impl SavedFileReader for CountingSavedFileReader {
    fn read_saved(&self, reader: &DiskReader, path: &Path) -> io::Result<DiskRead> {
        self.reads.fetch_add(1, Ordering::AcqRel);
        *self.per_path.lock().entry(path.to_path_buf()).or_insert(0) += 1;
        if let Some(&kind) = self.failures.lock().get(path) {
            return Err(io::Error::new(kind, "scripted saved-file read failure"));
        }
        let Some(bytes) = self.files.lock().get(path).cloned() else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing saved file {}", path.display()),
            ));
        };
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > reader.max_file_size() {
            return Ok(DiskRead::TooLarge);
        }
        let decoded = reader.encoding_for(path).decode(&bytes);
        let hash = ContentHash::of(&decoded.text);
        Ok(DiskRead::Loaded {
            content: decoded.text.into(),
            hash,
            mtime: None,
            undecodable: decoded.undecodable,
        })
    }
}

#[derive(Clone)]
enum VirtualNode {
    File(Vec<u8>),
    Dir,
    Unreadable,
}

/// In-memory [`ObservationReader`] substitute supporting virtual files,
/// directories, symlinks, VCS markers, Bazel workspace flags, and unreadable
/// entries without filesystem I/O.
#[derive(Default)]
pub struct MemoryObservationReader {
    nodes: Mutex<FxHashMap<PathBuf, VirtualNode>>,
    links: Mutex<FxHashMap<PathBuf, PathBuf>>,
    bazel_roots: Mutex<FxHashSet<PathBuf>>,
}

impl MemoryObservationReader {
    /// Creates an empty in-memory observation reader.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a regular file and marks all of its ancestor directories present.
    pub fn write_file(&self, path: impl Into<PathBuf>, content: impl AsRef<[u8]>) {
        let path = path.into();
        let mut nodes = self.nodes.lock();
        let mut parent = path.parent();
        while let Some(dir) = parent {
            if dir.as_os_str().is_empty() {
                break;
            }
            nodes.entry(dir.to_path_buf()).or_insert(VirtualNode::Dir);
            parent = dir.parent();
        }
        nodes.insert(path, VirtualNode::File(content.as_ref().to_vec()));
    }

    /// Inserts a directory and marks all of its ancestor directories present.
    pub fn create_dir(&self, path: impl Into<PathBuf>) {
        let path = path.into();
        let mut nodes = self.nodes.lock();
        for ancestor in path.ancestors() {
            if ancestor.as_os_str().is_empty() {
                break;
            }
            nodes.insert(ancestor.to_path_buf(), VirtualNode::Dir);
        }
    }

    /// Marks `path` as an unreadable regular entry.
    pub fn set_unreadable(&self, path: impl Into<PathBuf>) {
        self.nodes
            .lock()
            .insert(path.into(), VirtualNode::Unreadable);
    }

    /// Removes `path` from the virtual filesystem.
    pub fn remove(&self, path: &Path) {
        self.nodes.lock().remove(path);
        self.links.lock().remove(path);
    }

    /// Registers a symbolic link from `link` to `target`.
    pub fn symlink(&self, target: impl Into<PathBuf>, link: impl Into<PathBuf>) {
        self.links.lock().insert(link.into(), target.into());
    }

    /// Marks `root` as a Bazel workspace root.
    pub fn set_bazel_root(&self, root: impl Into<PathBuf>) {
        self.bazel_roots.lock().insert(root.into());
    }
}

impl ObservationReader for MemoryObservationReader {
    fn resolve_path(&self, path: &Path) -> PathBuf {
        let links = self.links.lock();
        let mut resolved = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Prefix(_) | Component::RootDir => resolved.push(component.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::Normal(name) => {
                    resolved.push(name);
                    let mut hops = 0;
                    while let Some(target) = links.get(&resolved) {
                        resolved.clone_from(target);
                        hops += 1;
                        if hops > 16 {
                            break;
                        }
                    }
                }
            }
        }
        resolved
    }

    fn is_directory(&self, path: &Path) -> bool {
        let resolved = self.resolve_path(path);
        matches!(self.nodes.lock().get(&resolved), Some(VirtualNode::Dir))
    }

    fn has_vcs_marker(&self, directory: &Path) -> bool {
        let resolved = self.resolve_path(directory);
        let nodes = self.nodes.lock();
        [".git", ".hg", ".svn", ".jj"]
            .into_iter()
            .any(|marker| nodes.contains_key(&resolved.join(marker)))
    }

    fn is_bazel_root(&self, root: &Path) -> bool {
        let resolved = self.resolve_path(root);
        self.bazel_roots.lock().contains(&resolved)
    }

    fn read_input(&self, physical: &Path) -> BuildInput {
        let resolved = self.resolve_path(physical);
        match self.nodes.lock().get(&resolved) {
            Some(VirtualNode::File(bytes)) => BuildInput::of_bytes(bytes),
            Some(VirtualNode::Dir) => BuildInput::NotRegular,
            Some(VirtualNode::Unreadable) => BuildInput::Unreadable,
            None => BuildInput::Missing,
        }
    }
}
