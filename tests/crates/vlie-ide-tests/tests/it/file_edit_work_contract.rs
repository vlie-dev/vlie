// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_core::ContentHash;
use vlie_test_mocks::TestDb;

use vlie_core::FileId;
use vlie_ide_edit::transaction::*;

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
            let visits = visited(|| assert_eq!(edits.join(entry(id, offset)).unwrap(), known));
            assert_eq!(visits, 1, "an entry at {offset} of {id:?}");
        }
    }
    let expected: Vec<_> = ids.iter().map(|&id| (id, vec![0, 1])).collect();
    assert_eq!(offsets(&edits), expected);
}
