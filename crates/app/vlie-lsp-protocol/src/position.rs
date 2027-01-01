// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Position encodings at the protocol boundary (ADR-0441).
//!
//! Every offset inside Vlie is a UTF-8 byte offset (REQ-1301). The client's
//! positions are a line and a character count in the encoding negotiated at
//! `initialize`, and [`PositionCodec`] is the one place that converts
//! between the two (REQ-9815).

use gen_lsp_types::{Position, PositionEncodingKind, Range};
use vlie_parse_queries::LineIndex;

/// The unit a position's `character` counts.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Encoding {
    /// UTF-8 code units: bytes, which Vlie uses inside.
    Utf8,
    /// UTF-16 code units, the protocol's default.
    #[default]
    Utf16,
    /// UTF-32 code units: Unicode scalar values.
    Utf32,
}

impl Encoding {
    /// The encoding to use for a client listing `offered`.
    ///
    /// UTF-8 comes first because it needs no conversion, then UTF-32, then
    /// UTF-16 (REQ-9911). A client that lists none of the three, or no list
    /// at all, gets UTF-16, which every client supports (REQ-9814).
    pub fn negotiate(offered: Option<&[PositionEncodingKind]>) -> Encoding {
        let offered = offered.unwrap_or_default();
        let lists = |kind: PositionEncodingKind| offered.contains(&kind);
        if lists(PositionEncodingKind::UTF8) {
            Encoding::Utf8
        } else if lists(PositionEncodingKind::UTF32) {
            Encoding::Utf32
        } else {
            Encoding::Utf16
        }
    }

    /// The protocol's name for this encoding.
    pub fn kind(self) -> PositionEncodingKind {
        match self {
            Encoding::Utf8 => PositionEncodingKind::UTF8,
            Encoding::Utf16 => PositionEncodingKind::UTF16,
            Encoding::Utf32 => PositionEncodingKind::UTF32,
        }
    }

    /// The code units `c` takes in this encoding.
    fn width(self, c: char) -> u32 {
        match self {
            Encoding::Utf8 => c.len_utf8() as u32,
            Encoding::Utf16 => c.len_utf16() as u32,
            Encoding::Utf32 => 1,
        }
    }
}

/// Converts between byte offsets and protocol positions for one text.
pub struct PositionCodec<'a> {
    encoding: Encoding,
    text: &'a str,
    lines: &'a LineIndex,
}

impl<'a> PositionCodec<'a> {
    /// A codec for `text`, whose line index is `lines`, in `encoding`.
    pub fn new(encoding: Encoding, text: &'a str, lines: &'a LineIndex) -> Self {
        PositionCodec {
            encoding,
            text,
            lines,
        }
    }

    /// The byte offset of `position`.
    ///
    /// A line past the last one maps to the end of the text, and a character
    /// past its line's end maps to that end, as the specification says. A
    /// position inside a multi-unit character maps to that character's start.
    pub fn offset(&self, position: Position) -> u32 {
        let line_count = self.lines.line_count();
        if position.line >= line_count {
            return self.text.len() as u32;
        }
        let start = self.lines.line_start(position.line);
        let end = self.line_end(position.line);
        if self.encoding == Encoding::Utf8 {
            let mut offset = start + position.character.min(end - start);
            while !self.text.is_char_boundary(offset as usize) {
                offset -= 1;
            }
            return offset;
        }
        let line = &self.text[start as usize..end as usize];
        let mut units = 0u32;
        for (byte, c) in line.char_indices() {
            if units >= position.character {
                return start + byte as u32;
            }
            units += self.encoding.width(c);
            if units > position.character {
                return start + byte as u32;
            }
        }
        end
    }

    /// The position of byte `offset`, clamped to the text, a character's
    /// start, or the end of the line when inside a CRLF break.
    pub fn position(&self, offset: u32) -> Position {
        let mut offset = offset.min(self.text.len() as u32);
        while !self.text.is_char_boundary(offset as usize) {
            offset -= 1;
        }
        let (line, _) = self.lines.line_col(offset);
        let start = self.lines.line_start(line);
        let end = offset.min(self.line_end(line));
        let byte_col = end - start;
        let prefix = &self.text[start as usize..end as usize];
        let character = match self.encoding {
            Encoding::Utf8 => byte_col,
            _ => prefix.chars().map(|c| self.encoding.width(c)).sum(),
        };
        Position { line, character }
    }

    /// The byte range of `range`.
    pub fn text_range(&self, range: Range) -> std::ops::Range<u32> {
        let start = self.offset(range.start);
        let end = self.offset(range.end).max(start);
        start..end
    }

    /// The length of bytes `start..end` in the encoding's code units, line
    /// breaks included. `end` is clamped to the text; a range that is not
    /// one of the text's has no length.
    pub fn units(&self, start: u32, end: u32) -> u32 {
        let end = (end as usize).min(self.text.len());
        let text = self.text.get(start as usize..end).unwrap_or_default();
        match self.encoding {
            Encoding::Utf8 => text.len() as u32,
            _ => text.chars().map(|c| self.encoding.width(c)).sum(),
        }
    }

