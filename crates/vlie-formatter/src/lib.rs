// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free document-IR formatter and language-agnostic Wadler-Lindig
//! printer for Java and Kotlin (`SPC-0340`).
//!
//! `vlie-formatter` operates strictly outside Salsa (`SPC-0110`): callers pass
//! either raw source text (via [`format_source`]) or an already-parsed
//! [`SyntaxNode`] (via [`format_node`], [`format_range`], and
//! [`line_indentation`]). Language-specific frontends lower the Java or Kotlin
//! CST into a [`ir::FormatElement`] intermediate representation with lossless
//! comment attachment (`REQ-1421`, `REQ-8203`) and verbatim `ERROR`/literal
//! preservation (`REQ-1422`), and the language-agnostic printer in [`printer`]
//! handles line breaking (`REQ-8207`), indentation, [`ir::FormatElement::BestFitting`]
//! selection (`REQ-8217`), and [`ir::FormatElement::LineSuffix`] flushing.

pub mod comments;
mod cst;
pub mod imports;
pub mod ir;
mod java;
mod kotlin;
pub mod printer;
pub mod range;

use text_size::{TextRange, TextSize};
use thiserror::Error;
use vlie_common::Language;
use vlie_parser::{ParseMode, SyntaxNode};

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
    /// How imports are ordered and grouped.
    pub imports: imports::ImportLayout,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            indent_style: IndentStyle::Spaces,
            indent_width: 4,
            line_width: 120,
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
            imports: imports::ImportLayout::new(
                vlie_common::StaticImports::Last,
                vlie_common::AliasImports::Sorted,
            ),
        }
    }

    /// Returns these options with `imports` as the import layout.
    #[must_use]
    pub const fn with_imports(mut self, imports: imports::ImportLayout) -> Self {
        self.imports = imports;
        self
    }

    /// Returns one indentation unit (`"\t"` for tabs, or `indent_width` spaces).
    pub fn indent_unit(&self) -> String {
        match self.indent_style {
            IndentStyle::Tabs => "\t".to_owned(),
            IndentStyle::Spaces => " ".repeat(usize::from(self.indent_width.max(1))),
        }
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
    #[error("formatting is not supported for language {0:?}")]
    UnsupportedLanguage(Language),
}

/// Formats an already-parsed Java or Kotlin CST root node into formatted text
/// plus a source map.
///
/// # Errors
///
/// Returns [`FormatError::UnsupportedLanguage`] for languages other than
/// Java, Kotlin and Kotlin scripts.
pub fn format_node(
    root: &SyntaxNode,
    language: Language,
    options: &FormatOptions,
) -> Result<Printed, FormatError> {
    let source = root.to_string();
    format_node_with_source(root, &source, language, options)
}

/// Formats an already-parsed CST root node alongside its source text slice,
/// avoiding reconstructing the source string from `root`.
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
    format_with_comments(root, source, language, options, &comments)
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
    let children = cst::significant_children(root);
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
    // An unterminated block comment owns all bytes through EOF. Appending
    // the usual file terminator would change the comment itself.
    if comments.all().last().is_some_and(|comment| {
        comment.range.end() == root.text_range().end()
            && comment.kind != comments::CommentKind::Line
            && !comment
                .text
                .strip_prefix("/*")
                .is_some_and(|body| body.ends_with("*/"))
    }) {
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
    let green = match language {
        Language::Java => vlie_parser::parse_java_at(path, source, ParseMode::Full)
            .green()
            .clone(),
        Language::Kotlin | Language::KotlinScript => {
            vlie_parser::parse_kotlin(source, ParseMode::Full)
                .green()
                .clone()
        }
        other => return Err(FormatError::UnsupportedLanguage(other)),
    };
    let root = SyntaxNode::new_root(green);
    format_node_with_source(&root, source, language, options)
}

/// Formats the enclosing syntactic container covering `range` and returns a
/// single [`TextEdit`] scoped to that container, or `None` when the container
/// is already formatted (`REQ-1424`, `REQ-8206`).
///
/// # Errors
///
/// Returns [`FormatError::UnsupportedLanguage`] for languages other than
/// Java, Kotlin and Kotlin scripts.
pub fn format_range(
    root: &SyntaxNode,
    source: &str,
    range: TextRange,
    language: Language,
    options: &FormatOptions,
) -> Result<Option<TextEdit>, FormatError> {
    range::format_range(root, source, range, language, options)
}

/// Computes the formatter's target leading indentation string for the line
/// containing `offset` (`REQ-9860`, `REQ-9972`).
pub fn line_indentation(
    root: &SyntaxNode,
    source: &str,
    offset: TextSize,
    language: Language,
    options: &FormatOptions,
) -> Option<String> {
    range::line_indentation(root, source, offset, language, options)
}
