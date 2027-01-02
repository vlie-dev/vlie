// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;

use async_lsp::ErrorCode;
use gen_lsp_types::{DocumentChange, Edit};
use rowan::TextRange;
use rustc_hash::FxHashMap;
use serde_json::json;
use vlie_core::{ContentHash, FileId, Language};
use vlie_ide_declaration_rendering::library::{LibraryDocument, document_archive};
use vlie_ide_edit::transaction::{
    AdmitError, FileEdit, RefactoringTransaction, RefusedOrigin, TextEdit, TransactionError,
    admit_with_root,
};
use vlie_lsp_editor_state::library_documents::library_uris;
use vlie_lsp_protocol::convert::Converter;
use vlie_lsp_protocol::position::Encoding;
use vlie_lsp_protocol::uri;
use vlie_lsp_protocol::uri_mapper::{OpenDocument, UriMapper};
use vlie_lsp_session::edits::{
    EditContext, WorkspaceEditConverter, text_edits, to_workspace_edit, transaction_error,
};
use vlie_salsa::{JarEntry, VfsChange, apply_vfs_changes};
use vlie_vfs::{FileLanguage, Vfs};

#[test]
fn edit_context_versions_every_compilation_view() {
    for (extension, language, file_language) in [
        ("java", Language::Java, FileLanguage::Java),
        ("kt", Language::Kotlin, FileLanguage::Kotlin),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("A.{extension}"));
        let mut state = crate::support::state::closed_state();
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
                TextRange::new(3.into(), 7.into()),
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
            json!({"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 4}})
        );
    }
}

#[test]
fn changes_fallback_merges_edits_for_same_uri() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A.java");
    let text = "class A { int x; int y; }";
    let mut state = crate::support::state::closed_state();
    let primary = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
    let view = state.workspace.vfs.add_view(primary);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[primary, view].map(|id| {
            VfsChange::create(
                id,
                Arc::from(text),
                Language::Java,
                vlie_core::logical_path(&path),
                salsa::Durability::LOW,
            )
        }),
    );

    let mut transaction = RefactoringTransaction::new("Merge edits");
    let x_start = text.find('x').unwrap() as u32;
    let y_start = text.find('y').unwrap() as u32;
    transaction
        .edit(
            &state.workspace.db,
            primary,
            TextRange::new(x_start.into(), (x_start + 1).into()),
            "a",
        )
        .unwrap();
    transaction
        .edit(
            &state.workspace.db,
            view,
            TextRange::new(y_start.into(), (y_start + 1).into()),
            "b",
        )
        .unwrap();

    let context = vlie_lsp_session::server::edit_context(&state);
    assert!(!context.uses_document_changes());
    let edit = to_workspace_edit(&state.workspace.db, &transaction, &context).unwrap();
    assert!(edit.document_changes.is_none());
    let edits = &edit.changes.unwrap()[&uri::from_path(&path)];
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].new_text, "a");
    assert_eq!(edits[1].new_text, "b");
}

#[test]
fn unmapped_file_id_returns_internal_error_and_transaction_errors_map_codes() {
    let mut state = crate::support::state::closed_state();
    state.client().filter().set_client(json!({
        "workspace": {
            "workspaceEdit": {
                "documentChanges": true,
                "resourceOperations": ["create", "rename", "delete"]
            }
        }
    }));
    let unmapped = state
        .workspace
        .vfs
        .intern_file(Path::new("/w/Gone.java"), FileLanguage::Java);
    let cx = vlie_lsp_session::server::edit_context(&state);

    let orphan_edit = FileEdit {
        file: unmapped,
        content_hash: ContentHash::of("class Gone {}"),
        edits: vec![TextEdit {
            range: TextRange::new(0.into(), 5.into()),
            new_text: "final class".into(),
        }],
    };
    let uris = state.uri_mapper();
    let mut converter = Converter::new(&state.workspace.db, &uris, Encoding::Utf16);
    let orphan_err = text_edits(&mut converter, &orphan_edit).unwrap_err();
    assert_eq!(orphan_err.code, ErrorCode::INTERNAL_ERROR);

    let mut tx_edit = RefactoringTransaction::new("Missing edit");
    tx_edit.file_edits.push(orphan_edit);
    let mut tx_move = RefactoringTransaction::new("Missing move");
    tx_move.move_file(unmapped, "Other.java");
    let mut tx_del = RefactoringTransaction::new("Missing delete");
    tx_del.deletes.push(unmapped);
    for tx in [&tx_edit, &tx_move, &tx_del] {
        assert_eq!(
            to_workspace_edit(&state.workspace.db, tx, &cx)
                .unwrap_err()
                .code,
            ErrorCode::INTERNAL_ERROR
        );
    }

    // StaleContent -> CONTENT_MODIFIED; other TransactionError variants -> REQUEST_FAILED.
    assert_eq!(
        transaction_error(TransactionError::StaleContent(unmapped)).code,
        ErrorCode::CONTENT_MODIFIED
    );
    for failure in [
        TransactionError::MissingFile(unmapped),
        TransactionError::BreaksSyntax(unmapped),
        TransactionError::InvalidTarget("/bad".into()),
        TransactionError::Overlap {
            file: unmapped,
            first: TextRange::up_to(2.into()),
            second: TextRange::up_to(3.into()),
        },
        TransactionError::InvalidOption {
            key: "name".into(),
            reason: "empty".into(),
        },
    ] {
        assert_eq!(transaction_error(failure).code, ErrorCode::REQUEST_FAILED);
    }
}

