// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure formatting of generated source text.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_parse_queries::ParseMode;
pub use vlie_formatter::{FormatOptions, line_ending, with_line_ending};
pub use vlie_formatter::imports::ImportLayout;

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
