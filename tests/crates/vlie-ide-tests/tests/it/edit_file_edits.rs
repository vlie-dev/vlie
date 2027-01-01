// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_core::ContentHash;
use vlie_salsa::TestDb;

use vlie_core::FileId;
use vlie_ide_edit::transaction::{FileEdit, FileEdits, TextEdit};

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