#[test]
fn library_file_edits_are_refused_and_unwritable_library_uris_return_internal_error() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let lib_root = root.join("extracted");
    let archive = document_archive(&JarEntry::jdk_companion("rt.jar".into(), [9; 16]));
    let extracted_lib = lib_root.join(&archive).join("java/lang/String.java");

    let mut state = crate::support::state::closed_state();
    state.library_root = lib_root.clone();
    let lib_id = state
        .workspace
        .vfs
        .intern_file(&extracted_lib, FileLanguage::Java);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::create(
            lib_id,
            Arc::from("package java.lang;\npublic final class String {}\n"),
            Language::Java,
            vlie_core::logical_path(&extracted_lib),
            salsa::Durability::HIGH,
        )],
    );

    let mut tx = RefactoringTransaction::new("Mutate library copy");
    tx.edit(
        &state.workspace.db,
        lib_id,
        TextRange::new(0.into(), 7.into()),
        "/*lib*/package",
    )
    .unwrap();
    assert!(matches!(
        admit_with_root(&state.workspace.db, &tx, &lib_root),
        Err(AdmitError::NotWritten {
            origin: RefusedOrigin::Library,
            ..
        })
    ));

    let mut create_in_lib = RefactoringTransaction::new("Create in library root");
    create_in_lib.creates.push((
        vlie_core::logical_path(&lib_root.join(&archive).join("p/New.kt")).to_string(),
        "package p\nclass New\n".to_owned(),
    ));
    assert!(matches!(
        admit_with_root(&state.workspace.db, &create_in_lib, &lib_root),
        Err(AdmitError::NotWritten {
            origin: RefusedOrigin::Library,
            ..
        })
    ));

    let unmapped = FileId::new(999);
    let mut missing_tx = RefactoringTransaction::new("Missing admit");
    missing_tx.deletes.push(unmapped);
    assert_eq!(
        admit_with_root(&state.workspace.db, &missing_tx, &lib_root),
        Err(AdmitError::MissingFile(unmapped))
    );

    let doc = LibraryDocument {
        archive,
        binary_name: "pkg/Sample".to_owned(),
        language: Language::Kotlin,
        text: Arc::from("package pkg\nclass Sample\n"),
        from_source: true,
    };
    let virtual_mapper = UriMapper::new(
        FxHashMap::default(),
        Vec::new(),
        library_uris(true, lib_root),
        Vfs::canonical_path,
    );
    let mut virtual_conv = Converter::new(&state.workspace.db, &virtual_mapper, Encoding::Utf16);
    let loc = virtual_conv
        .library_range(&doc, TextRange::new(18.into(), 24.into()))
        .unwrap()
        .unwrap();
    assert!(loc.uri.0.starts_with("vlie-lib:///") && loc.range.start.line == 1);

    let blocked_root = root.join("blocked-file");
    std::fs::write(&blocked_root, "not a directory").unwrap();
    let broken_mapper = UriMapper::new(
        FxHashMap::default(),
        Vec::new(),
        library_uris(false, blocked_root),
        Vfs::canonical_path,
    );
    let mut broken_conv = Converter::new(&state.workspace.db, &broken_mapper, Encoding::Utf16);
    let err = broken_conv
        .library_range(&doc, TextRange::new(18.into(), 24.into()))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::INTERNAL_ERROR);
}

