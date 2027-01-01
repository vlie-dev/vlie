// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Protocol-agnostic document and range formatting backed by `vlie-formatter`
//! (`SPC-0220`, `SPC-0340`, `REQ-8751`).
//!
//! Functions take a Salsa database snapshot, a [`SyntaxDocument`](vlie_ide_symbol_queries::document::SyntaxDocument), byte
//! ranges, and [`FormatOptions`](vlie_formatter::FormatOptions), returning plain [`TextEdit`](vlie_formatter::TextEdit) values with no
//! LSP or CLI types (`REQ-1225`, `REQ-1229`). Read-only library documents and
//! already-formatted documents return `None`.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_salsa::Db;

pub use vlie_formatter::imports::ImportLayout;
pub use vlie_formatter::{FormatError, FormatOptions, IndentStyle, TextEdit};
pub use vlie_formatter::{line_ending, with_line_ending};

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

pub use vlie_ide_source_generation::formatting::normalize_generated_edit;
