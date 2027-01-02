// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_ide_edit::transaction` core types, `FileEdits`,
//! `Placeholder`, and `FileValidator`.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{ContentHash, FileId, Language};
use vlie_ide_edit::code_action_api::Refusal;
use vlie_ide_edit::transaction::{
    AdmitError, FileEdit, FileEdits, FileValidator, RefactoringTransaction, RefusedOrigin,
    TextEdit, TransactionError, apply,
};
use vlie_salsa::TestDb;

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::from(start), TextSize::from(end))
}

fn text_edit(start: u32, end: u32, new_text: &str) -> TextEdit {
    TextEdit {
        range: range(start, end),
        new_text: SmolStr::new(new_text),
    }
}

#[test]
fn text_edit_overlaps_distinguishes_touching_insertions_adjacent_replacements_and_overlaps() {
    let cases = [
        // Two insertions at the exact same offset overlap (no deterministic order).
        (text_edit(4, 4, "a"), text_edit(4, 4, "b"), true),
        // Insertion touching start or end of a replacement does NOT overlap.
        (text_edit(4, 4, "a"), text_edit(4, 6, "x"), false),
        (text_edit(6, 6, "a"), text_edit(4, 6, "x"), false),
        // Insertion strictly inside a replacement overlaps.
        (text_edit(5, 5, "a"), text_edit(4, 6, "x"), true),
        // Adjacent non-empty replacements do NOT overlap.
        (text_edit(2, 4, "a"), text_edit(4, 6, "b"), false),
        (text_edit(4, 6, "b"), text_edit(2, 4, "a"), false),
        // Identical non-empty ranges overlap.
        (text_edit(2, 5, "a"), text_edit(2, 5, "b"), true),
        // Partial overlap.
        (text_edit(2, 5, "a"), text_edit(4, 7, "b"), true),
        // Contained range.
        (text_edit(2, 8, "a"), text_edit(4, 6, "b"), true),
        // Disjoint ranges.
        (text_edit(0, 2, "a"), text_edit(5, 7, "b"), false),
    ];
    for (a, b, expected) in cases {
        assert_eq!(a.overlaps(&b), expected, "{a:?} vs {b:?}");
        assert_eq!(b.overlaps(&a), expected, "{b:?} vs {a:?}");
    }
}

#[test]
fn transaction_is_empty_tracks_edits_creates_deletes_and_moves() {
    let mut db = TestDb::new();
    let (_, id) = db.add_java("class A {}\n");

    let mut tx = RefactoringTransaction::new("empty");
    assert!(tx.is_empty());

    // A FileEdit with an empty edits vec still counts as empty.
    tx.file_edits.push(FileEdit {
        file: id,
        content_hash: ContentHash::of("class A {}\n"),
        edits: Vec::new(),
    });
    assert!(tx.is_empty());

    // Adding a real text edit makes it non-empty.
    tx.insert(db.db(), id, TextSize::from(0), " ").unwrap();
    assert!(!tx.is_empty());

    // Each resource operation individually makes a transaction non-empty.
    let mut with_create = RefactoringTransaction::new("create");
    with_create
        .creates
        .push(("src/B.java".into(), "class B {}".into()));
    assert!(!with_create.is_empty());

    let mut with_delete = RefactoringTransaction::new("delete");
    with_delete.deletes.push(id);
    assert!(!with_delete.is_empty());

    let mut with_move = RefactoringTransaction::new("move");
    with_move.move_file(id, "B.java");
    assert!(!with_move.is_empty());
}

#[test]
fn validate_with_syntax_false_allows_syntax_errors_but_still_checks_structure_and_staleness() {
    let mut db = TestDb::new();
    let (source, id) = db.add_java("class A { int a; }\n");
    db.seal_workspace();

    // Breaking syntax is rejected by validate(db), accepted by validate_with_syntax(db, false).
    let mut broken = RefactoringTransaction::new("broken");
    broken.edit(db.db(), id, range(0, 18), "class A {").unwrap();
    assert_eq!(
        broken.clone().validate(db.db()),
        Err(TransactionError::BreaksSyntax(id))
    );
    assert!(broken.validate_with_syntax(db.db(), false).is_ok());

    // Overlapping edits are still rejected even with syntax = false.
    let mut overlap = RefactoringTransaction::new("overlap");
    overlap.edit(db.db(), id, range(0, 5), "x").unwrap();
    overlap.edit(db.db(), id, range(3, 7), "y").unwrap();
    assert!(matches!(
        overlap.validate_with_syntax(db.db(), false),
        Err(TransactionError::Overlap { file, .. }) if file == id
    ));

    // Stale content is still rejected even with syntax = false.
    let mut stale = RefactoringTransaction::new("stale");
    stale.edit(db.db(), id, range(0, 5), "class").unwrap();
    db.set_file_text(source, "class B { int a; }\n");
    assert_eq!(
        stale.validate_with_syntax(db.db(), false),
        Err(TransactionError::StaleContent(id))
    );
}

