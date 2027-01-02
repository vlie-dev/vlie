// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{Position, Range};
use vlie_core::{ContentHash, Language};
use vlie_lsp_protocol::{position::Encoding, text::Text};
use vlie_salsa::TestDb;

fn span(from: usize, to: usize) -> rowan::TextRange {
    rowan::TextRange::new((from as u32).into(), (to as u32).into())
}

#[test]
fn line_pieces_follow_line_index_newlines() {
    let text = Text::new("a\r\né\rb\nc".into(), Encoding::Utf16);
    let pieces = text.line_pieces(span(0, "a\r\né\rb\nc".len()));
    assert_eq!(pieces, [span(0, 1), span(3, 5), span(6, 7), span(8, 9)]);
    for (line, piece) in pieces.into_iter().enumerate() {
        let range = text.range(piece);
        assert_eq!(range.start.line, line as u32);
        assert_eq!(range.end.line, range.start.line);
        assert_eq!(text.units(piece), 1);
    }
    assert!(text.line_pieces(span(10, 11)).is_empty());
}

/// The pieces of a part of the text, at the edges of its breaks. Empty lines
/// have none, and a range that isn't one of the text's has none at all.
#[test]
fn line_pieces_start_and_end_where_their_range_does() {
    let source = "ab\r\n\r\ncd\n\r é";
    let text = Text::new(source.into(), Encoding::Utf8);
    for (start, end, pieces) in [
        (0, 2, vec![(0, 2)]),
        (1, 3, vec![(1, 2)]),
        (3, 8, vec![(6, 8)]),
        (2, 6, vec![]),
        (5, 7, vec![(6, 7)]),
        (7, 13, vec![(7, 8), (10, 13)]),
        (7, 99, vec![(7, 8), (10, 13)]),
        (4, 4, vec![]),
        (50, 99, vec![]),
    ] {
        let expected: Vec<_> = pieces
            .into_iter()
            .map(|(from, to)| span(from, to))
            .collect();
        assert_eq!(
            text.line_pieces(span(start, end)),
            expected,
            "{start}..{end}"
        );
    }
}

/// The hash is that of the text, for a workspace file and another document
/// alike, computed lazily on first request and cached across repeated reads.
#[test]
fn the_content_hash_is_that_of_the_text() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vlie_lsp_protocol::text::{DefaultTextHasher, TextHasher};

    struct CountingHasher(AtomicUsize);
    impl TextHasher for CountingHasher {
        fn hash(&self, text: &str) -> ContentHash {
            self.0.fetch_add(1, Ordering::AcqRel);
            DefaultTextHasher.hash(text)
        }
    }

    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("/w/A.java", "class A {}", Language::Java);
    let of_file = Text::of(db.db(), file, Encoding::Utf16);
    let document = Text::new("class A {}".into(), Encoding::Utf8);
    for text in [&of_file, &document] {
        assert_eq!(text.content_hash(), ContentHash::of("class A {}"));
        assert_eq!(text.content_hash(), text.content_hash());
    }
    let other = Text::new("class B {}".into(), Encoding::Utf8);
    assert_ne!(other.content_hash(), document.content_hash());

    let hasher = Arc::new(CountingHasher(AtomicUsize::new(0)));
    let lazy = Text::with_hasher(
        "class Lazy {}\nint x;".into(),
        Encoding::Utf16,
        hasher.clone(),
    );
    let _ = lazy.range(span(0, 5));
    let _ = lazy.units(span(0, 5));
    let _ = lazy.offset(Position {
        line: 1,
        character: 2,
    });
    let _ = lazy.slice(span(0, 5));
    let _ = lazy.line_pieces(span(0, 20));
    assert_eq!(
        hasher.0.load(Ordering::Acquire),
        0,
        "converting ranges and slices must not compute the content hash"
    );
    let first = lazy.content_hash();
    assert_eq!(first, ContentHash::of("class Lazy {}\nint x;"));
    assert_eq!(hasher.0.load(Ordering::Acquire), 1);
    assert_eq!(lazy.content_hash(), first);
    assert_eq!(lazy.content_hash(), first);
    assert_eq!(
        hasher.0.load(Ordering::Acquire),
        1,
        "repeated content_hash() calls must reuse the cached OnceLock value"
    );
}

#[test]
fn a_workspace_files_text_is_its_content() {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("/w/A.java", "class A {}", Language::Java);
    let text = Text::of(db.db(), file, Encoding::Utf32);
    assert_eq!(&*text.text, "class A {}");
    assert_eq!(text.encoding, Encoding::Utf32);
}

