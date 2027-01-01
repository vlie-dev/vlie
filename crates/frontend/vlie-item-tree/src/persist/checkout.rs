// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace's handle on the store it shares with its sibling worktrees,
//! and the names its files have there.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_core::{ContentHash, Language};
use vlie_salsa::{CompilationId, Db, PersistedReader, SourceFile};
use vlie_store::{
    Checkout, FileReference, Keying, LeaseKind, ReaderLease, Store, StoreError, StoreLease, Table,
};

use super::file_compilation;

/// The store of a repository group as one workspace uses it: a worktree lease
/// on the shared store, the checkout it records references for, and the
/// worktree directory its keys are relative to.
#[derive(Debug)]
pub struct CheckoutStore {
    lease: StoreLease,
    checkout: Checkout,
    /// The logical path of the worktree's top directory.
    worktree: SmolStr,
    reader: Mutex<Weak<CheckoutReader>>,
}

impl CheckoutStore {
    /// The view of `store` for the workspace at `project_root`, acquiring a
    /// [`LeaseKind::Worktree`] lease on `store`.
    pub fn new(store: Arc<Store>, project_root: &Path) -> Arc<Self> {
        Self::from_lease(store.into_lease(LeaseKind::Worktree), project_root)
    }

    /// The view of an already-leased workspace store for `project_root`.
    pub fn from_lease(lease: StoreLease, project_root: &Path) -> Arc<Self> {
        let root = canonical(project_root);
        let worktree = vlie_project_model::WorktreeLocation::of(&root).directory;
        Arc::new(Self {
            lease,
            checkout: Checkout::new(&root),
            worktree: vlie_core::logical_path(&worktree),
            reader: Mutex::new(Weak::new()),
        })
    }

    /// The store itself, which every checkout in this process shares.
    pub fn shared(&self) -> &Arc<Store> {
        self.lease.store()
    }

    /// A [`PersistedReader`] backed by an independent [`ReaderLease`], so
    /// attached source-file handles and live Salsa snapshots keep the store
    /// open even if this worktree drops or replaces its [`CheckoutStore`].
    /// Reuses any still-live reader for this checkout so repeated attaches
    /// preserve reader identity without retaining an idle [`ReaderLease`].
    pub fn reader(&self) -> Arc<dyn PersistedReader> {
        let mut slot = self.reader.lock();
        if let Some(existing) = slot.upgrade() {
            return existing;
        }
        let reader = Arc::new(CheckoutReader {
            lease: self.lease.reader(),
            worktree: self.worktree.clone(),
        });
        *slot = Arc::downgrade(&reader);
        reader
    }

    /// The checkout this workspace is recorded as.
    pub fn checkout(&self) -> &Checkout {
        &self.checkout
    }

    /// Record `entries` as all the files this checkout holds, so the entries
    /// of a file that changed or went away can be reclaimed. A load records
    /// them before it probes the store, so no sibling's reclaim takes what it
    /// is about to read. A failure costs only that, so it is logged.
    pub fn hold(&self, entries: &[StoreEntry]) {
        if let Err(error) = self
            .lease
            .store()
            .reference_exactly(&self.checkout, &self.references(entries))
        {
            log_unrecorded(&error);
        }
    }

    /// [`Self::hold`] for `files` as `db` has them.
    pub fn hold_files(&self, db: &dyn Db, files: &[SourceFile]) {
        let entries: Vec<_> = files.iter().map(|&file| StoreEntry::of(db, file)).collect();
        self.hold(&entries);
    }

    /// Remove what no checkout needs any more, at most once a day.
    pub fn reclaim_if_due(&self) {
        match self.lease.store().reclaim_if_due() {
            Ok(0) => {}
            Ok(removed) => tracing::debug!(removed, "reclaimed unreferenced store entries"),
            Err(error) => log_unrecorded(&error),
        }
    }

    /// The references `entries` stand for, without those of unknown content.
    pub(super) fn references(&self, entries: &[StoreEntry]) -> Vec<FileReference> {
        entries
            .iter()
            .filter(|entry| !entry.content_hash.is_unknown())
            .map(|entry| self.reference(entry))
            .collect()
    }

    /// The digest that names the file at `path` in every checkout. A module
    /// found by convention is named by its directory, so its name is relative
    /// to the worktree as the path is.
    fn identity_of(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
        identity_below(&self.worktree, path, compilation)
    }