#[test]
fn deletes_validation_checks_valid_duplicate_edited_missing_and_moved_conflicts() {
    let mut db = TestDb::new();
    let (_, id_a) = db.add_file_at("src/A.java", "class A {}\n", Language::Java);
    let (_, id_b) = db.add_file_at("src/B.java", "class B {}\n", Language::Java);
    db.seal_workspace();

    // Valid delete passes.
    let mut ok = RefactoringTransaction::new("delete");
    ok.deletes.push(id_a);
    assert!(ok.validate(db.db()).is_ok());

    // Duplicate delete is refused.
    let mut dup = RefactoringTransaction::new("dup-delete");
    dup.deletes.push(id_a);
    dup.deletes.push(id_a);
    assert!(matches!(
        dup.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // Edited and deleted in the same transaction is refused.
    let mut edit_and_del = RefactoringTransaction::new("edit-and-del");
    edit_and_del.insert(db.db(), id_a, 0.into(), " ").unwrap();
    edit_and_del.deletes.push(id_a);
    assert!(matches!(
        edit_and_del.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // Deleting a missing FileId is refused with MissingFile.
    let mut missing = RefactoringTransaction::new("missing");
    missing.deletes.push(FileId::new(999));
    assert_eq!(
        missing.validate(db.db()),
        Err(TransactionError::MissingFile(FileId::new(999)))
    );

    // Deleting and moving the same file is refused.
    let mut del_and_move = RefactoringTransaction::new("del-and-move");
    del_and_move.deletes.push(id_b);
    del_and_move.move_file(id_b, "C.java");
    assert!(matches!(
        del_and_move.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));
}

#[test]
fn transaction_error_admit_error_and_refused_origin_display_messages() {
    let id = FileId::new(1);
    let tx_errors: Vec<(TransactionError, &str)> = vec![
        (TransactionError::MissingFile(id), "gone"),
        (
            TransactionError::Overlap {
                file: id,
                first: range(0, 2),
                second: range(1, 3),
            },
            "overlap",
        ),
        (TransactionError::StaleContent(id), "changed"),
        (TransactionError::BreaksSyntax(id), "doesn't parse"),
        (
            TransactionError::Refused(Refusal::NoChange),
            "matches the current signature",
        ),
        (
            TransactionError::InvalidTarget("bad/path".to_owned()),
            "bad/path",
        ),
        (
            TransactionError::InvalidOption {
                key: SmolStr::new_static("newName"),
                reason: "empty".to_owned(),
            },
            "option 'newName': empty",
        ),
    ];
    for (err, substr) in tx_errors {
        let msg = err.to_string();
        assert!(msg.contains(substr), "{msg}");
        let _: &dyn std::error::Error = &err;
    }

    assert_eq!(RefusedOrigin::Generated.to_string(), "generated");
    assert_eq!(RefusedOrigin::Library.to_string(), "library");
    assert_eq!(RefusedOrigin::Decompiled.to_string(), "decompiled");

    let admit_not_written = AdmitError::NotWritten {
        path: "build/Gen.java".to_owned(),
        origin: RefusedOrigin::Generated,
    };
    assert_eq!(
        admit_not_written.to_string(),
        "build/Gen.java is a generated file and can't be edited"
    );
    let admit_missing = AdmitError::MissingFile(id);
    assert_eq!(admit_missing.to_string(), "a file the edit needs is gone");
}

#[test]
fn apply_falls_back_to_original_text_on_out_of_bounds_unsorted_or_mid_utf8_edits() {
    let text = "hello Ω world";
    // Normal sorted non-overlapping edits succeed.
    assert_eq!(
        apply(text, &[text_edit(0, 5, "hi"), text_edit(9, 14, "earth")]),
        "hi Ω earth"
    );
    // Empty edits return original text unchanged.
    assert_eq!(apply(text, &[]), text);
    // Out-of-bounds end falls back to original text.
    assert_eq!(apply(text, &[text_edit(0, 99, "x")]), text);
    // Unsorted / backwards edits fall back to original text.
    assert_eq!(
        apply(text, &[text_edit(9, 14, "earth"), text_edit(0, 5, "hi")]),
        text
    );
    // Mid-UTF8 offset inside 'Ω' (bytes 6..8, so 7 is invalid) falls back.
    assert_eq!(apply(text, &[text_edit(6, 7, "x")]), text);
}

#[test]
fn file_edits_map_files_merge_join_and_conversions_behave_consistently() {
    let mut db = TestDb::new();
    let (_, id0) = db.add_java("class A { int x; }\n");
    let (_, id1) = db.add_java("class B { int y; }\n");

    let h0 = ContentHash::of("class A { int x; }\n");
    let h1 = ContentHash::of("class B { int y; }\n");

    // From<Vec<FileEdit>> and IntoIterator (borrowed & owned).
    let mut list = FileEdits::from(vec![
        FileEdit {
            file: id0,
            content_hash: h0,
            edits: vec![text_edit(14, 15, "a")],
        },
        FileEdit {
            file: id1,
            content_hash: h1,
            edits: vec![text_edit(14, 15, "b")],
        },
    ]);
    let borrowed_files: Vec<FileId> = (&list).into_iter().map(|fe| fe.file).collect();
    assert_eq!(borrowed_files, vec![id0, id1]);

    // join() on existing file with a different snapshot hash refuses the append
    // and leaves the original entry intact.
    let mismatched = list.join(FileEdit {
        file: id0,
        content_hash: ContentHash::of("different hash"),
        edits: vec![text_edit(0, 0, " ")],
    });
    assert_eq!(mismatched, Err(TransactionError::StaleContent(id0)));
    assert_eq!(list[0].content_hash, h0);
    assert_eq!(list[0].edits.len(), 1);

    // join() on existing file with the same snapshot hash returns Ok(true) and appends edits.
    let joined_existing = list
        .join(FileEdit {
            file: id0,
            content_hash: h0,
            edits: vec![text_edit(0, 0, " ")],
        })
        .expect("matching snapshot hash joins cleanly");
    assert!(joined_existing);
    assert_eq!(list[0].content_hash, h0);
    assert_eq!(list[0].edits.len(), 2);

    // join() on new file returns Ok(false) and appends entry.
    let id2 = FileId::new(42);
    let joined_new = list
        .join(FileEdit {
            file: id2,
            content_hash: h1,
            edits: vec![text_edit(0, 0, " ")],
        })
        .expect("new file appends cleanly");
    assert!(!joined_new);
    assert_eq!(list.len(), 3);

    // FromIterator collects entries in order; owned IntoIterator yields them back.
    let rebuilt: FileEdits = list.clone().into_iter().collect();
    assert_eq!(rebuilt, list);

    // map_files merging two distinct files to the same FileId leaves two entries,
    // which RefactoringTransaction::validate refuses!
    let mut tx = RefactoringTransaction::new("merged");
    tx.edit(db.db(), id0, range(14, 15), "a").unwrap();
    tx.edit(db.db(), id1, range(14, 15), "b").unwrap();
    tx.file_edits.map_files(|_| id0);
    assert_eq!(tx.file_edits.len(), 2);
    assert!(matches!(
        tx.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));
}

#[test]
fn placeholder_validation_checks_missing_file_missing_edit_mid_utf8_empty_span_and_cross_file() {
    let mut db = TestDb::new();
    let (_, id_a) = db.add_java("class A {} // ab\n");
    let (_, id_b) = db.add_java("class B {} // cd\n");

    // 1. Placeholder naming a file that has no edits in the transaction -> InvalidTarget.
    let mut no_file = RefactoringTransaction::new("p1");
    no_file.edit(db.db(), id_a, range(14, 16), "xy").unwrap();
    no_file.placeholder("opt", id_b, range(14, 16), range(0, 1));
    assert!(matches!(
        no_file.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // 2. Placeholder naming a non-existent edit range on an edited file -> InvalidTarget.
    let mut no_edit = RefactoringTransaction::new("p2");
    no_edit.edit(db.db(), id_a, range(14, 16), "xy").unwrap();
    no_edit.placeholder("opt", id_a, range(0, 5), range(0, 1));
    assert!(matches!(
        no_edit.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // 3. Mid-UTF8 span in multi-byte new_text ("Ω" is bytes 0..2) -> InvalidTarget.
    let mut mid_utf8 = RefactoringTransaction::new("p3");
    mid_utf8.edit(db.db(), id_a, range(14, 16), "Ωz").unwrap();
    mid_utf8.placeholder("opt", id_a, range(14, 16), range(0, 1));
    assert!(matches!(
        mid_utf8.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // 4. Empty span 0..0 on non-empty or empty new_text is accepted.
    let mut empty_span = RefactoringTransaction::new("p4");
    empty_span.edit(db.db(), id_a, range(14, 16), "").unwrap();
    empty_span.placeholder("opt", id_a, range(14, 16), range(0, 0));
    assert!(empty_span.validate(db.db()).is_ok());

    // 5. Same option across two files: equal values pass, unequal values fail.
    let mut cross_ok = RefactoringTransaction::new("p5");
    cross_ok.edit(db.db(), id_a, range(14, 16), "name").unwrap();
    cross_ok.edit(db.db(), id_b, range(14, 16), "name").unwrap();
    cross_ok.placeholder("id", id_a, range(14, 16), range(0, 4));
    cross_ok.placeholder("id", id_b, range(14, 16), range(0, 4));
    assert!(cross_ok.validate(db.db()).is_ok());

    let mut cross_bad = RefactoringTransaction::new("p6");
    cross_bad.edit(db.db(), id_a, range(14, 16), "one").unwrap();
    cross_bad.edit(db.db(), id_b, range(14, 16), "two").unwrap();
    cross_bad.placeholder("id", id_a, range(14, 16), range(0, 3));
    cross_bad.placeholder("id", id_b, range(14, 16), range(0, 3));
    assert!(matches!(
        cross_bad.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));
}

#[test]
fn file_validator_checks_missing_hash_original_errors_dedup_overlap_and_syntax_flag() {
    let mut db = TestDb::new();
    let clean_text = "class A { int x = 1; }\n";
    let broken_text = "class B { int x = ; int y = 2; }\n";
    let (_, clean_id) = db.add_java(clean_text);
    let (_, broken_id) = db.add_java(broken_text);

    // Missing file returns MissingFile.
    assert!(matches!(
        FileValidator::new(db.db(), FileId::new(88)),
        Err(TransactionError::MissingFile(f)) if f == FileId::new(88)
    ));

    // Clean file: content_hash matches, original_errors == 0.
    let clean_v = FileValidator::new(db.db(), clean_id).expect("clean validator");
    assert_eq!(clean_v.content_hash(), ContentHash::of(clean_text));
    assert_eq!(clean_v.original_errors(), 0);

    // Deduplicates identical edits and sorts them.
    let mut edits = vec![
        text_edit(18, 19, "2"),
        text_edit(14, 15, "z"),
        text_edit(14, 15, "z"),
    ];
    assert_eq!(clean_v.validate(&mut edits), Ok(()));
    assert_eq!(edits, vec![text_edit(14, 15, "z"), text_edit(18, 19, "2")]);

    // Touching insertions at the same offset with DIFFERENT new_text -> Overlap.
    let mut touching = vec![text_edit(0, 0, "/*a*/"), text_edit(0, 0, "/*b*/")];
    assert!(matches!(
        clean_v.validate(&mut touching),
        Err(TransactionError::Overlap { file, .. }) if file == clean_id
    ));

    // Out-of-bounds edit -> StaleContent.
    let mut oob = vec![text_edit(50, 55, "x")];
    assert_eq!(
        clean_v.validate(&mut oob),
        Err(TransactionError::StaleContent(clean_id))
    );

    // Syntax-breaking edit rejected by validate(), allowed by validate_with_syntax(false).
    let mut break_edits = vec![text_edit(18, 20, "")];
    assert_eq!(
        clean_v.validate(&mut break_edits),
        Err(TransactionError::BreaksSyntax(clean_id))
    );
    assert_eq!(
        clean_v.validate_with_syntax(&mut break_edits, false),
        Ok(())
    );

    // File with pre-existing syntax error: edits keeping error count <= original_errors pass!
    let broken_v = FileValidator::new(db.db(), broken_id).expect("broken validator");
    assert!(broken_v.original_errors() > 0);
    let y_pos = broken_text.find("y = 2").unwrap() as u32;
    let mut safe_in_broken = vec![text_edit(y_pos, y_pos + 1, "z")];
    assert_eq!(broken_v.validate(&mut safe_in_broken), Ok(()));

    // Adding a NEW syntax error on top of pre-existing errors is refused.
    let mut worse = vec![text_edit(y_pos + 4, y_pos + 5, "(")];
    assert_eq!(
        broken_v.validate(&mut worse),
        Err(TransactionError::BreaksSyntax(broken_id))
    );
}
