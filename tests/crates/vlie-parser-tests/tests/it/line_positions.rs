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
    assert_eq!(idx.from_utf16_col(source, 0, 3), 3);
}

#[test]
fn utf16_col_multibyte() {
    let source = "a😀b"; // 😀 is 4 bytes UTF-8, 2 code units UTF-16
    let idx = LineIndex::new(source);
    // byte col 5 = after 'a' (1) + '😀' (4) = 'b'
    assert_eq!(idx.to_utf16_col(source, 0, 5), 3); // a=1 + 😀=2 = 3 UTF-16 units
    // UTF-16 col 3 → byte col 5
    assert_eq!(idx.from_utf16_col(source, 0, 3), 5);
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
}
