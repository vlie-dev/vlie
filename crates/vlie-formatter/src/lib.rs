// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free document-IR formatter and language-agnostic Wadler-Lindig
//! printer for Java and Kotlin (`SPC-0340`).
//!
//! `vlie-formatter` operates strictly outside Salsa (`SPC-0110`): callers pass
//! either raw source text (via [`format_source`]) or an already-parsed
//! [`SyntaxNode`] (via [`format_node_with_source`], [`format_range`], and
//! [`line_indentation`]). Language-specific frontends lower the Java or Kotlin
//! CST into a [`ir::FormatElement`] intermediate representation with lossless
//! comment attachment (`REQ-1421`, `REQ-8203`) and verbatim `ERROR`/literal
//! preservation (`REQ-1422`), and the language-agnostic printer in [`printer`]
//! handles line breaking (`REQ-8207`), indentation, [`ir::FormatElement::BestFitting`]
//! selection (`REQ-8217`), and [`ir::FormatElement::LineSuffix`] flushing.
//!
//! # Testing
//!
//! Formatter output is tested by the fixture pairs in `tests/fixtures/`: a
//! source file and its `.gold`, which `UPDATE_EXPECT=1` writes. A Rust test
//! holds only what a file can't show.
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Formatting is idempotent. | a pure data structure or algorithm | REQ-1420 | `tests/it/formatting.rs::fixtures_match_their_golds` |
//! | Where lines break never changes the code, at any line width. | a pure data structure or algorithm | REQ-1420, REQ-8207 | `tests/it/formatting.rs::fixtures_keep_their_code_at_every_width` |
//! | Whitespace between tokens never decides what the output says. | a property over generated input | REQ-1420 | `tests/it/properties.rs::other_whitespace_between_tokens_keeps_the_code` |
//! | Generated Java programs keep their tokens, comments and tree. | a property over generated input | REQ-1420, REQ-1421 | `tests/it/properties.rs::java_formatting_is_idempotent_and_preserves_comments` |
//! | Generated Kotlin programs keep their tokens, comments and tree. | a property over generated input | REQ-1420, REQ-1421 | `tests/it/properties.rs::kotlin_formatting_is_idempotent_and_preserves_comments` |
//! | A comment at any Java token boundary stays, in order. | a property over generated input | REQ-1421, REQ-8203 | `tests/it/properties.rs::a_comment_at_any_java_token_boundary_survives` |
//! | A comment at any Kotlin token boundary stays, in order. | a property over generated input | REQ-1421, REQ-8203 | `tests/it/properties.rs::a_comment_at_any_kotlin_token_boundary_survives` |
//! | A comment attaches to its nearest meaningful node. | a pure data structure or algorithm | REQ-8203 | `comments::tests::comments_attach_to_what_they_describe` |
//! | An inline comment before closing punctuation belongs to what the punctuation closes. | a pure data structure or algorithm | REQ-8203 | `comments::tests::inline_comments_attach_inside_their_punctuation` |
//! | A comment inside a verbatim region is never attached. | a pure data structure or algorithm | REQ-1422 | `comments::tests::comments_inside_verbatim_regions_stay_unattached` |
//! | A node's trimmed range holds no trivia. | a pure data structure or algorithm | REQ-8203 | `comments::tests::trimmed_ranges_hold_no_trivia` |
//! | A Java `ERROR` region prints byte-identical. | a property over generated input | REQ-1422 | `tests/it/properties.rs::java_error_regions_are_preserved_verbatim` |
//! | A Kotlin `ERROR` region prints byte-identical. | a property over generated input | REQ-1422 | `tests/it/properties.rs::kotlin_error_regions_are_preserved_verbatim` |
//! | An unfinished Java file loses nothing. | a property over generated input | REQ-1421, REQ-1422 | `tests/it/properties.rs::an_unfinished_java_file_keeps_its_code` |
//! | An unfinished Kotlin file loses nothing. | a property over generated input | REQ-1421, REQ-1422 | `tests/it/properties.rs::an_unfinished_kotlin_file_keeps_its_code` |
//! | A region beside the block of a lambda prints each comment once. | a pure data structure or algorithm | REQ-1421 | `tests/it/formatting.rs::a_region_beside_the_block_of_a_lambda_prints_each_comment_once` |
//! | A file that ends inside a comment or literal gets no line break there. | a pure data structure or algorithm | REQ-1421, REQ-1422 | `tests/it/formatting.rs::a_file_that_ends_inside_a_token_gets_no_final_line_break` |
//! | Two source texts never join into another token. | a pure data structure or algorithm | REQ-1420 | `tests/it/printer.rs::texts_that_would_join_get_a_space` |
//! | A group breaks when it exceeds the line width. | a pure data structure or algorithm | REQ-8207 | `tests/it/printer.rs::group_breaks_when_exceeding_line_width` |
//! | A best-fitting element prints its flattest layout that fits. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::best_fitting_picks_flattest_fitting_variant` |
//! | A queued line comment prints before the next line break and at the end of the file. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::line_suffix_flushes_before_next_hard_break_and_eof` |
//! | A trailing block comment counts in the line and forces no break. | a pure data structure or algorithm | REQ-1420 | `tests/it/printer.rs::an_inline_suffix_counts_in_the_line_and_forces_no_break` |
//! | The source map follows the source order. | a pure data structure or algorithm | REQ-1424 | `tests/it/formatting.rs::source_map_follows_source_order_across_deferred_comments` |
//! | Deep nesting never overflows the stack. | a pure data structure or algorithm | REQ-9889 | `tests/it/formatting.rs::deep_nesting_formats_without_overflowing_the_stack` |
//! | A Java range edit stays in its statement. | a pure data structure or algorithm | REQ-1424, REQ-8206 | `tests/it/range.rs::java_range_fixture_matches_gold` |
//! | A Kotlin range edit stays in its statement. | a pure data structure or algorithm | REQ-1424, REQ-8206 | `tests/it/range.rs::kotlin_range_fixture_matches_gold` |
//! | A range request at any token keeps the code of the file. | a property over generated input | REQ-1421, REQ-1424 | `tests/it/range.rs::a_request_at_any_token_keeps_the_code` |
//! | A range request in broken code stays in the broken region. | a pure data structure or algorithm | REQ-1422, REQ-1424 | `tests/it/range.rs::a_request_in_a_broken_region_stays_in_the_region` |
//! | A line's target indentation is the formatter's. | a pure data structure or algorithm | REQ-9860 | `tests/it/range.rs::line_indentation_matches_formatter_indent_for_java_and_kotlin` |
//! | A spliced region takes the formatter's layout on the file's indentation. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::a_replaced_region_is_laid_out_on_the_files_indentation` |
//! | A splice inside verbatim text has no edit. | a pure data structure or algorithm | REQ-1422, REQ-8359 | `tests/it/splice.rs::a_region_inside_verbatim_text_gives_no_edit` |
//! | A blank line in a spliced region gets no indentation. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::a_blank_line_in_a_region_gets_no_indentation` |
//! | A splice range that is no range of the text has no edit. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::a_region_that_is_no_range_of_the_text_gives_no_edit` |
//! | Java static imports sort last, or first where the setting says so. | a pure data structure or algorithm | REQ-3313, REQ-9934 | `imports::tests::java_statics_can_sort_before_the_type_imports` |
//! | Kotlin alias imports sort by path, or last where the setting says so. | a pure data structure or algorithm | REQ-3313 | `imports::tests::kotlin_aliases_can_sort_into_a_trailing_section` |
//! | Another language is an error that names it. | an error path that no source file can reach | — | `tests/it/formatting.rs::other_languages_are_an_error` |

