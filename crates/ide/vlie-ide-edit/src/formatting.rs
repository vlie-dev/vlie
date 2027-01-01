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
use vlie_core::Language;
use vlie_parse_queries::ParseMode;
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

/// Normalizes a generated code-action replacement through `vlie-formatter`
/// scoped to the inserted/replaced span so generated edits follow the
/// formatter's spacing and indentation without touching unrelated lines
/// (`SPC-0370`, `SPC-0340`). The lines end as those of `new_text` do.
pub fn normalize_generated_edit(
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

    let root = vlie_parse_queries::parse_text("", &patched, language, ParseMode::Full).cst();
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
