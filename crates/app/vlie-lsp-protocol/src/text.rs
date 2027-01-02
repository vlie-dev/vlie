// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Document text, line index, and negotiated position encoding for converting
//! byte ranges into LSP coordinates.

use vlie_parse_queries::LineIndex;
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::position::{Encoding, PositionCodec};

/// Collaborator computing a [`vlie_core::ContentHash`] for a [`Text`] value.
pub trait TextHasher: Send + Sync {
    /// Computes the content hash of `text`.
    fn hash(&self, text: &str) -> vlie_core::ContentHash;
}

/// Production [`TextHasher`] delegating to [`vlie_core::ContentHash::of`].
#[derive(Copy, Clone, Debug, Default)]
pub struct DefaultTextHasher;

impl TextHasher for DefaultTextHasher {
    fn hash(&self, text: &str) -> vlie_core::ContentHash {
        vlie_core::ContentHash::of(text)
    }
}

fn default_text_hasher() -> std::sync::Arc<dyn TextHasher> {
    static DEFAULT: std::sync::OnceLock<std::sync::Arc<dyn TextHasher>> =
        std::sync::OnceLock::new();
    DEFAULT
        .get_or_init(|| std::sync::Arc::new(DefaultTextHasher))
        .clone()
}

/// A file's text, line index and the negotiated encoding, for converting
/// the service's byte ranges.
pub struct Text {
    /// The text itself.
    pub text: std::sync::Arc<str>,
    lines: LineIndex,
    hash: std::sync::OnceLock<vlie_core::ContentHash>,
    hasher: std::sync::Arc<dyn TextHasher>,
    /// The negotiated position encoding for this session.
    pub encoding: Encoding,
}

impl Text {
    /// Builds a [`Text`] for a workspace source file in `db`.
    pub fn of(db: &VlieDatabase, file: SourceFile, encoding: Encoding) -> Text {
        Text::new(file.content(db).clone(), encoding)
    }

    /// The text of a document the workspace doesn't hold, such as a
    /// library class's.
    pub fn new(text: std::sync::Arc<str>, encoding: Encoding) -> Text {
        Text::with_hasher(text, encoding, default_text_hasher())
    }

    /// Builds a [`Text`] whose lazy [`Text::content_hash`] delegates to `hasher`.
    pub fn with_hasher(
        text: std::sync::Arc<str>,
        encoding: Encoding,
        hasher: std::sync::Arc<dyn TextHasher>,
    ) -> Text {
        let lines = LineIndex::new(&text);
        Text {
            text,
            lines,
            hash: std::sync::OnceLock::new(),
            hasher,
            encoding,
        }
    }

    /// The content hash, computed lazily once for all converted places.
    pub fn content_hash(&self) -> vlie_core::ContentHash {
        *self.hash.get_or_init(|| self.hasher.hash(&self.text))
    }

    fn codec(&self) -> PositionCodec<'_> {
        PositionCodec::new(self.encoding, &self.text, &self.lines)
    }

    /// Converts a UTF-8 byte `range` to an LSP [`gen_lsp_types::Range`].
    pub fn range(&self, range: rowan::TextRange) -> gen_lsp_types::Range {
        self.codec()
            .range(u32::from(range.start()), u32::from(range.end()))
    }

    /// The length of `range` in the negotiated encoding's code units.
    pub fn units(&self, range: rowan::TextRange) -> u32 {
        self.codec()
            .units(u32::from(range.start()), u32::from(range.end()))
    }

    /// Converts an LSP [`gen_lsp_types::Position`] to a UTF-8 byte offset.
    pub fn offset(&self, position: gen_lsp_types::Position) -> rowan::TextSize {
        self.codec().offset(position).into()
    }

    /// Borrows the UTF-8 slice covered by `range`, clamping at the end of text.
    pub fn slice(&self, range: rowan::TextRange) -> &str {
        let start = usize::from(range.start());
        let end = usize::from(range.end()).min(self.text.len());
        self.text.get(start..end).unwrap_or_default()
    }

    /// `range` cut at each line break, for a client that takes no token
    /// spanning lines. The breaks themselves are left out.
    pub fn line_pieces(&self, range: rowan::TextRange) -> Vec<rowan::TextRange> {
        let start = usize::from(range.start());
        let end = usize::from(range.end()).min(self.text.len());
        let mut pieces = Vec::new();
        let Some(bytes) = self.text.as_bytes().get(start..end) else {
            return pieces;
        };
        let mut from = start;
        for (i, byte) in bytes.iter().enumerate() {
            if matches!(*byte, b'\r' | b'\n') {
                let to = start + i;
                if to < from {
                    // The LF of a CRLF break already consumed with CR.
                    continue;
                }
                if to > from {
                    pieces.push(span(from, to));
                }
                from = to + 1;
                if *byte == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                    from += 1;
                }
            }
        }
        if end > from {
            pieces.push(span(from, end));
        }
        pieces
    }
}

fn span(from: usize, to: usize) -> rowan::TextRange {
    let size = |n: usize| rowan::TextSize::from(u32::try_from(n).unwrap_or(u32::MAX));
    rowan::TextRange::new(size(from), size(to))
}