#[cfg(test)]
use vlie_test_support as _;

pub mod comments;
mod cst;
pub mod imports;
pub mod ir;
mod java;
mod kotlin;
pub mod printer;
pub mod range;
pub mod splice;

use text_size::{TextRange, TextSize};
use thiserror::Error;
use vlie_common::Language;
use vlie_parser::{ParseMode, SyntaxNode};

pub use range::{format_range, line_indentation};
pub use vlie_common::IndentStyle;

/// Formatting options controlling indentation and line breaking (`REQ-8208`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FormatOptions {
    /// Whether indentation uses spaces or tabs.
    pub indent_style: IndentStyle,
    /// Number of columns per indentation level (default: `4`).
    pub indent_width: u8,
    /// Maximum target line width in columns (default: `120`).
    pub line_width: u16,
    /// Trim trailing whitespace in layout trivia.
    pub trim_trailing_whitespace: bool,
    /// Insert a final newline in a nonempty complete document.
    pub insert_final_newline: bool,
    /// Trim extra newlines at the end of a complete document.
    pub trim_final_newlines: bool,
    /// How imports are ordered and grouped.
    pub imports: imports::ImportLayout,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            indent_style: IndentStyle::Spaces,
            indent_width: 4,
            line_width: 120,
            trim_trailing_whitespace: true,
            insert_final_newline: true,
            trim_final_newlines: true,
            imports: imports::ImportLayout::default(),
        }
    }
}

