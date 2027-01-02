// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_core::{ContentHash, FileId};
use vlie_ide_edit::transaction::{FileEdit, RefactoringTransaction, TextEdit, TransactionError};
use vlie_script_execution::{edit_set::Primitive, merge::*};

#[test]
fn one_primitive_absorbs_only_contained_overlaps() {
    let edit = |start: u32, end: u32, text: &str| TextEdit {
        range: TextRange::new(start.into(), end.into()),
        new_text: text.into(),
    };
    let outer = edit(2, 8, "whole block");
    let before = edit(2, 2, "before");
    let after = edit(8, 8, "after");
    let edits = vec![
        edit(3, 5, "inside"),
        after.clone(),
        before.clone(),
        outer.clone(),
    ];
    assert_eq!(
        merge_one_primitive(edits).unwrap().file_edits[0].edits,
        vec![before, outer, after]
    );
}

fn merge_one_primitive(edits: Vec<TextEdit>) -> Result<RefactoringTransaction, String> {
    let text = "class A {}";
    let db = crate::support::workspace(&[("A.java", text)]);
    let run = crate::support::run(db.db(), vlie_script_execution::Limits::default());
    let mut tx = RefactoringTransaction::new("primitive");
    tx.file_edits = vec![FileEdit {
        file: FileId::new(0),
        content_hash: ContentHash::of(text),
        edits,
    }]
    .into();
    merge(
        &run,
        db.db(),
        vec![Primitive {
            name: "primitive".to_owned(),
            transaction: tx,
        }],
        &FxHashSet::default(),
        &FxHashSet::default(),
        MergeMode::Preview,
    )
}

#[test]
fn merge_groups_and_deduplicates_multiple_file_edits_within_one_primitive() {
    let text = "class A { int x = 1; int y = 2; }\n";
    let db = crate::support::workspace(&[("A.java", text)]);
    let file_id = FileId::new(0);
    let hash = ContentHash::of(text);
    let run = crate::support::run(db.db(), vlie_script_execution::Limits::default());
    let edit_x = TextEdit {
        range: TextRange::new(14.into(), 15.into()),
        new_text: "a".into(),
    };
    let edit_y = TextEdit {
        range: TextRange::new(25.into(), 26.into()),
        new_text: "b".into(),
    };
    let mut tx = RefactoringTransaction::new("multi-view");
    tx.file_edits = vec![
        FileEdit {
            file: file_id,
            content_hash: hash,
            edits: vec![edit_x.clone()],
        },
        FileEdit {
            file: file_id,
            content_hash: hash,
            edits: vec![edit_x, edit_y],
        },
    ]
    .into();
    let merged = merge(
        &run,
        db.db(),
        vec![Primitive {
            name: "rename".to_owned(),
            transaction: tx,
        }],
        &FxHashSet::default(),
        &FxHashSet::default(),
        MergeMode::Preview,
    )
    .unwrap();
    assert_eq!(merged.file_edits.len(), 1);
    assert_eq!(merged.file_edits[0].edits.len(), 2);
}

#[test]
fn merge_rejects_overlaps_across_primitives_and_keeps_disjoint_edits() {
    use vlie_ide_edit::transaction::apply;
    use vlie_script_execution::Limits;

    let db = crate::support::workspace(&[("A.java", "class A { int x; int y; }")]);
    let file = FileId::new(0);
    let run = crate::support::run(db.db(), Limits::default());
    let primitive = |name: &str, start: u32, end: u32, new: &str| {
        let mut tx = RefactoringTransaction::new(name);
        tx.edit(db.db(), file, TextRange::new(start.into(), end.into()), new)
            .unwrap();
        Primitive {
            name: name.to_owned(),
            transaction: tx,
        }
    };
    let merge_with = |primitives| {
        merge(
            &run,
            db.db(),
            primitives,
            &FxHashSet::default(),
            &FxHashSet::default(),
            MergeMode::Preview,
        )
    };
    let error = merge_with(vec![
        primitive("first", 14, 15, "a"),
        primitive("second", 14, 15, "b"),
    ])
    .unwrap_err();
    assert_eq!(
        error,
        "edits overlap: first and second both change A.java:1"
    );
    let merged = merge_with(vec![
        primitive("first", 14, 15, "a"),
        primitive("second", 21, 22, "b"),
    ])
    .unwrap();
    assert_eq!(
        apply("class A { int x; int y; }", &merged.file_edits[0].edits),
        "class A { int a; int b; }"
    );
}

