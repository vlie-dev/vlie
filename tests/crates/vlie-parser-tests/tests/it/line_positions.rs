// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_syntax::LineIndex;

#[test]
fn empty_source() {
    let idx = LineIndex::new("");
    assert_eq!(idx.line_count(), 1);
    assert_eq!(idx.line_col(0), (0, 0));
}

#[test]
fn single_line() {
    let idx = LineIndex::new("hello");
    assert_eq!(idx.line_count(), 1);
    assert_eq!(idx.line_col(0), (0, 0));
    assert_eq!(idx.line_col(3), (0, 3));
}

#[test]
fn multiple_lines_lf() {
    let idx = LineIndex::new("ab\ncd\nef");
    assert_eq!(idx.line_count(), 3);
    assert_eq!(idx.line_col(0), (0, 0));
    assert_eq!(idx.line_col(2), (0, 2)); // \n
    assert_eq!(idx.line_col(3), (1, 0)); // c
    assert_eq!(idx.line_col(6), (2, 0)); // e
}

#[test]
fn crlf() {
    let idx = LineIndex::new("ab\r\ncd");
    assert_eq!(idx.line_count(), 2);
    assert_eq!(idx.line_col(4), (1, 0)); // c
}

#[test]
fn bare_cr() {
    let idx = LineIndex::new("ab\rcd");
    assert_eq!(idx.line_count(), 2);
    assert_eq!(idx.line_col(3), (1, 0)); // c
}

#[test]
fn utf16_col_ascii() {
    let source = "hello";
    let idx = LineIndex::new(source);
    assert_eq!(idx.to_utf16_col(source, 0, 3), 3);
    assert_eq!(idx.from_utf16_col_checked(source, 0, 3), Some(3));
}

#[test]
fn utf16_col_multibyte() {
    let source = "a😀b"; // 😀 is 4 bytes UTF-8, 2 code units UTF-16
    let idx = LineIndex::new(source);
    // byte col 5 = after 'a' (1) + '😀' (4) = 'b'
    assert_eq!(idx.to_utf16_col(source, 0, 5), 3); // a=1 + 😀=2 = 3 UTF-16 units
    // A column inside the character or past the text has no conversion.
    assert_eq!(idx.to_utf16_col(source, 0, 2), 2);
    assert_eq!(idx.to_utf16_col(source, 0, 9), 9);

    // Checked UTF-16 conversion handles surrogate boundaries, EOL, and CRLF.
    assert_eq!(idx.from_utf16_col_checked(source, 0, 0), Some(0));
    assert_eq!(idx.from_utf16_col_checked(source, 0, 1), Some(1));
    assert_eq!(idx.from_utf16_col_checked(source, 0, 2), Some(1)); // inside 😀
    assert_eq!(idx.from_utf16_col_checked(source, 0, 3), Some(5)); // 'b'
    assert_eq!(idx.from_utf16_col_checked(source, 0, 4), Some(6)); // EOL
    assert_eq!(idx.from_utf16_col_checked(source, 0, 5), None); // past EOL
    assert_eq!(idx.from_utf16_col_checked(source, 1, 0), None); // past EOF

    let crlf = "a😀\r\nb";
    let crlf_idx = LineIndex::new(crlf);
    assert_eq!(crlf_idx.from_utf16_col_checked(crlf, 0, 3), Some(5));
    assert_eq!(crlf_idx.from_utf16_col_checked(crlf, 0, 4), None);

    // 3-byte BMP char (1 UTF-16 unit, 3 UTF-8 bytes) on a non-zero line, plus bare CR & empty line.
    let multi = "\n中x\r";
    let multi_idx = LineIndex::new(multi);
    assert_eq!(multi_idx.line_count(), 3);
    assert_eq!(multi_idx.from_utf16_col_checked(multi, 0, 0), Some(0));
    assert_eq!(multi_idx.from_utf16_col_checked(multi, 0, 1), None);
    assert_eq!(multi_idx.to_utf16_col(multi, 1, 3), 1);
    assert_eq!(multi_idx.to_utf16_col(multi, 1, 4), 2);
    assert_eq!(multi_idx.from_utf16_col_checked(multi, 1, 1), Some(3));
    assert_eq!(multi_idx.from_utf16_col_checked(multi, 1, 2), Some(4));
    assert_eq!(multi_idx.from_utf16_col_checked(multi, 1, 3), None);
    // Mismatched shorter source returns None safely.
    assert_eq!(multi_idx.from_utf16_col_checked("", 1, 0), None);
}

#[test]
fn scalar_line_col_and_scalar_offset_cover_multibyte_crlf_and_bounds() {
    let source = "aé\r\n中🦀z\rb";
    let idx = LineIndex::new(source);
    assert_eq!(idx.line_count(), 3);
    assert_eq!(idx.line_start(0), 0);
    assert_eq!(idx.line_start(1), 5); // "aé\r\n" = 1+2+2 = 5
    assert_eq!(idx.line_start(2), 14); // 5 + 3 + 4 + 1 + 1 = 14

    // scalar_line_col across ASCII, 2/3/4-byte chars, mid-char None, past-end None.
    assert_eq!(idx.scalar_line_col(source, 0), Some((0, 0)));
    assert_eq!(idx.scalar_line_col(source, 1), Some((0, 1)));
    assert_eq!(idx.scalar_line_col(source, 2), None); // inside 'é'
    assert_eq!(idx.scalar_line_col(source, 3), Some((0, 2)));
    assert_eq!(idx.scalar_line_col(source, 5), Some((1, 0)));
    assert_eq!(idx.scalar_line_col(source, 8), Some((1, 1))); // after '中'
    assert_eq!(idx.scalar_line_col(source, 12), Some((1, 2))); // after '🦀'
    assert_eq!(idx.scalar_line_col(source, 13), Some((1, 3))); // after 'z'
    assert_eq!(idx.scalar_line_col(source, 14), Some((2, 0)));
    assert_eq!(idx.scalar_line_col(source, 15), Some((2, 1)));
    assert_eq!(idx.scalar_line_col(source, 16), None); // past end

    // scalar_offset round-trips including EOL and rejects past-EOL / out-of-range line.
    assert_eq!(idx.scalar_offset(source, 0, 0), Some(0));
    assert_eq!(idx.scalar_offset(source, 0, 2), Some(3)); // EOL before \r\n
    assert_eq!(idx.scalar_offset(source, 0, 3), None);
    assert_eq!(idx.scalar_offset(source, 1, 0), Some(5));
    assert_eq!(idx.scalar_offset(source, 1, 1), Some(8));
    assert_eq!(idx.scalar_offset(source, 1, 2), Some(12));
    assert_eq!(idx.scalar_offset(source, 1, 3), Some(13)); // EOL before \r
    assert_eq!(idx.scalar_offset(source, 1, 4), None);
    assert_eq!(idx.scalar_offset(source, 2, 1), Some(15));
    assert_eq!(idx.scalar_offset(source, 3, 0), None);
}

#[test]
fn mixed_and_consecutive_line_endings_and_eof_offsets() {
    let idx = LineIndex::new("\r\r\n\r\n");
    assert_eq!(idx.line_count(), 4);
    assert_eq!(idx.line_start(0), 0);
    assert_eq!(idx.line_start(1), 1); // after bare \r
    assert_eq!(idx.line_start(2), 3); // after \r\n
    assert_eq!(idx.line_start(3), 5); // after trailing \r\n
    assert_eq!(idx.line_col(5), (3, 0));
    assert_eq!(idx.line_col(10), (3, 5)); // offset past end stays on last line
}