impl FormatOptions {
    /// Builds options from the three layout settings.
    #[must_use]
    pub const fn new(indent_style: IndentStyle, indent_width: u8, line_width: u16) -> Self {
        Self {
            indent_style,
            indent_width,
            line_width,
            trim_trailing_whitespace: true,
            insert_final_newline: true,
            trim_final_newlines: true,
            imports: imports::ImportLayout::new(
                vlie_common::StaticImports::Last,
                vlie_common::AliasImports::Sorted,
            ),
        }
    }

    /// Sets the whole-document whitespace policy.
    #[must_use]
    pub const fn with_whitespace(
        mut self,
        trim_trailing_whitespace: bool,
        insert_final_newline: bool,
        trim_final_newlines: bool,
    ) -> Self {
        self.trim_trailing_whitespace = trim_trailing_whitespace;
        self.insert_final_newline = insert_final_newline;
        self.trim_final_newlines = trim_final_newlines;
        self
    }

    /// Returns these options with `imports` as the import layout.
    #[must_use]
    pub const fn with_imports(mut self, imports: imports::ImportLayout) -> Self {
        self.imports = imports;
        self
    }
}

/// One correspondence point between an original source byte offset and a
/// formatted output byte offset, emitted by [`printer::print`] for range
/// slicing (`REQ-1424`, `REQ-8206`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceMapEntry {
    /// Byte offset in the original source text.
    pub source_offset: TextSize,
    /// Byte offset in [`Printed::code`].
    pub output_offset: TextSize,
}

/// Output of printing a [`ir::FormatElement`] tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Printed {
    /// Formatted UTF-8 source text.
    pub code: String,
    /// Start and end points for each emitted source span in source order.
    /// Output offsets can go backwards when a line suffix prints late.
    pub source_map: Vec<SourceMapEntry>,
}

impl Printed {
    /// The mapped texts in source order. No two overlap.
    fn spans(&self) -> &[[SourceMapEntry; 2]] {
        self.source_map.as_chunks::<2>().0
    }
}

/// The spans whose text lies in `range` of `source`, by index. `None` when
/// part of the text there has no span of its own, as inside a verbatim region:
/// an edit made from the others would delete it.
fn spans_covering(
    source: &str,
    spans: &[[SourceMapEntry; 2]],
    range: TextRange,
) -> Option<std::ops::Range<usize>> {
    let blank = |from: TextSize, to: TextSize| {
        source
            .get(usize::from(from)..usize::from(to))
            .is_some_and(|gap| gap.trim_ascii().is_empty())
    };
    let first = spans.partition_point(|[start, _]| start.source_offset < range.start());
    let after = spans.partition_point(|[_, end]| end.source_offset <= range.end());
    let mut covered = range.start();
    for [start, end] in spans.get(first..after)? {
        if !blank(covered, start.source_offset) {
            return None;
        }
        covered = end.source_offset;
    }
    blank(covered, range.end()).then_some(first..after)
}

/// A single byte-range replacement produced by formatting.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextEdit {
    /// Byte range in the original source text replaced by [`Self::new_text`].
    pub range: TextRange,
    /// Replacement text.
    pub new_text: String,
}

/// Errors returned when formatting cannot run for the requested input.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FormatError {
    /// Formatting is not supported for this language.
    #[error("Vlie formats Java and Kotlin files, not {0:?}")]
    UnsupportedLanguage(Language),
}

/// Formats the already-parsed CST root node of `source` into formatted text
/// plus a source map.
///
/// # Errors
///
/// Returns [`FormatError::UnsupportedLanguage`] for languages other than
/// Java, Kotlin and Kotlin scripts.
pub fn format_node_with_source(
    root: &SyntaxNode,
    source: &str,
    language: Language,
    options: &FormatOptions,
) -> Result<Printed, FormatError> {
    let comments = comments::Comments::from_root(root);
    let mut printed = format_with_comments(root, source, language, options, &comments)?;
    if !printed.code.is_empty() && !cst::ends_open(root, language) {
        apply_whitespace(source, &mut printed, options);
    }
    Ok(printed)
}

