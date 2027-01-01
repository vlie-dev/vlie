// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library document URI mapping, read-only cache extraction, and served-text
//! tracking (`ADR-0448`, `SPC-0280`).

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use gen_lsp_types::Uri;
use rustc_hash::FxHashMap;
use vlie_ide_declaration_rendering::library::LibraryDocument;

use crate::uri;

pub use vlie_ide_declaration_rendering::library::extracted_root;

/// How a request names library documents, carried with it onto another
/// thread.
#[derive(Clone, Debug, Default)]
pub struct LibraryUris {
    /// Whether the client fetches `vlie-lib` content itself.
    content: bool,
    /// Where the copies for a client without the capability are written.
    extracted: PathBuf,
}

impl LibraryUris {
    /// The library URIs for a client that does, or doesn't, fetch content,
    /// with copies under `extracted`.
    pub fn new(content: bool, extracted: PathBuf) -> Self {
        LibraryUris { content, extracted }
    }

    /// Whether this client can name library documents within its session's grants.
    pub fn locations_available(&self) -> bool {
        self.content || !vlie_runtime::filesystem::is_confined()
    }

    /// The URI the client opens `document` by, or `None` when a cache copy
    /// is unavailable or disallowed by worker confinement.
    pub fn uri(&self, document: &LibraryDocument) -> Option<Uri> {
        if self.content {
            return Some(uri::library(&document.path()));
        }
        if !self.locations_available() {
            return None;
        }
        extract(&self.extracted, document).map(|path| uri::from_path(&path))
    }
}

/// Write `document` under `root` at its own path, unless the copy there
/// already holds its text, and return the copy's path.
fn extract(root: &Path, document: &LibraryDocument) -> Option<PathBuf> {
    let relative = document.relative_path()?;
    let path = root.join(&relative);
    std::fs::create_dir_all(root).ok()?;
    let canonical_root = root.canonicalize().ok()?;
    let mut directory = canonical_root.clone();
    for component in relative.parent()?.components() {
        directory.push(component);
        match std::fs::create_dir(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
        directory = directory.canonicalize().ok()?;
        if !directory.starts_with(&canonical_root) {
            return None;
        }
    }
    let destination = directory.join(relative.file_name()?);
    if std::fs::symlink_metadata(&destination).is_ok_and(|metadata| !metadata.is_file()) {
        return None;
    }
    if copy_matches(&destination, document.text.as_bytes()) {
        return Some(path);
    }
    let mut temporary = tempfile::NamedTempFile::new_in(&directory).ok()?;
    temporary.write_all(document.text.as_bytes()).ok()?;
    let file = temporary.as_file();
    let mut permissions = file.metadata().ok()?.permissions();
    permissions.set_readonly(true);
    file.set_permissions(permissions).ok()?;
    make_replaceable(&destination);
    temporary.persist(&destination).ok()?;
    Some(path)
}

fn copy_matches(path: &Path, text: &[u8]) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    if !file.metadata().is_ok_and(|metadata| {
        metadata.permissions().readonly() && metadata.len() == text.len() as u64
    }) {
        return false;
    }
    let mut buffer = [0; 8192];
    for expected in text.chunks(buffer.len()) {
        let actual = &mut buffer[..expected.len()];
        if file.read_exact(actual).is_err() || actual != expected {
            return false;
        }
    }
    file.read(&mut buffer[..1]).is_ok_and(|read| read == 0)
}

#[cfg(windows)]
fn make_replaceable(path: &Path) {
    if let Ok(metadata) = std::fs::metadata(path) {
        let mut permissions = metadata.permissions();
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "on Windows this clears the one read-only attribute, which leaves the file writable by nobody the attribute didn't already allow"
        )]
        permissions.set_readonly(false);
        let _ = std::fs::set_permissions(path, permissions);
    }
}

#[cfg(not(windows))]
fn make_replaceable(_: &Path) {}

/// Bound the served-document table even when a client fetches library
/// documents without sending matching `didClose` notifications.
const MAX_SERVED: usize = 256;

/// The library documents the client was served, by `vlie-lib` path, each
/// with the hash of the text it got, so a change to that text is found
/// after the project model changes (REQ-9875).
#[derive(Debug, Default)]
pub struct Served {
    texts: FxHashMap<String, u64>,
    order: VecDeque<String>,
}

impl Served {
    /// Record that the client got text hashing to `hash` for `path`.
    pub fn serve(&mut self, path: String, hash: u64) {
        if self.texts.insert(path.clone(), hash).is_some() {
            self.order.retain(|existing| existing != &path);
        } else {
            while self.texts.len() > MAX_SERVED
                && let Some(oldest) = self.order.pop_front()
            {
                self.texts.remove(&oldest);
            }
        }
        self.order.push_back(path);
    }

    /// Forget the document at `path`, which the client closed.
    pub fn forget(&mut self, path: &str) {
        if self.texts.remove(path).is_some() {
            self.order.retain(|existing| existing != path);
        }
    }

    /// How many documents the client was served and hasn't closed.
    pub fn len(&self) -> usize {
        self.texts.len()
    }

    /// Whether no library documents are currently recorded as served.
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    /// Whether `path` is currently tracked as served.
    pub fn contains_key(&self, path: &str) -> bool {
        self.texts.contains_key(path)
    }

    /// Snapshot of `(path, hash)` entries for all currently served documents.
    pub fn snapshot(&self) -> Vec<(String, u64)> {
        self.texts
            .iter()
            .map(|(path, hash)| (path.clone(), *hash))
            .collect()
    }
}

/// Content hash used to detect changes in served library documents.
pub fn text_hash(text: &str) -> u64 {
    xxhash_rust::xxh3::xxh3_64(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn served_cache_evicts_oldest_beyond_cap() {
        let mut served = Served::default();
        for index in 0..MAX_SERVED {
            served.serve(format!("doc/{index}.java"), index as u64);
        }
        assert_eq!(served.len(), MAX_SERVED);

        served.serve("doc/0.java".to_owned(), 999);
        assert_eq!(served.len(), MAX_SERVED);

        served.serve(format!("doc/{MAX_SERVED}.java"), MAX_SERVED as u64);
        assert_eq!(served.len(), MAX_SERVED);
        assert_eq!(served.order.len(), MAX_SERVED);
        assert_eq!(served.texts.get("doc/0.java"), Some(&999));
        assert!(!served.texts.contains_key("doc/1.java"));
        assert!(served.texts.contains_key(&format!("doc/{MAX_SERVED}.java")));

        served.forget("doc/0.java");
        assert_eq!(served.len(), MAX_SERVED - 1);
        assert_eq!(served.order.len(), MAX_SERVED - 1);
    }
}