#[test]
fn multi_file_edits_with_supplementary_chars_convert_in_utf8_utf16_and_utf32() {
    let dir = tempfile::tempdir().unwrap();
    let (java_path, kt_path, empty_path) = (
        dir.path().join("Multi.java"),
        dir.path().join("Peer.kt"),
        dir.path().join("Empty.java"),
    );
    let java_text = "class Multi {\n    /* 😀🚀 */ int target;\n}\n";
    let kt_text = "/* 🎉 */ val name = 1\n";
    let j_start = java_text.find("target").unwrap() as u32;
    let k_start = kt_text.find("name").unwrap() as u32;

    for (encoding, emoji_units) in [
        (Encoding::Utf8, 4u32),
        (Encoding::Utf16, 2u32),
        (Encoding::Utf32, 1u32),
    ] {
        let mut state = crate::support::state::closed_state();
        state.client().filter().set_client(json!({
            "workspace": {"workspaceEdit": {"documentChanges": true}}
        }));
        state.encoding = encoding;

        let j_primary = state
            .workspace
            .vfs
            .intern_file(&java_path, FileLanguage::Java);
        let j_view = state.workspace.vfs.add_view(j_primary);
        let k_file = state
            .workspace
            .vfs
            .intern_file(&kt_path, FileLanguage::Kotlin);
        let empty_file = state
            .workspace
            .vfs
            .intern_file(&empty_path, FileLanguage::Java);
        state.open.insert(
            java_path.clone(),
            OpenDocument {
                file: j_primary,
                version: 11,
            },
        );
        apply_vfs_changes(
            &mut state.workspace.db,
            &[
                VfsChange::create(
                    j_view,
                    Arc::from(java_text),
                    Language::Java,
                    vlie_core::logical_path(&java_path),
                    salsa::Durability::LOW,
                ),
                VfsChange::create(
                    k_file,
                    Arc::from(kt_text),
                    Language::Kotlin,
                    vlie_core::logical_path(&kt_path),
                    salsa::Durability::MEDIUM,
                ),
                VfsChange::create(
                    empty_file,
                    Arc::from("class Empty {}\n"),
                    Language::Java,
                    vlie_core::logical_path(&empty_path),
                    salsa::Durability::MEDIUM,
                ),
            ],
        );

        let mut tx = RefactoringTransaction::new("Multi-file emoji rename");
        tx.edit(
            &state.workspace.db,
            j_view,
            TextRange::new(j_start.into(), (j_start + 6).into()),
            "renamed",
        )
        .unwrap();
        tx.edit(
            &state.workspace.db,
            k_file,
            TextRange::new(k_start.into(), (k_start + 4).into()),
            "updated",
        )
        .unwrap();
        tx.file_edits.push(FileEdit {
            file: empty_file,
            content_hash: ContentHash::of("class Empty {}\n"),
            edits: Vec::new(),
        });

        let cx = vlie_lsp_session::server::edit_context(&state);
        let mut batch_converter = WorkspaceEditConverter::new(&state.workspace.db, &cx);
        let doc_changes = batch_converter
            .convert(&tx)
            .unwrap()
            .document_changes
            .unwrap();
        assert_eq!(doc_changes.len(), 2, "{encoding:?}");

        let DocumentChange::TextDocumentEdit(java_doc) = &doc_changes[0] else {
            panic!("expected TextDocumentEdit");
        };
        assert_eq!(java_doc.text_document.version, Some(11));
        let Edit::TextEdit(java_te) = &java_doc.edits[0] else {
            panic!("expected TextEdit");
        };
        let expected_j_col = 7 + 2 * emoji_units + 8;
        assert_eq!(java_te.range.start.line, 1);
        assert_eq!(java_te.range.start.character, expected_j_col);
        assert_eq!(java_te.range.end.character, expected_j_col + 6);

        let DocumentChange::TextDocumentEdit(kt_doc) = &doc_changes[1] else {
            panic!("expected TextDocumentEdit");
        };
        assert_eq!(kt_doc.text_document.version, None);
        let Edit::TextEdit(kt_te) = &kt_doc.edits[0] else {
            panic!("expected TextEdit");
        };
        let expected_k_col = 3 + emoji_units + 8;
        assert_eq!(kt_te.range.start.line, 0);
        assert_eq!(kt_te.range.start.character, expected_k_col);
        assert_eq!(kt_te.range.end.character, expected_k_col + 4);
    }
}

