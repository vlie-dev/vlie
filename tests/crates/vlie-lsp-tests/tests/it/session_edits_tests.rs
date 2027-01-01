// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_session::server::ServerState;
use vlie_lsp_protocol::uri;
use vlie_lsp_protocol::edits::to_workspace_edit;
use vlie_lsp_protocol::position::Encoding;
use vlie_lsp_protocol::uri_mapper::OpenDocument;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_vfs::FileLanguage;

#[test]
fn edit_context_versions_every_compilation_view() {
    use serde_json::json;
    use std::sync::Arc;
    use vlie_salsa::{VfsChange, apply_vfs_changes};

    for (extension, language, file_language) in [
        ("java", vlie_core::Language::Java, FileLanguage::Java),
        ("kt", vlie_core::Language::Kotlin, FileLanguage::Kotlin),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("A.{extension}"));
        let mut state = ServerState::for_test();
        state.client().filter().set_client(json!({
            "workspace": {"workspaceEdit": {"documentChanges": true}}
        }));
        state.encoding = Encoding::Utf32;
        let file = state.workspace.vfs.intern_file(&path, file_language);
        let view = state.workspace.vfs.add_view(file);
        state
            .open
            .insert(path.clone(), OpenDocument { file, version: 7 });
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::create(
                view,
                Arc::from("// 😀\nclass A {}"),
                language,
                vlie_core::logical_path(&path),
                salsa::Durability::LOW,
            )],
        );
        let mut transaction = RefactoringTransaction::new("Change comment");
        transaction
            .edit(
                &state.workspace.db,
                view,
                rowan::TextRange::new(3.into(), 7.into()),
                "x",
            )
            .unwrap();
        let context = vlie_lsp_session::server::edit_context(&state);
        let edit = to_workspace_edit(&state.workspace.db, &transaction, &context).unwrap();
        let edit = serde_json::to_value(edit).unwrap();
        let change = &edit["documentChanges"][0];
        assert_eq!(change["textDocument"]["uri"], uri::from_path(&path).0);
        assert_eq!(change["textDocument"]["version"], 7);
        assert_eq!(
            change["edits"][0]["range"],
            json!({
                "start": {"line": 0, "character": 3},
                "end": {"line": 0, "character": 4}
            })
        );
    }
}

#[test]
fn changes_fallback_merges_edits_for_same_uri() {
    use std::sync::Arc;
    use vlie_salsa::{VfsChange, apply_vfs_changes};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A.java");
    let text = "class A { int x; int y; }";
    let mut state = ServerState::for_test();
    let primary = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
    let view = state.workspace.vfs.add_view(primary);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[
            VfsChange::create(
                primary,
                Arc::from(text),
                vlie_core::Language::Java,
                vlie_core::logical_path(&path),
                salsa::Durability::LOW,
            ),
            VfsChange::create(
                view,
                Arc::from(text),
                vlie_core::Language::Java,
                vlie_core::logical_path(&path),
                salsa::Durability::LOW,
            ),
        ],
    );

    let mut transaction = RefactoringTransaction::new("Merge edits");
    let x_start = text.find('x').unwrap() as u32;
    let y_start = text.find('y').unwrap() as u32;
    transaction
        .edit(
            &state.workspace.db,
            primary,
            rowan::TextRange::new(x_start.into(), (x_start + 1).into()),
            "a",
        )
        .unwrap();
    transaction
        .edit(
            &state.workspace.db,
            view,
            rowan::TextRange::new(y_start.into(), (y_start + 1).into()),
            "b",
        )
        .unwrap();

    let context = vlie_lsp_session::server::edit_context(&state);
    assert!(!context.uses_document_changes());
    let edit = to_workspace_edit(&state.workspace.db, &transaction, &context).unwrap();
    assert!(edit.document_changes.is_none());
    let expected_uri = uri::from_path(&path);
    let edits = &edit.changes.unwrap()[&expected_uri];
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].new_text, "a");
    assert_eq!(edits[1].new_text, "b");
}
