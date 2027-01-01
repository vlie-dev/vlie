// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Protocol-agnostic document and range formatting backed by `vlie-formatter`
//! (`SPC-0220`, `SPC-0340`, `REQ-8751`).
//!
//! Functions take a Salsa database snapshot, a [`SyntaxDocument`], byte
//! ranges, and [`FormatOptions`], returning plain [`TextEdit`] values with no
//! LSP or CLI types (`REQ-1225`, `REQ-1229`). Read-only library documents and
//! already-formatted documents return `None`.

use rowan::{TextRange, TextSize};
use vlie_common::Language;
use vlie_parser::ParseMode;
use vlie_salsa::Db;

pub use vlie_formatter::imports::ImportLayout;
pub use vlie_formatter::{FormatError, FormatOptions, IndentStyle, TextEdit};
pub(crate) use vlie_formatter::{line_ending, with_line_ending};

use crate::document::SyntaxDocument;

/// Format raw source after applying staged text edits.
///
/// # Errors
/// Returns [`FormatError::UnsupportedLanguage`] for unsupported languages.
pub fn format_text(
    path: &str,
    text: &str,
    language: Language,
    options: &FormatOptions,
) -> Result<String, FormatError> {
    vlie_formatter::format_source_at(path, text, language, options).map(|printed| printed.code)
}

/// Formats the entire `document` according to `options`, returning a single
/// whole-document [`TextEdit`] when the output differs from the current text,
/// or `None` for read-only library documents and already-formatted files
/// (`REQ-8751`).
pub fn format(db: &dyn Db, document: &SyntaxDocument, options: &FormatOptions) -> Option<TextEdit> {
    if matches!(document, SyntaxDocument::Library(_)) {
        return None;
    }
    let root = document.root(db);
    let text = document.text(db);
    let language = document.language(db);
    let printed = vlie_formatter::format_node_with_source(&root, &text, language, options).ok()?;
    if printed.code == text.as_ref() {
        return None;
    }
    Some(TextEdit {
        range: TextRange::up_to(TextSize::of(text.as_ref())),
        new_text: printed.code,
    })
}

/// Formats the enclosing syntactic container covering `range` inside
/// `document`, returning a single scoped [`TextEdit`] or `None` for read-only
/// library documents and already-formatted ranges (`REQ-1424`, `REQ-8206`,
/// `REQ-8751`).
pub fn format_range(
    db: &dyn Db,
    document: &SyntaxDocument,
    range: TextRange,
    options: &FormatOptions,
) -> Option<TextEdit> {
    if matches!(document, SyntaxDocument::Library(_)) {
        return None;
    }
    let root = document.root(db);
    let text = document.text(db);
    let language = document.language(db);
    vlie_formatter::format_range(&root, &text, range, language, options)
        .ok()
        .flatten()
}

/// Formats all selections in a writable document, returning disjoint edits
/// in source order. Library documents produce no edits.
pub fn format_ranges(
    db: &dyn Db,
    document: &SyntaxDocument,
    ranges: &[TextRange],
    options: &FormatOptions,
) -> Vec<TextEdit> {
    if matches!(document, SyntaxDocument::Library(_)) {
        return Vec::new();
    }
    vlie_formatter::range::format_ranges(
        &document.root(db),
        &document.text(db),
        ranges,
        document.language(db),
        options,
    )
    .unwrap_or_default()
}

/// Normalizes a generated code-action replacement through `vlie-formatter`
/// scoped to the inserted/replaced span so generated edits follow the
/// formatter's spacing and indentation without touching unrelated lines
/// (`SPC-0370`, `SPC-0340`). The lines end as those of `new_text` do.
pub(crate) fn normalize_generated_edit(
    source: &str,
    range: TextRange,
    new_text: String,
    language: Language,
    options: &FormatOptions,
) -> (TextRange, String) {
    if new_text.trim().is_empty()
        || !matches!(
            language,
            Language::Java | Language::Kotlin | Language::KotlinScript
        )
    {
        return (range, new_text);
    }
    let start = usize::from(range.start());
    let end = usize::from(range.end());
    let (Some(prefix), Some(suffix)) = (source.get(..start), source.get(end..)) else {
        return (range, new_text);
    };

    let mut patched = String::with_capacity(prefix.len() + new_text.len() + suffix.len());
    patched.push_str(prefix);
    patched.push_str(&new_text);
    patched.push_str(suffix);

    let root = vlie_parser::parse_text("", &patched, language, ParseMode::Full).cst();
    let Some(patched_end) = TextSize::try_from(start + new_text.len()).ok() else {
        return (range, new_text);
    };
    let patched_range = TextRange::new(range.start(), patched_end);

    let Ok(Some(norm)) =
        vlie_formatter::format_range(&root, &patched, patched_range, language, options)
    else {
        return (range, new_text);
    };

    // Apply normalization only when the normalized range stays within the
    // generated replacement so untouched lines outside the action stay intact.
    if norm.range.start() < patched_range.start() || norm.range.end() > patched_range.end() {
        return (range, new_text);
    }
    let rel_start = usize::from(norm.range.start() - patched_range.start());
    let rel_end = usize::from(norm.range.end() - patched_range.start());
    if !new_text.is_char_boundary(rel_start) || !new_text.is_char_boundary(rel_end) {
        return (range, new_text);
    }
    let formatted = with_line_ending(norm.new_text, line_ending(&new_text));
    let mut normalized = new_text;
    normalized.replace_range(rel_start..rel_end, &formatted);
    (range, normalized)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vlie_salsa::TestDb;

    use crate::library::LibraryDocument;

    use super::*;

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
        FormatOptions::new(vlie_common::IndentStyle::Spaces, width, 100)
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
}
