// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_salsa::TestDb;

use vlie_ide_symbol_queries::archive::LibraryDocument;
use vlie_ide_symbol_queries::document::SyntaxDocument;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_edit::formatting::{FormatOptions, format, format_range, normalize_generated_edit};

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
    let source =
        "class A {\n    void f() {\n        int   a=1;\n        int   b=2+3;\n    }\n}\n";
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

#[test]
fn normalizes_generated_code_action_edit_without_touching_neighbors() {
    let source = "package p;\nimport   java.util.List;\nclass A{int x=1;}\n";
    let start = source.find("import").unwrap();
    let end = source.find(";\nclass").unwrap() + 1;
    let (range, text) = normalize_generated_edit(
        source,
        TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32)),
        "import   java.util.Map;\nimport   java.util.List;".to_owned(),
        Language::Java,
        &FormatOptions::default(),
    );
    assert_eq!(
        range,
        TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32))
    );
    assert_eq!(text, "import java.util.Map;\nimport java.util.List;");
}

#[test]
fn normalizes_generated_imports_in_kotlin_scripts() {
    let source = "import java.util.List\n\nprintln(1)\n";
    let range = TextRange::up_to(TextSize::of("import java.util.List"));
    let (edit_range, text) = normalize_generated_edit(
        source,
        range,
        "import   java.util.Map\nimport   java.util.List".to_owned(),
        Language::KotlinScript,
        &FormatOptions::default(),
    );
    assert_eq!(edit_range, range);
    assert_eq!(text, "import java.util.Map\nimport java.util.List");
}

fn indented(width: u8) -> FormatOptions {
    FormatOptions::new(vlie_core::IndentStyle::Spaces, width, 100)
}

/// A generated member takes the indentation of the settings it is
/// given, in Java and Kotlin.
#[test]
fn normalizes_generated_edit_with_the_given_indentation() {
    let java = "class A {\n}\n";
    let kotlin = "class A {\n}\n";
    let cases = [
        (
            java,
            Language::Java,
            "void run() {\nint x = 1;\n}\n",
            [
                (2, "  void run() {\n    int x = 1;\n  }\n"),
                (4, "    void run() {\n        int x = 1;\n    }\n"),
            ],
        ),
        (
            kotlin,
            Language::Kotlin,
            "fun run() {\nval x = 1\n}\n",
            [
                (2, "  fun run() {\n    val x = 1\n  }\n"),
                (4, "    fun run() {\n        val x = 1\n    }\n"),
            ],
        ),
    ];
    for (source, language, generated, expected) in cases {
        let range = TextRange::empty(TextSize::of("class A {\n"));
        for (width, text) in expected {
            let (_, got) = normalize_generated_edit(
                source,
                range,
                generated.to_owned(),
                language,
                &indented(width),
            );
            assert_eq!(got, text, "{language:?} at {width}");
        }
    }
}