#[test]
fn resource_operation_capabilities_gate_create_delete_rename_and_legacy_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (move_path, del_path, new_path) = (
        root.join("OldName.java"),
        root.join("Obsolete.kt"),
        root.join("Created.kt"),
    );

    let setup_state = |capabilities: serde_json::Value| {
        let mut state = crate::support::state::closed_state();
        state.client().filter().set_client(capabilities);
        let move_id = state
            .workspace
            .vfs
            .intern_file(&move_path, FileLanguage::Java);
        let del_id = state
            .workspace
            .vfs
            .intern_file(&del_path, FileLanguage::Kotlin);
        let root_id = state
            .workspace
            .vfs
            .intern_file(Path::new("/"), FileLanguage::Java);
        apply_vfs_changes(
            &mut state.workspace.db,
            &[
                VfsChange::create(
                    move_id,
                    Arc::from("class OldName {}\n"),
                    Language::Java,
                    vlie_core::logical_path(&move_path),
                    salsa::Durability::MEDIUM,
                ),
                VfsChange::create(
                    del_id,
                    Arc::from("class Obsolete\n"),
                    Language::Kotlin,
                    vlie_core::logical_path(&del_path),
                    salsa::Durability::MEDIUM,
                ),
                VfsChange::create(
                    root_id,
                    Arc::from("class Root {}\n"),
                    Language::Java,
                    "/".into(),
                    salsa::Durability::MEDIUM,
                ),
            ],
        );
        (state, move_id, del_id, root_id)
    };

    let rename_only = json!({
        "workspace": {
            "workspaceEdit": {"documentChanges": true, "resourceOperations": ["rename"]}
        }
    });
    for caps in [json!({}), rename_only] {
        let (state, _, del_id, _) = setup_state(caps);
        let cx = vlie_lsp_session::server::edit_context(&state);

        let mut create_tx = RefactoringTransaction::new("Create file");
        create_tx.creates.push((
            vlie_core::logical_path(&new_path).to_string(),
            "class Created\n".to_owned(),
        ));
        assert_eq!(
            to_workspace_edit(&state.workspace.db, &create_tx, &cx)
                .unwrap_err()
                .code,
            ErrorCode::REQUEST_FAILED
        );

        let mut del_tx = RefactoringTransaction::new("Delete file");
        del_tx.deletes.push(del_id);
        assert_eq!(
            to_workspace_edit(&state.workspace.db, &del_tx, &cx)
                .unwrap_err()
                .code,
            ErrorCode::REQUEST_FAILED
        );
    }

    // Full resource operation support emits CreateFile, TextDocumentEdit, RenameFile, DeleteFile.
    let (full_state, move_id, del_id, root_id) = setup_state(json!({
        "workspace": {
            "workspaceEdit": {
                "documentChanges": true,
                "resourceOperations": ["create", "rename", "delete"]
            }
        }
    }));
    let full_cx = vlie_lsp_session::server::edit_context(&full_state);
    let mut full_tx = RefactoringTransaction::new("Full refactoring");
    full_tx.creates.push((
        vlie_core::logical_path(&new_path).to_string(),
        "class Created\n".to_owned(),
    ));
    full_tx
        .edit(
            &full_state.workspace.db,
            move_id,
            TextRange::new(6.into(), 13.into()),
            "NewName",
        )
        .unwrap();
    full_tx.move_file(move_id, "NewName.java");
    full_tx.deletes.push(del_id);

    let converted = to_workspace_edit(&full_state.workspace.db, &full_tx, &full_cx).unwrap();
    assert!(converted.changes.is_none());
    let ops = converted.document_changes.unwrap();
    assert_eq!(ops.len(), 5);
    let move_uri = uri::from_path(&move_path);
    assert!(matches!(&ops[0], DocumentChange::CreateFile(c) if c.uri == uri::from_path(&new_path)));
    assert!(matches!(
        &ops[1],
        DocumentChange::TextDocumentEdit(e) if e.text_document.version.is_none()
    ));
    assert!(matches!(
        &ops[2],
        DocumentChange::TextDocumentEdit(e)
            if e.text_document.text_document_identifier.uri == move_uri
    ));
    assert!(matches!(
        &ops[3],
        DocumentChange::RenameFile(r)
            if r.old_uri == move_uri && r.new_uri == uri::from_path(&root.join("NewName.java"))
    ));
    assert!(matches!(&ops[4], DocumentChange::DeleteFile(d) if d.uri == uri::from_path(&del_path)));

    let mut bad_move = RefactoringTransaction::new("Move root");
    bad_move.move_file(root_id, "Impossible.java");
    assert_eq!(
        to_workspace_edit(&full_state.workspace.db, &bad_move, &full_cx)
            .unwrap_err()
            .code,
        ErrorCode::REQUEST_FAILED
    );

    let legacy_rename = json!({
        "workspace": {
            "workspaceEdit": {"documentChanges": false, "resourceOperations": ["rename"]}
        }
    });
    for (caps, uses_doc_changes) in [
        (
            json!({"workspace": {"workspaceEdit": {"documentChanges": true}}}),
            true,
        ),
        (legacy_rename, false),
    ] {
        let (state, move_id, _, _) = setup_state(caps);
        let cx = vlie_lsp_session::server::edit_context(&state);
        assert_eq!(cx.uses_document_changes(), uses_doc_changes);
        let mut rename_tx = RefactoringTransaction::new("Class rename fallback");
        rename_tx
            .edit(
                &state.workspace.db,
                move_id,
                TextRange::new(6.into(), 13.into()),
                "NewName",
            )
            .unwrap();
        rename_tx.move_file(move_id, "NewName.java");
        let edit = to_workspace_edit(&state.workspace.db, &rename_tx, &cx).unwrap();
        if uses_doc_changes {
            let docs = edit.document_changes.unwrap();
            assert_eq!(docs.len(), 1);
            assert!(matches!(&docs[0], DocumentChange::TextDocumentEdit(_)));
        } else {
            assert!(edit.document_changes.is_none());
            assert_eq!(edit.changes.unwrap()[&move_uri][0].new_text, "NewName");
        }
    }
}

