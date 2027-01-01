// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_protocol::{position::Encoding, text::Text};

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