    /// What `entry` holds, as this checkout's references record it.
    pub(super) fn reference(&self, entry: &StoreEntry) -> FileReference {
        FileReference {
            identity: self.identity_of(&entry.path, entry.compilation.as_ref()),
            content: *entry.content_hash.as_bytes(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_worktree(store: Arc<Store>, worktree: &str) -> Arc<Self> {
        Arc::new(Self {
            lease: store.into_lease(LeaseKind::Worktree),
            checkout: Checkout::new(Path::new(worktree)),
            worktree: SmolStr::new(worktree),
            reader: Mutex::new(Weak::new()),
        })
    }

    /// `path` relative to the worktree, or as it is outside the worktree,
    /// where it stays absolute and never equals a relative one.
    #[cfg(test)]
    pub(super) fn below<'a>(&self, path: &'a str) -> &'a str {
        below(&self.worktree, path)
    }

    /// The key of the value `table` holds for `entry`.
    pub(super) fn key(&self, entry: &StoreEntry, table: Table) -> Vec<u8> {
        entry_key(
            table,
            &entry.content_hash,
            reading(entry.language, &entry.path),
            || self.reference(entry).identity,
        )
    }
}

/// Reader-leased view of a worktree store attached to `SourceFile::persisted`.
#[derive(Debug)]
struct CheckoutReader {
    lease: ReaderLease,
    worktree: SmolStr,
}

impl PersistedReader for CheckoutReader {
    fn read_bytes(&self, table: &str, key: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        let Some(table) = Table::from_name(table) else {
            return false;
        };
        self.lease.store().get_checked(table, key, f)
    }

    fn identity(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
        identity_below(&self.worktree, path, compilation)
    }

    fn is_corrupt(&self) -> bool {
        self.lease.store().is_corrupt()
    }
}

fn identity_below(worktree: &str, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
    let compilation = compilation.map(|id| (below(worktree, &id.module), id.name.as_str()));
    vlie_store::path_identity(compilation, below(worktree, path))
}

/// `path` relative to `worktree`, or as it is outside `worktree`, where it
/// stays absolute and never equals a relative one.
fn below<'a>(worktree: &str, path: &'a str) -> &'a str {
    let trimmed = worktree.trim_end_matches('/');
    if trimmed.is_empty() && !worktree.is_empty() {
        return path.strip_prefix('/').unwrap_or(path);
    }
    match path.strip_prefix(trimmed) {
        Some("") => "",
        Some(rest) => rest.strip_prefix('/').unwrap_or(path),
        None => path,
    }
}

impl Deref for CheckoutStore {
    type Target = Store;

    fn deref(&self) -> &Store {
        self.lease.store()
    }
}

/// The directory `project_root` names, which a checkout is known by.
pub(super) fn canonical(project_root: &Path) -> PathBuf {
    project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf())
}

/// A peer that holds the write lock is no fault, and the next load records
/// what this one couldn't.
fn log_unrecorded(error: &StoreError) {
    match error {
        StoreError::ReadOnly { .. } => tracing::debug!(%error, "store references not updated"),
        _ => tracing::warn!(%error, "store references not updated"),
    }
}

/// One file as the store names it: where it is, what compiles it, and the
/// text it holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StoreEntry {
    /// The file's path, as its input names it.
    pub path: SmolStr,
    /// The compilation the file belongs to, if any.
    pub compilation: Option<CompilationId>,
    /// The language the file is read as.
    pub language: Language,
    /// The hash of the file's content.
    pub content_hash: ContentHash,
}

impl StoreEntry {
    /// `file` as `db` holds it now.
    pub fn of(db: &dyn Db, file: SourceFile) -> Self {
        Self {
            path: file.path(db).clone(),
            compilation: file_compilation(db, file),
            language: file.language(db),
            content_hash: file.content_hash(db),
        }
    }
}

/// The key of `table`'s value for a file of `content_hash`: the content and
/// how it is read, or the file's `identity` and the content, as the table is
/// keyed. Only the second asks for the identity, so a query that reads a
/// content table depends on no compilation.
pub(super) fn entry_key(
    table: Table,
    content_hash: &ContentHash,
    reading: u8,
    identity: impl FnOnce() -> [u8; 16],
) -> Vec<u8> {
    match table.keying() {
        Keying::Content => vlie_store::content_key(content_hash.as_bytes(), reading).to_vec(),
        Keying::Path | Keying::Other => {
            vlie_store::path_key(&identity(), content_hash.as_bytes()).to_vec()
        }
    }
}

/// The byte that names how the parser reads the file at `path`: its language,
/// and for a module descriptor the entry point its file name selects, since
/// the same text parses to another tree there.
pub(super) fn reading(language: Language, path: &str) -> u8 {
    match language {
        Language::Unknown => 0,
        Language::Java if vlie_parse_queries::is_java_module_info_path(path) => 1,
        Language::Java => 2,
        Language::Kotlin => 3,
        Language::KotlinScript => 4,
        Language::Groovy => 5,
        Language::Scala => 6,
        Language::Clojure => 7,
    }
}