/// Ranges, lengths and offsets all count in the text's encoding.
#[test]
fn a_text_converts_in_its_encoding() {
    for (encoding, x) in [
        (Encoding::Utf8, 4),
        (Encoding::Utf16, 2),
        (Encoding::Utf32, 1),
    ] {
        let text = Text::new("\n😀x".into(), encoding);
        let at = |character| Position { line: 1, character };
        let emoji = Range {
            start: at(0),
            end: at(x),
        };
        assert_eq!(text.range(span(1, 5)), emoji, "{encoding:?}");
        assert_eq!(text.units(span(1, 5)), x, "{encoding:?}");
        assert_eq!(text.offset(at(x)), 5.into(), "{encoding:?}");
    }
}

/// A slice ends with the text. One that would start past it or cut a
/// character holds nothing.
#[test]
fn a_slice_stays_in_the_text() {
    let text = Text::new("aé".into(), Encoding::Utf16);
    for (start, end, slice) in [
        (0, 1, "a"),
        (1, 3, "é"),
        (0, 99, "aé"),
        (3, 99, ""),
        (4, 99, ""),
        (0, 2, ""),
        (2, 3, ""),
        (1, 1, ""),
    ] {
        assert_eq!(text.slice(span(start, end)), slice, "{start}..{end}");
    }
}

#[test]
fn line_pieces_splits_cr_only_lf_only_crlf_and_lf_cr_breaks() {
    let cr_only = Text::new("one\rtwo\rthree".into(), Encoding::Utf8);
    assert_eq!(
        cr_only
            .line_pieces(span(0, cr_only.text.len()))
            .into_iter()
            .map(|piece| cr_only.slice(piece))
            .collect::<Vec<_>>(),
        ["one", "two", "three"]
    );

    let lf_only = Text::new("one\ntwo\nthree".into(), Encoding::Utf16);
    assert_eq!(
        lf_only
            .line_pieces(span(0, lf_only.text.len()))
            .into_iter()
            .map(|piece| lf_only.slice(piece))
            .collect::<Vec<_>>(),
        ["one", "two", "three"]
    );

    let crlf_only = Text::new("one\r\ntwo\r\nthree".into(), Encoding::Utf32);
    assert_eq!(
        crlf_only.line_pieces(span(0, crlf_only.text.len())),
        [span(0, 3), span(5, 8), span(10, 15)]
    );

    // `\n\r` is two distinct line breaks (LF followed by CR) with an empty line between.
    let lf_then_cr = Text::new("left\n\rright".into(), Encoding::Utf8);
    assert_eq!(
        lf_then_cr.line_pieces(span(0, lf_then_cr.text.len())),
        [span(0, 4), span(6, 11)]
    );
}

#[test]
fn line_pieces_omits_leading_trailing_consecutive_and_mid_crlf_breaks() {
    for only_breaks in ["", "\r", "\n", "\r\n", "\n\n\n", "\r\r\r", "\r\n\n\r\r\n"] {
        let text = Text::new(only_breaks.into(), Encoding::Utf16);
        assert!(
            text.line_pieces(span(0, only_breaks.len())).is_empty(),
            "{only_breaks:?}"
        );
    }

    let framed = Text::new(
        "\r\n\nhead\r\n\r\rmiddle\n\n\ntail\r\n\r".into(),
        Encoding::Utf8,
    );
    let pieces: Vec<&str> = framed
        .line_pieces(span(0, framed.text.len()))
        .into_iter()
        .map(|piece| framed.slice(piece))
        .collect();
    assert_eq!(pieces, ["head", "middle", "tail"]);

    // Starting on the `\n` of a `\r\n` or ending on the `\r` of a `\r\n` excludes the break byte.
    let crlf = Text::new("ab\r\ncd".into(), Encoding::Utf16);
    assert_eq!(crlf.line_pieces(span(0, 3)), [span(0, 2)]);
    assert_eq!(crlf.line_pieces(span(3, 6)), [span(4, 6)]);
    assert!(crlf.line_pieces(span(2, 3)).is_empty());
    assert!(crlf.line_pieces(span(3, 4)).is_empty());
}

#[test]
fn line_pieces_and_ranges_preserve_multibyte_utf8_and_surrogates_across_breaks() {
    // `é` (2 bytes: 0..2), `\r` (2..3), `€` (3 bytes: 3..6), `\n` (6..7),
    // `😀` (4 bytes: 7..11), `\r\n` (11..13), `𝄞` (4 bytes: 13..17).
    let raw = "é\r€\n😀\r\n𝄞";
    let expected_pieces = [span(0, 2), span(3, 6), span(7, 11), span(13, 17)];

    for (encoding, widths) in [
        (Encoding::Utf8, [2_u32, 3, 4, 4]),
        (Encoding::Utf16, [1, 1, 2, 2]),
        (Encoding::Utf32, [1, 1, 1, 1]),
    ] {
        let text = Text::new(raw.into(), encoding);
        let pieces = text.line_pieces(span(0, raw.len()));
        assert_eq!(pieces, expected_pieces, "{encoding:?}");

        let slices: Vec<&str> = pieces.iter().map(|&p| text.slice(p)).collect();
        assert_eq!(slices, ["é", "€", "😀", "𝄞"]);

        for (line, (&piece, &width)) in pieces.iter().zip(&widths).enumerate() {
            let line = line as u32;
            assert_eq!(text.units(piece), width, "{encoding:?} line {line}");
            assert_eq!(
                text.range(piece),
                Range {
                    start: Position { line, character: 0 },
                    end: Position {
                        line,
                        character: width,
                    },
                },
                "{encoding:?} line {line}"
            );
        }
    }
}

