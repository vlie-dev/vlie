// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_salsa::TestDb;

use vlie_ide_symbol_queries::archive::LibraryDocument;
use vlie_ide_symbol_queries::document::SyntaxDocument;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_edit::formatting::{FormatOptions, format, format_range};

/// REQ-8751: `format` formats Java and Kotlin workspace documents and
/// returns `None` on already-formatted files.
#[test]
fn formats_workspace_documents_and_skips_clean_files() {
    let mut db = TestDb::new();
    let (java, _) = db.add_java("class A{int x=1+2;}\n");
    let (kotlin, _) = db.add_kotlin("class K{val x=1+2}\n");
    let opts = FormatOptions::default();

    let java_edit = format(db.db(), &SyntaxDocument::File(java), &opts)
        .expect("unformatted Java produces an edit");
    assert_eq!(java_edit.new_text, "class A {\n    int x = 1 + 2;\n}\n");

    let (clean_java, _) = db.add_java(&java_edit.new_text);
    assert_eq!(
        format(db.db(), &SyntaxDocument::File(clean_java), &opts),
        None
    );

    let kt_edit = format(db.db(), &SyntaxDocument::File(kotlin), &opts)
        .expect("unformatted Kotlin produces an edit");
    assert_eq!(kt_edit.new_text, "class K {\n    val x = 1 + 2\n}\n");

    let (clean_kt, _) = db.add_kotlin(&kt_edit.new_text);
    assert_eq!(
        format(db.db(), &SyntaxDocument::File(clean_kt), &opts),
        None
    );
}

/// REQ-8751, REQ-1424: `format_range` edits only the enclosing statement
/// container and leaves read-only library documents untouched.
#[test]
fn format_range_scopes_edits_and_skips_library_documents() {
    let source = "class A {\n    void f() {\n        int   a=1;\n        int   b=2+3;\n    }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(source);
    let at = source.find("b=2").unwrap();
    let range = TextRange::new(TextSize::from(at as u32), TextSize::from((at + 3) as u32));
    let edit = format_range(
        db.db(),
        &SyntaxDocument::File(file),
        range,
        &FormatOptions::default(),
    )
    .expect("target statement needs formatting");
    let mut out = source.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);
    assert!(out.contains("int   a=1;"), "{out}");
    assert!(out.contains("int b = 2 + 3;"), "{out}");

    let library = SyntaxDocument::Library(Arc::new(LibraryDocument {
        language: Language::Java,
        text: Arc::from("class Lib{int x=1;}\n"),
        from_source: false,
        binary_name: "p/Lib".into(),
        archive: "abc".into(),
    }));
    assert_eq!(format(db.db(), &library, &FormatOptions::default()), None);
    assert_eq!(
        format_range(
            db.db(),
            &library,
            TextRange::new(0.into(), 5.into()),
            &FormatOptions::default(),
        ),
        None
    );
}
