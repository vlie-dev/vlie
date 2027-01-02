// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory [`ClasspathReader`] substitute and shared synthetic JVM
//! `.class` file builder for hermetic bytecode tests without disk I/O.

mod class_file_builder;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use vlie_core::ContentHash;
use vlie_salsa::{ClasspathInput, ClasspathReader, JarEntry, VlieDatabase};

pub use class_file_builder::*;

/// Default synthetic archive path used by [`install_memory_classpath`].
pub const DEFAULT_MEMORY_ARCHIVE: &str = "/vlie-memory-classpath/default";

/// In-memory [`ClasspathReader`] substitute serving synthetic archives and
/// `.class` files without touching the host filesystem or shared LMDB cache.
#[derive(Default)]
pub struct MemoryClasspathReader {
    archives: Mutex<FxHashMap<PathBuf, FxHashMap<String, Vec<u8>>>>,
}

impl MemoryClasspathReader {
    /// Creates an empty in-memory classpath reader.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an empty archive at `archive` so `list_entries` claims it.
    pub fn add_archive(&self, archive: impl Into<PathBuf>) {
        self.archives.lock().entry(archive.into()).or_default();
    }

    /// Inserts raw bytes for `entry_path` (e.g. `p/Foo.class`,
    /// `module-info.class`, `META-INF/services/p.Svc`) inside `archive`.
    pub fn add_entry(
        &self,
        archive: impl Into<PathBuf>,
        entry_path: impl Into<String>,
        bytes: Vec<u8>,
    ) {
        self.archives
            .lock()
            .entry(archive.into())
            .or_default()
            .insert(entry_path.into(), bytes);
    }

    /// Inserts a `.class` entry for `internal_name` (e.g. `p/Foo` or
    /// `p/Outer$Inner`) inside `archive`.
    pub fn add_class(&self, archive: impl Into<PathBuf>, internal_name: &str, bytes: Vec<u8>) {
        let entry_path = if internal_name.ends_with(".class") {
            internal_name.to_owned()
        } else {
            format!("{internal_name}.class")
        };
        self.add_entry(archive, entry_path, bytes);
    }

    /// Computes a deterministic 16-byte content digest for all entries in
    /// `archive`, suitable for [`JarEntry::new`].
    pub fn archive_hash(&self, archive: &Path) -> [u8; 16] {
        let guard = self.archives.lock();
        let Some(entries) = guard.get(archive) else {
            return [0; 16];
        };
        let mut sorted: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_slice()))
            .collect();
        sorted.sort_unstable_by_key(|(k, _)| *k);
        let mut buf = Vec::new();
        for (name, bytes) in sorted {
            buf.extend_from_slice(&(name.len() as u64).to_le_bytes());
            buf.extend_from_slice(name.as_bytes());
            buf.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            buf.extend_from_slice(bytes);
        }
        *ContentHash::of_bytes(&buf).as_bytes()
    }

    /// Builds a [`JarEntry`] for `archive` carrying its deterministic hash.
    pub fn jar_entry(&self, archive: impl Into<PathBuf>) -> JarEntry {
        let path = archive.into();
        let hash = self.archive_hash(&path);
        JarEntry::new(path, hash)
    }

    /// Installs this reader and a [`ClasspathInput`] listing `archives` (in
    /// classpath order) onto `db`.
    pub fn install_on(
        self: &Arc<Self>,
        db: &mut VlieDatabase,
        archives: &[&Path],
    ) -> ClasspathInput {
        db.set_classpath_reader(Some(Arc::clone(self) as Arc<dyn ClasspathReader>));
        let jars: Arc<[JarEntry]> = archives.iter().map(|p| self.jar_entry(*p)).collect();
        let cp = ClasspathInput::new(db, jars);
        db.set_classpath(cp);
        cp
    }
}

impl ClasspathReader for MemoryClasspathReader {
    fn list_entries(&self, archive: &Path) -> Option<Vec<String>> {
        let guard = self.archives.lock();
        let entries = guard.get(archive)?;
        let mut names: Vec<String> = entries.keys().cloned().collect();
        names.sort_unstable();
        Some(names)
    }

    fn read_entry(&self, archive: &Path, entry_path: &str) -> Option<Vec<u8>> {
        let guard = self.archives.lock();
        guard.get(archive)?.get(entry_path).cloned()
    }
}

/// Convenience helper: installs a single in-memory archive holding `classes`
/// (each `(internal_name, class_bytes)`) onto `db` and sets its classpath.
pub fn install_memory_classpath(
    db: &mut VlieDatabase,
    classes: &[(&str, Vec<u8>)],
) -> Arc<MemoryClasspathReader> {
    let reader = Arc::new(MemoryClasspathReader::new());
    let archive = Path::new(DEFAULT_MEMORY_ARCHIVE);
    reader.add_archive(archive);
    for (name, bytes) in classes {
        reader.add_class(archive, name, bytes.clone());
    }
    reader.install_on(db, &[archive]);
    reader
}