    /// The protocol range of bytes `start..end`.
    pub fn range(&self, start: u32, end: u32) -> Range {
        Range {
            start: self.position(start),
            end: self.position(end),
        }
    }

    /// The byte offset where `line`'s content ends, before its line break.
    fn line_end(&self, line: u32) -> u32 {
        let next = if line + 1 < self.lines.line_count() {
            self.lines.line_start(line + 1)
        } else {
            self.text.len() as u32
        };
        let bytes = self.text.as_bytes();
        let mut end = next;
        while end > self.lines.line_start(line) && matches!(bytes[end as usize - 1], b'\n' | b'\r')
        {
            end -= 1;
        }
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(line: u32, character: u32) -> Position {
        Position { line, character }
    }

    /// REQ-9911, REQ-9814: UTF-8 first, then UTF-32, then UTF-16.
    #[test]
    fn negotiation_prefers_utf8_then_utf32_then_utf16() {
        use PositionEncodingKind as K;
        assert_eq!(
            Encoding::negotiate(Some(&[K::UTF16, K::UTF8])),
            Encoding::Utf8
        );
        assert_eq!(
            Encoding::negotiate(Some(&[K::UTF16, K::UTF32])),
            Encoding::Utf32
        );
        assert_eq!(Encoding::negotiate(Some(&[K::UTF16])), Encoding::Utf16);
        assert_eq!(Encoding::negotiate(Some(&[K::new("x")])), Encoding::Utf16);
        assert_eq!(Encoding::negotiate(None), Encoding::Utf16);
    }

    /// REQ-9815: one text gives the right position in each encoding. `é`
    /// is two UTF-8 units and one of the others; `😀` is four UTF-8, two
    /// UTF-16 and one UTF-32 unit.
    #[test]
    fn every_encoding_round_trips() {
        let text = "a\né😀b\r\nz";
        let lines = LineIndex::new(text);
        let b = text.find('b').unwrap() as u32;
        for (encoding, b_character) in [
            (Encoding::Utf8, 6),
            (Encoding::Utf16, 3),
            (Encoding::Utf32, 2),
        ] {
            let codec = PositionCodec::new(encoding, text, &lines);
            assert_eq!(codec.position(b), pos(1, b_character), "{encoding:?}");
            assert_eq!(codec.offset(pos(1, b_character)), b, "{encoding:?}");
            let z = text.find('z').unwrap() as u32;
            assert_eq!(codec.position(z), pos(2, 0), "{encoding:?}");
            assert_eq!(codec.offset(pos(2, 0)), z, "{encoding:?}");
        }
    }

    #[test]
    fn positions_past_the_end_clamp() {
        let text = "ab\ncd";
        let lines = LineIndex::new(text);
        let codec = PositionCodec::new(Encoding::Utf16, text, &lines);
        assert_eq!(codec.offset(pos(0, 99)), 2);
        assert_eq!(codec.offset(pos(9, 0)), 5);
        assert_eq!(codec.position(99), pos(1, 2));
    }

    #[test]
    fn byte_positions_inside_characters_and_crlf_clamp() {
        let text = "é😀\r\nx";
        let lines = LineIndex::new(text);
        for (encoding, emoji_start, line_end) in [
            (Encoding::Utf8, 2, 6),
            (Encoding::Utf16, 1, 3),
            (Encoding::Utf32, 1, 2),
        ] {
            let codec = PositionCodec::new(encoding, text, &lines);
            assert_eq!(codec.position(1), pos(0, 0));
            for offset in 2..6 {
                assert_eq!(codec.position(offset), pos(0, emoji_start));
            }
            assert_eq!(codec.position(6), pos(0, line_end));
            assert_eq!(codec.position(7), pos(0, line_end));
            assert_eq!(codec.position(8), pos(1, 0));
        }
    }

    #[test]
    fn utf8_offsets_clamp_on_long_lines() {
        let text = format!("{}😀x\r\n", "a".repeat(100_000));
        let lines = LineIndex::new(&text);
        let codec = PositionCodec::new(Encoding::Utf8, &text, &lines);
        for col in 100_000..100_004 {
            assert_eq!(codec.offset(pos(0, col)), 100_000);
        }
        assert_eq!(codec.offset(pos(0, u32::MAX)), 100_005);
        assert_eq!(codec.offset(pos(u32::MAX, u32::MAX)), 100_007);
    }

    /// A UTF-16 position inside a surrogate pair maps to the character's
    /// start, never into the middle of its bytes.
    #[test]
    fn a_position_inside_a_character_maps_to_its_start() {
        let text = "😀x";
        let lines = LineIndex::new(text);
        let codec = PositionCodec::new(Encoding::Utf16, text, &lines);
        assert_eq!(codec.offset(pos(0, 1)), 0);
        assert_eq!(codec.offset(pos(0, 2)), 4);
    }
}
