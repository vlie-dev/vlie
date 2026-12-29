// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language-agnostic document intermediate representation (`FormatElement`).
//!
//! Frontends lower a concrete syntax tree into a tree of [`FormatElement`]
//! nodes describing spacing, grouping, indentation, alternative layouts,
//! trailing line suffixes, and verbatim regions. The printer in
//! [`crate::printer`] renders that IR without knowing any source language.

use std::mem::size_of;
use std::sync::Arc;

use smol_str::SmolStr;
use text_size::TextRange;

/// How a [`FormatElement::Line`] prints in flat and break modes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LineMode {
    /// Prints nothing in flat mode and a newline plus indentation in break mode.
    Soft,
    /// Prints a single space in flat mode and a newline plus indentation in
    /// break mode.
    SoftOrSpace,
    /// Always prints a newline plus indentation and forces enclosing groups
    /// to break.
    Hard,
    /// Always prints a blank line (two newlines) plus indentation and forces
    /// enclosing groups to break.
    Empty,
}

/// A Biome-style document IR node consumed by the language-agnostic printer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FormatElement {
    /// Static punctuation or keyword text not tied to a single source range.
    StaticText(&'static str),
    /// Token or comment text copied from the source tree with its original byte
    /// range for source-map tracking.
    SourceText {
        /// The token or comment text.
        text: SmolStr,
        /// Byte range of this text in the original source file.
        range: TextRange,
    },
    /// A single ASCII space (`' '`) suppressed right before a line break.
    Space,
    /// A conditional or unconditional line break.
    Line(LineMode),
    /// A unit that prints flat when it fits within remaining line width and
    /// breaks otherwise (`REQ-8207`).
    Group {
        /// The grouped content.
        content: Box<FormatElement>,
        /// When `true`, forces the group into break mode even if flat width
        /// fits.
        expand: bool,
    },
    /// Increases the indentation level by one for every line break inside its
    /// content.
    Indent(Box<FormatElement>),
    /// Alternative layouts ordered from most flat to least flat (`REQ-8217`).
    /// The printer selects the first variant that fits, falling back to the
    /// last variant in break mode.
    /// Sharing the alternatives keeps nested choices linear in size when
    /// multiple parent layouts include the same argument.
    BestFitting(Arc<[FormatElement]>),
    /// Content deferred until immediately before the next hard/empty line break
    /// or end of file (used for trailing end-of-line comments).
    LineSuffix {
        /// The deferred content.
        content: Box<FormatElement>,
        /// Whether the content could also stand inside the line, as a block
        /// comment can. Its width counts, and it doesn't force a break. A line
        /// comment may pass the line width, and always ends its line.
        inline: bool,
    },
    /// Forces any queued [`FormatElement::LineSuffix`] elements to flush before
    /// continuing on a new line; a no-op when no line suffix is pending.
    LineSuffixBoundary,
    /// Drops the space or line break before the next text (used after a token
    /// that would take the break in).
    NoBreak,
    /// Source text reproduced byte-for-byte without reflowing internal
    /// whitespace or indentation (used for `ERROR` subtrees and multi-line
    /// literals, `REQ-1422`).
    Verbatim {
        /// Verbatim text slice from the original source.
        text: SmolStr,
        /// Original byte range in the source file.
        range: TextRange,
    },
    /// An ordered sequence of child elements.
    List(Vec<FormatElement>),
}

// Pin IR node size so formatting trees stay compact in memory.
const _: () = assert!(size_of::<FormatElement>() <= 48);

/// Builds a [`FormatElement::StaticText`].
pub const fn static_text(text: &'static str) -> FormatElement {
    FormatElement::StaticText(text)
}

/// Builds a [`FormatElement::SourceText`].
pub fn source_text(text: impl Into<SmolStr>, range: TextRange) -> FormatElement {
    FormatElement::SourceText {
        text: text.into(),
        range,
    }
}

/// Builds a [`FormatElement::Space`].
pub const fn space() -> FormatElement {
    FormatElement::Space
}

/// Builds a [`FormatElement::Line`] with [`LineMode::Soft`].
pub const fn soft_line() -> FormatElement {
    FormatElement::Line(LineMode::Soft)
}

/// Builds a [`FormatElement::Line`] with [`LineMode::SoftOrSpace`].
pub const fn soft_line_or_space() -> FormatElement {
    FormatElement::Line(LineMode::SoftOrSpace)
}

/// Builds a [`FormatElement::Line`] with [`LineMode::Hard`].
pub const fn hard_line() -> FormatElement {
    FormatElement::Line(LineMode::Hard)
}

/// Builds a [`FormatElement::Line`] with [`LineMode::Empty`].
pub const fn empty_line() -> FormatElement {
    FormatElement::Line(LineMode::Empty)
}

/// Wraps `content` in a collapsible [`FormatElement::Group`].
pub fn group(content: FormatElement) -> FormatElement {
    FormatElement::Group {
        content: Box::new(content),
        expand: false,
    }
}

/// Wraps `content` in a [`FormatElement::Group`] that always prints in break
/// mode.
pub fn expand_group(content: FormatElement) -> FormatElement {
    FormatElement::Group {
        content: Box::new(content),
        expand: true,
    }
}

/// Indents all line breaks inside `content` by one indentation level.
pub fn indent(content: FormatElement) -> FormatElement {
    FormatElement::Indent(Box::new(content))
}

/// Wraps alternative layouts ordered from most flat to least flat
/// (`REQ-8217`).
pub fn best_fitting(variants: Vec<FormatElement>) -> FormatElement {
    FormatElement::BestFitting(variants.into())
}

/// Creates a [`FormatElement::NoBreak`].
pub const fn no_break() -> FormatElement {
    FormatElement::NoBreak
}

/// Defers `content` until before the next hard/empty line break or EOF, and
/// breaks the groups around it.
pub fn line_suffix(content: FormatElement) -> FormatElement {
    FormatElement::LineSuffix {
        content: Box::new(content),
        inline: false,
    }
}

/// Defers `content` as [`line_suffix`] does, but lays out the code around it as
/// if it stood inside the line.
pub fn inline_suffix(content: FormatElement) -> FormatElement {
    FormatElement::LineSuffix {
        content: Box::new(content),
        inline: true,
    }
}

/// Flushes any pending [`FormatElement::LineSuffix`] before the next token.
pub const fn line_suffix_boundary() -> FormatElement {
    FormatElement::LineSuffixBoundary
}

/// Emits `text` verbatim without reformatting internal whitespace (`REQ-1422`).
pub fn verbatim(text: impl Into<SmolStr>, range: TextRange) -> FormatElement {
    FormatElement::Verbatim {
        text: text.into(),
        range,
    }
}

/// Combines `elements` into a single [`FormatElement`], collapsing empty and
/// single-element lists.
pub fn list(mut elements: Vec<FormatElement>) -> FormatElement {
    match elements.len() {
        0 => FormatElement::List(Vec::new()),
        1 => elements.pop().expect("invariant: len checked to be 1"),
        _ => FormatElement::List(elements),
    }
}
