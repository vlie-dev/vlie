// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_test_mocks::TestDb;

use rowan::TextRange;
use vlie_core::Language;
use vlie_ide_edit::formatting::ImportLayout;
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_rename::file_moves::*;
use vlie_ide_rename::rename::RenameError;

/// REQ-9866: equivalent changes from two compilation views use one physical
/// file edit, and duplicate move entries do not duplicate replacements.
#[test]
fn shared_source_move_coalesces_views() {
    for (language, path, text) in [
        (Language::Java, "src/p/A.java", "package p;\nclass A {}\n"),
        (Language::Kotlin, "src/p/A.kt", "package p\nclass A\n"),
    ] {
        let mut db = TestDb::new();
        let (first, file_id) = db.add_file_at(path, text, language);
        let (view, view_id) = db.add_file_at(path, text, language);
        db.seal_workspace();
        assert_eq!(
            vlie_salsa::physical_views(db.db(), view_id).as_ref(),
            [file_id, view_id]
        );
        let first = FileMove {
            file: first,
            package: PackageName::for_source(db.db(), first, "q"),
            stem: None,
        };
        let second = FileMove {
            file: view,
            ..first.clone()
        };
        let conflicting = FileMove {
            package: PackageName::for_source(db.db(), view, "r"),
            ..second.clone()
        };
        assert!(
            moved_files(db.db(), &[first.clone(), conflicting], &|_| {
                ImportLayout::default()
            })
            .is_err()
        );
        let transaction = moved_files(db.db(), &[first.clone(), first, second], &|_| {
            ImportLayout::default()
        })
        .unwrap();
        assert_eq!(transaction.file_edits.len(), 1);
        assert_eq!(transaction.file_edits[0].edits.len(), 1);
        assert_eq!(transaction.file_edits[0].edits[0].new_text, "q");

        let range = TextRange::new(8.into(), 9.into());
        let edits = [
            (file_id, vec![(range, "q".to_owned())]),
            (view_id, vec![(range, "r".to_owned())]),
        ]
        .into_iter()
        .collect();
        assert!(matches!(
            physical_transaction(db.db(), edits),
            Err(RenameError::Edit(TransactionError::Overlap { .. }))
        ));
    }
}

/// Independent replacements on one physical source combine, while
/// offsets from a view of different text must never be applied.
#[test]
fn file_moves_merge_disjoint_and_refuse_stale_views() {
    let mut db = TestDb::new();
    let text = "class A { int x; int y; }";
    let (source, primary) = db.add_file_at("A.java", text, Language::Java);
    let (_, secondary) = db.add_file_at("A.java", text, Language::Java);
    let (_, different) = db.add_file_at("B.java", "class B { int z; }", Language::Java);
    let (_, stale) = db.add_file_at("B.java", "class B {}", Language::Java);
    db.seal_workspace();
    let offset = |name| {
        let at = TextSize::from(text.find(name).unwrap() as u32);
        TextRange::at(at, 1.into())
    };
    let merged = physical_transaction(
        db.db(),
        [
            (primary, vec![(offset("x"), "first".to_owned())]),
            (secondary, vec![(offset("y"), "second".to_owned())]),
        ]
        .into_iter()
        .collect(),
    )
    .unwrap();
    assert_eq!(merged.file_edits.len(), 1);
    assert_eq!(
        vlie_ide_edit::transaction::apply(source.content(db.db()), &merged.file_edits[0].edits),
        "class A { int first; int second; }"
    );
    assert!(matches!(physical_transaction(db.db(), [
        (different, vec![(TextRange::new(6.into(), 7.into()), "C".to_owned())]),
    ].into_iter().collect()), Err(RenameError::Edit(TransactionError::StaleContent(id))) if id == stale));
}
