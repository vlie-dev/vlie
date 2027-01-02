// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{Position, PositionEncodingKind, Range};
use vlie_lsp_protocol::position::{Encoding, PositionCodec};
use vlie_parse_queries::LineIndex;

const ENCODINGS: [Encoding; 3] = [Encoding::Utf8, Encoding::Utf16, Encoding::Utf32];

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

/// The order the client lists the encodings in doesn't matter, and the
/// server answers with the name of the one it took.
#[test]
fn the_negotiated_encoding_has_its_protocol_name() {
    use PositionEncodingKind as K;
    for (offered, name) in [
        (&[K::UTF8, K::UTF16, K::UTF32][..], "utf-8"),
        (&[K::UTF32, K::UTF16, K::UTF8], "utf-8"),
        (&[K::UTF32, K::UTF16], "utf-32"),
        (&[], "utf-16"),
    ] {
        let kind = Encoding::negotiate(Some(offered)).kind();
        assert_eq!(serde_json::to_value(kind).unwrap(), name, "{offered:?}");
    }
    assert_eq!(Encoding::default(), Encoding::Utf16);
}

/// Every character boundary outside a line break has a position of its own
/// that leads back to it, and no position whatever leads into a character.
#[test]
fn boundaries_round_trip_and_positions_reach_only_boundaries() {
    for text in [
        "",
        "a",
        "\n",
        "é😀x\r\n\r\n漢字\n😀😀",
        "a\rb\r\n\u{feff}c\n\r",
        "e\u{301}\u{200d}👩\u{200d}💻\n",
    ] {
        let lines = LineIndex::new(text);
        for encoding in ENCODINGS {
            let codec = PositionCodec::new(encoding, text, &lines);
            for (offset, _) in text.char_indices().chain([(text.len(), ' ')]) {
                if text.as_bytes()[..offset].ends_with(b"\r")
                    && text.as_bytes()[offset..].starts_with(b"\n")
                {
                    continue;
                }
                let position = codec.position(offset as u32);
                let back = codec.offset(position);
                assert_eq!(back, offset as u32, "{encoding:?} {text:?}");
            }
            for line in 0..6 {
                let mut before = 0;
                for character in 0..14 {
                    let offset = codec.offset(pos(line, character));
                    let message = format!("{encoding:?} {text:?} {line}:{character}");
                    assert!(text.is_char_boundary(offset as usize), "{message}");
                    assert!(offset >= before, "{message}");
                    before = offset;
                }
            }
        }
    }
}

/// A position inside a character of several units maps to its start in each
/// encoding. UTF-32 has no such position.
#[test]
fn units_inside_a_character_map_to_its_start() {
    let text = "é😀x";
    let lines = LineIndex::new(text);
    for (encoding, offsets) in [
        (Encoding::Utf8, &[0, 0, 2, 2, 2, 2, 6, 7, 7][..]),
        (Encoding::Utf16, &[0, 2, 2, 6, 7, 7]),
        (Encoding::Utf32, &[0, 2, 6, 7, 7]),
    ] {
        let codec = PositionCodec::new(encoding, text, &lines);
        for (character, &offset) in offsets.iter().enumerate() {
            let position = pos(0, character as u32);
            assert_eq!(codec.offset(position), offset, "{encoding:?} {character}");
        }
    }
}

/// A character past the end of a line stays before its break, whichever of
/// the three it is, and never reaches the next line.
#[test]
fn a_character_past_the_line_stops_before_its_break() {
    let text = "ab\r\ncd\ref\ngh";
    let lines = LineIndex::new(text);
    for encoding in ENCODINGS {
        let codec = PositionCodec::new(encoding, text, &lines);
        for (line, end) in [(0, 2), (1, 6), (2, 9), (3, 12)] {
            assert_eq!(codec.offset(pos(line, 1)), end - 1, "{encoding:?}");
            for character in [2, 3, 4, u32::MAX] {
                assert_eq!(
                    codec.offset(pos(line, character)),
                    end,
                    "{encoding:?} {line}:{character}"
                );
            }
        }
        assert_eq!(codec.offset(pos(4, 0)), 12, "{encoding:?}");
    }
}

/// The text after a final line break is a line of its own, and the line after
/// it is past the end.
#[test]
fn a_final_line_break_starts_an_empty_line() {
    let text = "a\n";
    let lines = LineIndex::new(text);
    let codec = PositionCodec::new(Encoding::Utf16, text, &lines);
    assert_eq!(codec.position(1), pos(0, 1));
    assert_eq!(codec.position(2), pos(1, 0));
    assert_eq!(codec.offset(pos(1, 0)), 2);
    assert_eq!(codec.offset(pos(2, 0)), 2);

    let lines = LineIndex::new("");
    let codec = PositionCodec::new(Encoding::Utf16, "", &lines);
    assert_eq!(codec.position(0), pos(0, 0));
    assert_eq!(codec.position(1), pos(0, 0));
    assert_eq!(codec.offset(pos(0, 1)), 0);
}

/// A range converts both of its ends, and one that ends before it starts is
/// empty at its start.
#[test]
fn a_range_converts_both_ends() {
    let text = "é😀x\nyz";
    let lines = LineIndex::new(text);
    let range = |start, end| Range { start, end };
    for (encoding, x) in [
        (Encoding::Utf8, 6),
        (Encoding::Utf16, 3),
        (Encoding::Utf32, 2),
    ] {
        let codec = PositionCodec::new(encoding, text, &lines);
        let across = range(pos(0, x), pos(1, 1));
        assert_eq!(codec.range(6, 9), across, "{encoding:?}");
        assert_eq!(codec.text_range(across), 6..9, "{encoding:?}");
        let reversed = range(pos(1, 1), pos(0, x));
        assert_eq!(codec.text_range(reversed), 9..9, "{encoding:?}");
    }
}

/// The length of a range counts its line breaks, as a token's does. Bytes that
/// aren't a range of the text have none.
#[test]
fn a_length_counts_units_and_line_breaks() {
    let text = "é😀\r\nx";
    let lines = LineIndex::new(text);
    for (encoding, character, all) in [
        (Encoding::Utf8, 4, 9),
        (Encoding::Utf16, 2, 6),
        (Encoding::Utf32, 1, 5),
    ] {
        let codec = PositionCodec::new(encoding, text, &lines);
        assert_eq!(codec.units(2, 6), character, "{encoding:?}");
        for end in [9, 10, u32::MAX] {
            assert_eq!(codec.units(0, end), all, "{encoding:?} to {end}");
        }
        for (start, end) in [(2, 2), (3, 6), (2, 5), (6, 2), (10, 12)] {
            assert_eq!(codec.units(start, end), 0, "{encoding:?} {start}..{end}");
        }
    }
}