#[test]
fn empty_text_clamps_every_operation_under_all_encodings() {
    let origin = Position {
        line: 0,
        character: 0,
    };
    let empty_range = Range {
        start: origin,
        end: origin,
    };

    for encoding in [Encoding::Utf8, Encoding::Utf16, Encoding::Utf32] {
        let text = Text::new("".into(), encoding);
        assert_eq!(text.content_hash(), ContentHash::of(""));
        assert_eq!(text.range(span(0, 0)), empty_range);
        assert_eq!(text.range(span(0, 50)), empty_range);
        assert_eq!(text.range(span(10, 50)), empty_range);
        assert_eq!(text.units(span(0, 0)), 0);
        assert_eq!(text.units(span(0, 50)), 0);
        assert_eq!(text.units(span(5, 10)), 0);
        assert_eq!(text.offset(origin), 0.into());
        assert_eq!(
            text.offset(Position {
                line: 0,
                character: 99,
            }),
            0.into()
        );
        assert_eq!(
            text.offset(Position {
                line: 12,
                character: 4,
            }),
            0.into()
        );
        assert_eq!(text.slice(span(0, 0)), "");
        assert_eq!(text.slice(span(0, 10)), "");
        assert!(text.line_pieces(span(0, 10)).is_empty());
    }
}

#[test]
fn units_offsets_and_ranges_handle_2_3_4_byte_scalars_and_out_of_bounds_spans() {
    // Line 0: `a` (0..1), `é` (1..3), `€` (3..6), `😀` (6..10), `\r\n` (10..12)
    // Line 1: `z` (12..13)
    let sample = "aé€😀\r\nz";

    for (encoding, line0_units, full_units, emoji_col, after_emoji_col) in [
        (Encoding::Utf8, 10_u32, 13_u32, 6_u32, 10_u32),
        (Encoding::Utf16, 5, 8, 3, 5),
        (Encoding::Utf32, 4, 7, 3, 4),
    ] {
        let text = Text::new(sample.into(), encoding);
        assert_eq!(text.units(span(0, 10)), line0_units, "{encoding:?}");
        assert_eq!(text.units(span(0, 13)), full_units, "{encoding:?}");
        assert_eq!(text.units(span(0, 999)), full_units, "{encoding:?}");
        // Mid-character byte boundaries yield 0 units and empty slices.
        assert_eq!(text.units(span(2, 6)), 0, "{encoding:?}");
        assert_eq!(text.units(span(0, 8)), 0, "{encoding:?}");
        assert_eq!(text.units(span(50, 80)), 0, "{encoding:?}");
        assert_eq!(text.slice(span(6, 10)), "😀");
        assert_eq!(text.slice(span(7, 10)), "");

        assert_eq!(
            text.offset(Position {
                line: 0,
                character: emoji_col,
            }),
            6.into(),
            "{encoding:?}"
        );
        assert_eq!(
            text.offset(Position {
                line: 0,
                character: after_emoji_col,
            }),
            10.into(),
            "{encoding:?}"
        );
        assert_eq!(
            text.offset(Position {
                line: 0,
                character: 999,
            }),
            10.into(),
            "{encoding:?}"
        );
        assert_eq!(
            text.offset(Position {
                line: 1,
                character: 0,
            }),
            12.into(),
            "{encoding:?}"
        );
        assert_eq!(
            text.offset(Position {
                line: 99,
                character: 5,
            }),
            13.into(),
            "{encoding:?}"
        );

        // Byte offset 11 sits inside `\r\n`, clamping to end of line 0.
        assert_eq!(
            text.range(span(11, 999)),
            Range {
                start: Position {
                    line: 0,
                    character: after_emoji_col,
                },
                end: Position {
                    line: 1,
                    character: 1,
                },
            },
            "{encoding:?}"
        );
    }

    // Mid-surrogate in UTF-16 and mid-sequence byte in UTF-8 clamp to the emoji's start byte (6).
    let utf16 = Text::new(sample.into(), Encoding::Utf16);
    assert_eq!(
        utf16.offset(Position {
            line: 0,
            character: 4,
        }),
        6.into()
    );
    let utf8 = Text::new(sample.into(), Encoding::Utf8);
    for inner_byte in [7, 8, 9] {
        assert_eq!(
            utf8.offset(Position {
                line: 0,
                character: inner_byte,
            }),
            6.into()
        );
    }
}