/// Preserve layout trivia only at corresponding printed line endings.
/// Mapped text (including literals, comments and recovery regions) is owned
/// by the frontend and remains byte-identical.
fn apply_whitespace(source: &str, printed: &mut Printed, options: &FormatOptions) {
    if !options.trim_trailing_whitespace {
        let mut insertions = Vec::new();
        for [_, end] in printed.spans() {
            let at = usize::from(end.output_offset);
            let tail = &source[usize::from(end.source_offset)..];
            let whitespace = &tail[..tail.len() - tail.trim_start_matches([' ', '\t']).len()];
            let rest = &tail[whitespace.len()..];
            if !whitespace.is_empty()
                && (rest.is_empty() || rest.starts_with(['\r', '\n']))
                && (at == printed.code.len() || printed.code[at..].starts_with('\n'))
            {
                insertions.push((at, whitespace));
            }
        }
        insertions.sort_unstable_by_key(|(at, _)| *at);
        insertions.dedup_by_key(|(at, _)| *at);
        if !insertions.is_empty() {
            let mut code = String::new();
            let mut from = 0;
            let mut shifts = Vec::new();
            for (at, whitespace) in insertions {
                code.push_str(&printed.code[from..at]);
                code.push_str(whitespace);
                shifts.push((at, code.len() - at));
                from = at;
            }
            code.push_str(&printed.code[from..]);
            for entry in &mut printed.source_map {
                let at = usize::from(entry.output_offset);
                let before = shifts.partition_point(|(offset, _)| *offset < at);
                if let Some((_, shift)) = before.checked_sub(1).and_then(|index| shifts.get(index)) {
                    entry.output_offset += TextSize::try_from(*shift).expect("formatted text fits in a TextSize");
                }
            }
            printed.code = code;
        }
    }

    if options.insert_final_newline && options.trim_final_newlines {
        return;
    }
    // The source map bounds the text that may be changed at EOF.
    let mapped_end = printed.source_map.iter()
        .map(|entry| usize::from(entry.output_offset))
        .max().unwrap_or(0);
    let source_end = printed.source_map.iter()
        .map(|entry| usize::from(entry.source_offset))
        .max().unwrap_or(0);
    let source_newlines = source[source_end..].bytes().filter(|byte| *byte == b'\n').count();
    let output_newlines = printed.code[mapped_end..].bytes().filter(|byte| *byte == b'\n').count();
    let mut desired = if options.trim_final_newlines { source_newlines.min(1) } else { source_newlines };
    if options.insert_final_newline && !printed.code.is_empty() {
        desired = desired.max(1);
    }
    // A mapped verbatim region may already end with a newline.
    if printed.code[..mapped_end].ends_with('\n') {
        desired = desired.saturating_sub(1);
    }
    if desired < output_newlines {
        printed.code.truncate(printed.code.len() - (output_newlines - desired));
    } else {
        printed.code.extend(std::iter::repeat_n('\n', desired - output_newlines));
    }
}

fn format_with_comments(
    root: &SyntaxNode,
    source: &str,
    language: Language,
    options: &FormatOptions,
    comments: &comments::Comments,
) -> Result<Printed, FormatError> {
    let frontend = match language {
        Language::Java => java::format_root,
        Language::Kotlin | Language::KotlinScript => kotlin::format_root,
        other => return Err(FormatError::UnsupportedLanguage(other)),
    };
    // Both parsers can wrap a leading byte order mark in a recovery node.
    // Keep it outside declaration spacing and retain its source span.
    let children = cst::significant_children(root, comments);
    let mut body = children.as_slice();
    let mut parts = Vec::new();
    if let Some((first, rest)) = body.split_first()
        && source.get(std::ops::Range::<usize>::from(first.text_range())) == Some("\u{feff}")
    {
        parts.push(ir::source_text("\u{feff}", first.text_range()));
        body = rest;
    }
    if body.is_empty() {
        if comments.has_dangling(root) {
            parts.extend(comments.format_dangling(root));
            parts.push(ir::hard_line());
        }
    } else {
        parts.push(frontend(body, source, comments));
    }
    let doc = ir::list(parts);
    if cst::ends_open(root, language) {
        return Ok(printer::print_fragment(&doc, options));
    }
    Ok(printer::print(&doc, options))
}

/// Parses and formats raw Java or Kotlin source text outside Salsa.
///
/// # Errors
///
/// Returns [`FormatError::UnsupportedLanguage`] for languages other than
/// Java, Kotlin and Kotlin scripts.
pub fn format_source(
    source: &str,
    language: Language,
    options: &FormatOptions,
) -> Result<Printed, FormatError> {
    format_source_at("", source, language, options)
}

/// Parses and formats raw source text of the file at `path`, outside Salsa.
///
/// `path` is the file's logical path or its name: a Java file named
/// `module-info.java` is read as a module descriptor, as the parse queries
/// read it, and every other path as an ordinary compilation unit.
///
/// # Errors
///
/// As [`format_source`].
pub fn format_source_at(
    path: &str,
    source: &str,
    language: Language,
    options: &FormatOptions,
) -> Result<Printed, FormatError> {
    if language != Language::Java && !language.is_kotlin() {
        return Err(FormatError::UnsupportedLanguage(language));
    }
    let root = vlie_parser::parse_text(path, source, language, ParseMode::Full).cst();
    format_node_with_source(&root, source, language, options)
}
