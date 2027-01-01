// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{Position, PositionEncodingKind};
use vlie_lsp_protocol::position::{Encoding, PositionCodec};
use vlie_parse_queries::LineIndex;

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
