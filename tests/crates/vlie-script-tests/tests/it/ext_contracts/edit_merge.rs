// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use rowan::TextRange;
    use rustc_hash::FxHashSet;
    use vlie_core::FileId;
    use vlie_ide_edit::transaction::{FileEdit, RefactoringTransaction, TextEdit};
    use vlie_salsa::VlieDatabase;
    use vlie_script_execution::{edit_set::Primitive, merge::*, run::Run};

    #[test]
    fn one_primitive_absorbs_only_contained_overlaps() {
        let edit = |start: u32, end: u32, text: &str| TextEdit {
            range: TextRange::new(start.into(), end.into()),
            new_text: text.into(),
        };
        let outer = edit(2, 8, "whole block");
        let before = edit(2, 2, "before");
        let after = edit(8, 8, "after");
        let mut edits = vec![
            edit(3, 5, "inside"),
            after.clone(),
            before.clone(),
            outer.clone(),
        ];
        absorb_contained(&mut edits);
        assert_eq!(edits, vec![outer, before, after]);
    }

    #[test]
    fn merge_groups_and_deduplicates_multiple_file_edits_within_one_primitive() {
        use std::sync::Arc;
        use vlie_core::{ContentHash, Language};
        use vlie_salsa::TestDb;
        use vlie_script_execution::Limits;
        use vlie_script_execution::snapshot::{Analysis, CodeActionMode, Snapshot};

        struct Noop;
        impl Analysis for Noop {
            fn diagnostics(
                &self,
                _: &VlieDatabase,
                _: &[FileId],
                _: CodeActionMode,
            ) -> Option<Vec<serde_json::Value>> {
                Some(Vec::new())
            }
        }

        let mut db = TestDb::new();
        let text = "class A { int x = 1; int y = 2; }\n";
        let (_, file_id) = db.add_file_at("/w/A.java", text, Language::Java);
        db.seal_workspace();
        let hash = ContentHash::of(text);
        let run = Run::new(
            Snapshot {
                db: db.db().clone(),
                root: "/w".into(),
                analysis: Arc::new(Noop),
                scripts: vlie_script_api::packaged_scripts(Vec::new),
            },
            vlie_extension_starlark::Stability::Experimental,
            Limits::default(),
            false,
            None,
            None,
        );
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
}