#[test]
fn snippet_placeholders_preserve_escaped_stops_when_supported_and_downgrade_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Snippet.java");
    let source = "class Snippet {\n    void run() {\n        int x = 1;\n    }\n}\n";

    let build_tx = |db: &vlie_salsa::VlieDatabase, file: FileId| {
        let start = source.find("int x = 1;").unwrap() as u32;
        let edit_range = TextRange::new(start.into(), (start + 10).into());
        let replacement = "String $v = \"a\\}b\"; /* $end */";
        let mut tx = RefactoringTransaction::new("Extract variable with placeholders");
        tx.edit(db, file, edit_range, replacement).unwrap();
        let name_start = replacement.find("$v").unwrap() as u32;
        let val_start = replacement.find("a\\}b").unwrap() as u32;
        tx.placeholder(
            "varName",
            file,
            edit_range,
            TextRange::new(name_start.into(), (name_start + 2).into()),
        );
        tx.placeholder(
            "initVal",
            file,
            edit_range,
            TextRange::new(val_start.into(), (val_start + 4).into()),
        );
        tx.validate_with_syntax(db, false).unwrap()
    };

    for (doc_changes, snippet_support, expect_snippet) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        let mut state = crate::support::state::closed_state();
        state.client().filter().set_client(json!({
            "workspace": {
                "workspaceEdit": {
                    "documentChanges": doc_changes,
                    "snippetEditSupport": snippet_support
                }
            }
        }));
        let file = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::create(
                file,
                Arc::from(source),
                Language::Java,
                vlie_core::logical_path(&path),
                salsa::Durability::LOW,
            )],
        );
        let tx = build_tx(&state.workspace.db, file);
        let cx: EditContext = vlie_lsp_session::server::edit_context(&state)
            .with_placeholders(vec!["varName".into(), "initVal".into()]);
        let ws_edit = to_workspace_edit(&state.workspace.db, &tx, &cx).unwrap();

        if expect_snippet {
            let docs = ws_edit.document_changes.unwrap();
            let DocumentChange::TextDocumentEdit(doc_edit) = &docs[0] else {
                panic!("expected TextDocumentEdit");
            };
            let Edit::SnippetTextEdit(snippet_edit) = &doc_edit.edits[0] else {
                panic!("expected SnippetTextEdit");
            };
            assert_eq!(
                snippet_edit.snippet.value,
                "String ${1:\\$v} = \"${2:a\\\\\\}b}\"; /* \\$end */"
            );
        } else if doc_changes {
            let docs = ws_edit.document_changes.unwrap();
            let DocumentChange::TextDocumentEdit(doc_edit) = &docs[0] else {
                panic!("expected TextDocumentEdit");
            };
            let Edit::TextEdit(plain) = &doc_edit.edits[0] else {
                panic!("expected plain TextEdit downgrade");
            };
            assert_eq!(plain.new_text, "String $v = \"a\\}b\"; /* $end */");
        } else {
            let map = ws_edit.changes.unwrap();
            let expected_plain = "String $v = \"a\\}b\"; /* $end */";
            assert_eq!(map[&uri::from_path(&path)][0].new_text, expected_plain);
        }
    }
}
