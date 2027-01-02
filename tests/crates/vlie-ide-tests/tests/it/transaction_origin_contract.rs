// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_test_mocks::TestDb;

use rowan::TextSize;
use std::path::Path;
use vlie_ide_edit::transaction::*;
use vlie_ide_symbol_queries::archive::LibraryDocument;

#[test]
fn admit_refuses_the_extracted_copy_of_a_library_document() {
    let root = Path::new("/cache/vlie/library");
    let copy = "/cache/vlie/library/00/java/util/Map.java";
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at(copy, "interface Map {}", Language::Java);
    let (_, written) = db.add_file_at("/w/src/A.java", "class A {}", Language::Java);
    db.seal_workspace();
    let mut edit = RefactoringTransaction::new("edit");
    edit.insert(db.db(), file, TextSize::from(0), " ").unwrap();
    let mut delete = RefactoringTransaction::new("delete");
    delete.deletes.push(file);
    let mut moved = RefactoringTransaction::new("move");
    moved.move_file(file, "Other.java");
    let mut create = RefactoringTransaction::new("create");
    create
        .creates
        .push((copy.into(), "interface Map {}".into()));
    for tx in [edit, delete, moved, create] {
        assert_eq!(
            admit_with_root(db.db(), &tx, root),
            Err(AdmitError::NotWritten {
                path: copy.into(),
                origin: RefusedOrigin::Library,
            }),
            "{}",
            tx.label
        );
    }
    let mut tx = RefactoringTransaction::new("edit");
    tx.insert(db.db(), written, TextSize::from(0), " ").unwrap();
    assert_eq!(admit_with_root(db.db(), &tx, root), Ok(()));
}

#[test]
fn a_source_document_is_library_and_a_rendered_stub_is_decompiled() {
    let document = |from_source| LibraryDocument {
        archive: "00".into(),
        binary_name: "p/Box".into(),
        language: Language::Java,
        text: "class Box {}".into(),
        from_source,
    };
    assert_eq!(
        library_origin(Some(&document(true))),
        RefusedOrigin::Library
    );
    assert_eq!(
        library_origin(Some(&document(false))),
        RefusedOrigin::Decompiled
    );
    assert_eq!(library_origin(None), RefusedOrigin::Library);
}
