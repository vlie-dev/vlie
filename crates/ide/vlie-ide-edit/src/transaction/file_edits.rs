// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The edits of a transaction by file, so adding an edit costs the same
//! however many files the transaction edits.

use std::ops::Deref;

use rustc_hash::FxHashMap;
use vlie_core::FileId;

use super::{FileEdit, TextEdit, TransactionError};

#[cfg(feature = "test-utils")]
thread_local! {
    /// The entries read or indexed: all of them each time the list is read
    /// as a slice or its index is built again.
    pub static VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The edits of each file a transaction changes, in the order they were
/// added. It reads as a slice of its entries, and finds the entry of a file
/// without reading the others.
///
/// An entry leaves the list before its file can change, so the list always
/// knows where each file's entry is: collect the changed entries to a new
/// list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileEdits {
    entries: Vec<FileEdit>,
    /// The position of each file's first entry, which `entries` determines.
    positions: FxHashMap<FileId, usize>,
}

impl FileEdits {
    /// Add `entry` at the end. A file that has an entry then has two, which
    /// no valid transaction has; [`FileEdits::join`] keeps one.
    pub fn push(&mut self, entry: FileEdit) {
        #[cfg(feature = "test-utils")]
        VISITED.set(VISITED.get() + 1);
        self.positions
            .entry(entry.file)
            .or_insert(self.entries.len());
        self.entries.push(entry);
    }

    /// Add the edits of `entry` to those of its file, or `entry` itself when
    /// its file has no edits yet. Returns whether the file had an entry.
    ///
    /// # Errors
    /// Returns [`TransactionError::StaleContent`] when the two entries name
    /// different snapshots of one file, leaving its edits untouched.
    pub fn join(&mut self, entry: FileEdit) -> Result<bool, TransactionError> {
        let Some(&at) = self.positions.get(&entry.file) else {
            self.push(entry);
            return Ok(false);
        };
        #[cfg(feature = "test-utils")]
        VISITED.set(VISITED.get() + 1);
        let existing = &mut self.entries[at];
        if existing.content_hash != entry.content_hash {
            return Err(TransactionError::StaleContent(entry.file));
        }
        existing.edits.extend(entry.edits);
        Ok(true)
    }

    /// The edits of `file`, or `None` when it has no entry.
    pub fn edits_of_mut(&mut self, file: FileId) -> Option<&mut Vec<TextEdit>> {
        let &at = self.positions.get(&file)?;
        #[cfg(feature = "test-utils")]
        VISITED.set(VISITED.get() + 1);
        self.entries.get_mut(at).map(|entry| &mut entry.edits)
    }

    /// Give each entry the file that `file_of` names for its file. Entries
    /// whose files become the same stay apart.
    pub fn map_files(&mut self, mut file_of: impl FnMut(FileId) -> FileId) {
        *self = std::mem::take(self)
            .into_iter()
            .map(|entry| FileEdit {
                file: file_of(entry.file),
                ..entry
            })
            .collect();
    }

    /// Sort the entries by `key`, keeping the order of equal ones.
    pub fn sort_by_key<K: Ord>(&mut self, key: impl FnMut(&FileEdit) -> K) {
        let mut entries = std::mem::take(&mut self.entries);
        entries.sort_by_key(key);
        *self = entries.into();
    }
}

impl Deref for FileEdits {
    type Target = [FileEdit];

    fn deref(&self) -> &[FileEdit] {
        #[cfg(feature = "test-utils")]
        VISITED.set(VISITED.get() + self.entries.len());
        &self.entries
    }
}

impl From<Vec<FileEdit>> for FileEdits {
    fn from(entries: Vec<FileEdit>) -> Self {
        entries.into_iter().collect()
    }
}

impl FromIterator<FileEdit> for FileEdits {
    fn from_iter<I: IntoIterator<Item = FileEdit>>(entries: I) -> Self {
        let mut all = Self::default();
        for entry in entries {
            all.push(entry);
        }
        all
    }
}

impl IntoIterator for FileEdits {
    type Item = FileEdit;
    type IntoIter = std::vec::IntoIter<FileEdit>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

impl<'a> IntoIterator for &'a FileEdits {
    type Item = &'a FileEdit;
    type IntoIter = std::slice::Iter<'a, FileEdit>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
