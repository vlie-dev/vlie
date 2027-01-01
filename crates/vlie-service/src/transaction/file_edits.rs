// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The edits of a transaction by file, so adding an edit costs the same
//! however many files the transaction edits.

use std::ops::Deref;

use rustc_hash::FxHashMap;
use vlie_common::FileId;

use super::{FileEdit, TextEdit};

#[cfg(test)]
thread_local! {
    /// The entries read or indexed: all of them each time the list is read
    /// as a slice or its index is built again.
    static VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
        #[cfg(test)]
        VISITED.set(VISITED.get() + 1);
        self.positions
            .entry(entry.file)
            .or_insert(self.entries.len());
        self.entries.push(entry);
    }

    /// Add the edits of `entry` to those of its file, or `entry` itself when
    /// its file has no edits yet. Returns whether the file had an entry.
    pub fn join(&mut self, entry: FileEdit) -> bool {
        match self.edits_of_mut(entry.file) {
            Some(edits) => {
                edits.extend(entry.edits);
                true
            }
            None => {
                self.push(entry);
                false
            }
        }
    }

    /// The edits of `file`, or `None` when it has no entry.
    pub fn edits_of_mut(&mut self, file: FileId) -> Option<&mut Vec<TextEdit>> {
        let &at = self.positions.get(&file)?;
        #[cfg(test)]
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
        #[cfg(test)]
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

#[cfg(test)]
mod tests {
    use rowan::TextRange;
    use vlie_common::ContentHash;
    use vlie_salsa::TestDb;

    use super::*;
    use crate::transaction::RefactoringTransaction;

    fn files(count: usize) -> (TestDb, Vec<FileId>) {
        let mut db = TestDb::new();
        let ids = (0..count)
            .map(|index| db.add_java(&format!("class A{index} {{}}")).1)
            .collect();
        (db, ids)
    }

    /// An entry of `file` with one insertion at `offset`.
    fn entry(file: FileId, offset: u32) -> FileEdit {
        FileEdit {
            file,
            content_hash: ContentHash::of("text"),
            edits: vec![TextEdit {
                range: TextRange::empty(offset.into()),
                new_text: " ".into(),
            }],
        }
    }

    /// Each entry's file with the offsets of its edits.
    fn offsets(edits: &FileEdits) -> Vec<(FileId, Vec<u32>)> {
        edits
            .iter()
            .map(|entry| {
                let starts = entry.edits.iter().map(|edit| edit.range.start().into());
                (entry.file, starts.collect())
            })
            .collect()
    }

    /// The entries that `work` visits.
    fn visited(work: impl FnOnce()) -> usize {
        let before = VISITED.get();
        work();
        VISITED.get() - before
    }

    #[test]
    fn edits_in_turn_of_many_files_visit_no_other_entry() {
        let (db, ids) = files(50);
        let mut tx = RefactoringTransaction::new("many");
        for offset in [0, 5] {
            for &id in &ids {
                let visits = visited(|| {
                    tx.edit(db.db(), id, TextRange::empty(offset.into()), " ")
                        .unwrap();
                });
                // A new entry is indexed and then read; one that exists is
                // found and then read.
                assert_eq!(visits, 2, "an edit at {offset} of {id:?}");
            }
        }
        assert_eq!(visited(|| assert!(!tx.file_edits.is_empty())), ids.len());
        let expected: Vec<_> = ids.iter().map(|&id| (id, vec![0, 5])).collect();
        assert_eq!(offsets(&tx.file_edits), expected);
        assert!(tx.validate(db.db()).is_ok());
    }

    #[test]
    fn joined_entries_of_many_files_visit_no_other_entry() {
        let (_db, ids) = files(50);
        let mut edits = FileEdits::default();
        for (offset, known) in [(0, false), (1, true)] {
            for &id in &ids {
                let visits = visited(|| assert_eq!(edits.join(entry(id, offset)), known));
                assert_eq!(visits, 1, "an entry at {offset} of {id:?}");
            }
        }
        let expected: Vec<_> = ids.iter().map(|&id| (id, vec![0, 1])).collect();
        assert_eq!(offsets(&edits), expected);
    }

    #[test]
    fn the_edits_of_a_file_are_found_after_its_entry_moves() {
        let (_db, ids) = files(4);
        let mut edits: FileEdits = ids[..3].iter().map(|&id| entry(id, 0)).collect();
        edits.sort_by_key(|entry| std::cmp::Reverse(entry.file));
        edits.map_files(|file| if file == ids[1] { ids[3] } else { file });
        assert!(edits.edits_of_mut(ids[1]).is_none());
        assert!(edits.join(entry(ids[3], 1)));
        assert!(edits.join(entry(ids[0], 2)));
        assert!(!edits.join(entry(ids[1], 3)));
        assert_eq!(
            offsets(&edits),
            [
                (ids[2], vec![0]),
                (ids[3], vec![0, 1]),
                (ids[0], vec![0, 2]),
                (ids[1], vec![3]),
            ]
        );
    }

    #[test]
    fn lists_are_equal_when_their_entries_are() {
        let (_db, ids) = files(2);
        let listed = FileEdits::from(vec![entry(ids[0], 0), entry(ids[1], 0)]);
        let mut sorted = FileEdits::from(vec![entry(ids[1], 0), entry(ids[0], 0)]);
        assert_ne!(listed, sorted);
        sorted.sort_by_key(|entry| entry.file);
        assert_eq!(listed, sorted);

        let mut moved = FileEdits::from(vec![entry(ids[0], 0), entry(ids[0], 0)]);
        assert_ne!(listed, moved);
        let mut targets = ids.iter().copied();
        moved.map_files(|file| targets.next().unwrap_or(file));
        assert_eq!(listed, moved);

        assert!(sorted.join(entry(ids[1], 1)));
        assert_ne!(listed, sorted);
    }
}