#[test]
fn merge_keeps_equal_and_crossing_ranges_for_overlap_validation() {
    let edit = |a: u32, b: u32, new: &str| TextEdit {
        range: TextRange::new(a.into(), b.into()),
        new_text: new.into(),
    };
    let first = edit(2u32, 8u32, "a");
    let equal = edit(2u32, 8u32, "b");
    let crossing = edit(7u32, 9u32, "c");
    let overlap = "edits overlap: primitive and primitive both change A.java:1";
    assert_eq!(
        merge_one_primitive(vec![first.clone(), equal]).unwrap_err(),
        overlap
    );
    assert_eq!(
        merge_one_primitive(vec![first.clone(), crossing]).unwrap_err(),
        overlap
    );
    let contained = edit(3u32, 4u32, "inner");
    assert_eq!(
        merge_one_primitive(vec![first.clone(), contained])
            .unwrap()
            .file_edits[0]
            .edits,
        [first]
    );
}

#[test]
fn crlf_conversion_is_idempotent_and_preserves_other_characters() {
    for (text, expected) in [
        ("", ""),
        ("\n", "\r\n"),
        ("a\r\nb\nc\r", "a\r\nb\r\nc\r"),
        ("λ\n🙂", "λ\r\n🙂"),
    ] {
        assert_eq!(match_line_endings(text, false), text);
        assert_eq!(match_line_endings(text, true), expected);
        assert_eq!(match_line_endings(expected, true), expected);
    }
}

#[test]
fn merge_rejects_stale_hashes_within_and_across_primitives_before_losing_provenance() {
    let original = "class A { int x; int y; }";
    let db = crate::support::workspace(&[("A.java", original)]);
    let file = FileId::new(0);
    let run = crate::support::run(db.db(), vlie_script_execution::Limits::default());
    let entry = |hash, start: u32, new: &str| FileEdit {
        file,
        content_hash: hash,
        edits: vec![TextEdit {
            range: TextRange::new(start.into(), (start + 1).into()),
            new_text: new.into(),
        }],
    };
    let current = ContentHash::of(original);
    let stale = ContentHash::of("class A { int x; int z; }");
    let make = |name: &str, entries: Vec<FileEdit>| {
        let mut tx = RefactoringTransaction::new(name);
        tx.file_edits = entries.into();
        Primitive {
            name: name.to_owned(),
            transaction: tx,
        }
    };
    let merge_with = |primitives| {
        merge(
            &run,
            db.db(),
            primitives,
            &FxHashSet::default(),
            &FxHashSet::default(),
            MergeMode::Preview,
        )
    };
    let reason = "a file changed since the edit was computed";
    assert_eq!(
        group_file_edits(vec![entry(current, 14, "a"), entry(stale, 21, "b")].into()),
        Err(TransactionError::StaleContent(file)),
    );
    let grouped =
        group_file_edits(vec![entry(current, 14, "a"), entry(current, 21, "b")].into()).unwrap();
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[0].edits.len(), 2);
    let within = vec![make(
        "views",
        vec![entry(current, 14, "a"), entry(stale, 21, "b")],
    )];
    assert_eq!(merge_with(within), Err(reason.to_owned()));
    let across = vec![
        make("first", vec![entry(current, 14, "a")]),
        make("second", vec![entry(stale, 21, "b")]),
    ];
    assert_eq!(merge_with(across), Err(reason.to_owned()));
    let same = vec![make(
        "views",
        vec![entry(current, 14, "a"), entry(current, 21, "b")],
    )];
    let admitted = merge_with(same).unwrap();
    assert_eq!(
        vlie_ide_edit::transaction::apply(original, &admitted.file_edits[0].edits),
        "class A { int a; int b; }"
    );
}
