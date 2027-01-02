// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use salsa::Durability;
use text_size::{TextRange, TextSize};
use vlie_core::{Undecodable, UndecodableSequence};
use vlie_parse_queries::TextEdit;
use vlie_parse_queries::queries::{edit_open_document, full_cst};
use vlie_salsa::{Db, FileId, Language, SourceFile, VfsChange, apply_vfs_changes};
use vlie_test_mocks::database_with_validation_count;

#[salsa::tracked(returns(copy))]
fn parses_without_errors(db: &dyn Db, file: SourceFile) -> bool {
    full_cst(db, file).errors.is_empty()
}

#[test]
fn successive_ranged_edits_keep_unrelated_disk_memos_on_the_fast_path() {
    for (language, text) in [
        (Language::Java, "class A { int n = 1; } // �"),
        (Language::Kotlin, "class A { val n = 1 } // �"),
    ] {
        let validated = Arc::new(AtomicUsize::new(0));
        let mut db = database_with_validation_count(validated.clone());
        let saved = FileId::new(1);
        let open = FileId::new(2);
        let create = |id| {
            VfsChange::create(
                id,
                Arc::from(text),
                language,
                smol_str::SmolStr::default(),
                Durability::MEDIUM,
            )
        };
        let undecodable = Arc::new(Undecodable {
            encoding: smol_str::SmolStr::new("UTF-8"),
            sequences: Box::new([UndecodableSequence {
                offset: text.find('�').unwrap() as u32,
                bytes: Box::new([0xFF]),
            }]),
        });
        apply_vfs_changes(
            &mut db,
            &[
                create(saved),
                create(open).decoded_from_disk(Some(undecodable)),
            ],
        );
        let saved = db.lookup_file(saved).unwrap();
        let open = db.lookup_file(open).unwrap();
        let range = TextRange::at(
            TextSize::try_from(text.find('1').unwrap()).unwrap(),
            1.into(),
        );

        edit_open_document(&mut db, open, &TextEdit::new(range, "2"));
        assert!(open.undecodable(&db).is_none());
        assert!(parses_without_errors(&db, saved));

        edit_open_document(&mut db, open, &TextEdit::new(range, "3"));
        let before = validated.load(Ordering::Relaxed);
        assert!(parses_without_errors(&db, saved));
        assert_eq!(
            validated.load(Ordering::Relaxed) - before,
            1,
            "{language:?}: Salsa should verify the outer memo without visiting the saved parse"
        );
    }
}
