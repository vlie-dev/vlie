// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Document text, line index, and negotiated position encoding for converting
//! byte ranges into LSP coordinates.

use vlie_parse_queries::LineIndex;
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::position::{Encoding, PositionCodec};

/// A file's text, line index and the negotiated encoding, for converting
/// the service's byte ranges.
pub struct Text {
    pub text: std::sync::Arc<str>,
    lines: LineIndex,
    hash: std::sync::OnceLock<vlie_core::ContentHash>,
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
        let lines = LineIndex::new(&text);
        Text {
            text,
            lines,
            hash: std::sync::OnceLock::new(),
            encoding,
        }
    }

    /// The hash of the exact text that the ranges are converted against.
    pub fn content_hash(&self) -> vlie_core::ContentHash {
        *self
            .hash
            .get_or_init(|| vlie_core::ContentHash::of(&self.text))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_hash_is_lazy_and_shared_by_converted_places() {
        let text = Text::new("class A {}".into(), Encoding::Utf16);
        assert!(text.hash.get().is_none());
        let hash = text.content_hash();
        assert_eq!(text.hash.get(), Some(&hash));
        assert_eq!(hash, vlie_core::ContentHash::of("class A {}"));
        assert_eq!(text.content_hash(), hash);
    }

    #[test]
    fn line_pieces_follow_line_index_newlines() {
        let text = Text::new("a\r\né\rb\nc".into(), Encoding::Utf16);
        let pieces = text.line_pieces(span(0, text.text.len()));
        assert_eq!(pieces, [span(0, 1), span(3, 5), span(6, 7), span(8, 9)]);
        for (line, piece) in pieces.into_iter().enumerate() {
            let range = text.range(piece);
            assert_eq!(range.start.line, line as u32);
            assert_eq!(range.end.line, range.start.line);
            assert_eq!(text.units(piece), 1);
        }
        assert!(text.line_pieces(span(10, 11)).is_empty());
    }
}
