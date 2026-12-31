// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a transaction holds the edits of each file, so adding an edit costs
//! the same however many files the transaction edits.

use rustc_hash::FxHashMap;
use vlie_common::FileId;

use super::FileEdit;

#[cfg(test)]
thread_local! {
    /// The entries read to find those of the files asked for.
    pub(super) static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The position of each file's entry in a list of file edits. The list is
/// public and can change without this index, which then reads it again.
#[derive(Clone, Debug, Default)]
pub(super) struct Positions(FxHashMap<FileId, usize>);

/// Two transactions with the same edits are the same.
impl PartialEq for Positions {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Positions {}

impl Positions {
    /// The position of the entry of `file` in `entries`.
    pub(super) fn of(&mut self, entries: &[FileEdit], file: FileId) -> Option<usize> {
        let at = self.0.get(&file).copied();
        let current = self.0.len() == entries.len()
            && at.is_none_or(|at| entries.get(at).is_some_and(|entry| entry.file == file));
        if current {
            return at;
        }
        #[cfg(test)]
        READ.set(READ.get() + entries.len());
        self.0 = (0..)
            .zip(entries)
            .map(|(at, entry)| (entry.file, at))
            .collect();
        self.0.get(&file).copied()
    }

    /// Note the entry of `file`, added at `at`.
    pub(super) fn added(&mut self, file: FileId, at: usize) {
        self.0.insert(file, at);
    }
}

#[cfg(test)]
mod tests {
    use rowan::TextRange;
    use vlie_salsa::TestDb;

    use super::*;
    use crate::transaction::RefactoringTransaction;

    #[test]
    fn edits_of_many_files_read_no_other_entry() {
        let mut db = TestDb::new();
        let ids: Vec<FileId> = (0..50)
            .map(|index| db.add_java(&format!("class A{index} {{}}")).1)
            .collect();
        let start = TextRange::empty(0.into());
        let end = TextRange::empty(5.into());
        let mut tx = RefactoringTransaction::new("many");
        READ.set(0);
        for range in [start, end] {
            for &id in &ids {
                tx.edit(db.db(), id, range, " ").unwrap();
            }
        }
        assert_eq!(READ.get(), 0);
        assert_eq!(tx.file_edits.len(), ids.len());
        assert!(tx.file_edits.iter().all(|entry| entry.edits.len() == 2));
        assert!(tx.validate(db.db()).is_ok());
    }

    #[test]
    fn an_entry_moved_by_the_owner_of_the_list_is_found() {
        let mut db = TestDb::new();
        let ids: Vec<FileId> = (0..3)
            .map(|index| db.add_java(&format!("class A{index} {{}}")).1)
            .collect();
        let start = TextRange::empty(0.into());
        let mut tx = RefactoringTransaction::new("many");
        for &id in &ids {
            tx.edit(db.db(), id, start, "").unwrap();
        }
        tx.file_edits.reverse();
        tx.edit(db.db(), ids[0], start, "").unwrap();
        tx.file_edits.remove(0);
        tx.edit(db.db(), ids[1], start, "").unwrap();
        tx.edit(db.db(), ids[2], start, "").unwrap();
        let edits: Vec<(FileId, usize)> = tx
            .file_edits
            .iter()
            .map(|entry| (entry.file, entry.edits.len()))
            .collect();
        assert_eq!(edits, [(ids[1], 2), (ids[0], 2), (ids[2], 1)]);
    }
}
