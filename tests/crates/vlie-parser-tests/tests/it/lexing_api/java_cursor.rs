// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::borrow::Cow;

use vlie_lexing::lexer::java_cursor::{JavaCursor, translated_token_text};

#[test]
fn ascii_chars_advance_single_byte() {
    let mut c = JavaCursor::new("abc");
    c.start_token();
    assert_eq!(c.first(), 'a');
    assert_eq!(c.second(), 'b');
    assert_eq!(c.third(), 'c');
    assert_eq!(c.advance(), 'a');
    assert_eq!(c.advance(), 'b');
    assert_eq!(c.advance(), 'c');
    assert!(c.is_eof());
    assert_eq!(c.pos_within_token(), 3);
}

#[test]
fn unicode_escape_simple() {
    // \u0041 = 'A'
    let mut c = JavaCursor::new("\\u0041bc");
    c.start_token();
    assert_eq!(c.first(), 'A');
    assert_eq!(c.second(), 'b');
    assert_eq!(c.advance(), 'A');
    assert_eq!(c.pos_within_token(), 6); // consumed 6 bytes: \u0041
    assert_eq!(c.advance(), 'b');
    assert_eq!(c.advance(), 'c');
    assert!(c.is_eof());
    assert_eq!(c.pos_within_token(), 8);
}

#[test]
fn unicode_escape_multiple_u() {
    // \uuuu0042 = 'B'
    let mut c = JavaCursor::new("\\uuuu0042");
    c.start_token();
    assert_eq!(c.first(), 'B');
    assert_eq!(c.advance(), 'B');
    assert_eq!(c.pos_within_token(), 9); // \ + uuuu + 0042
    assert!(c.is_eof());
}

#[test]
fn unicode_escape_keyword() {
    // \u0070ublic = "public"
    let mut c = JavaCursor::new("\\u0070ublic");
    c.start_token();
    assert_eq!(c.first(), 'p');
    assert_eq!(c.advance(), 'p');
    assert_eq!(c.pos_within_token(), 6);
    assert_eq!(c.advance(), 'u');
    assert_eq!(c.advance(), 'b');
    assert_eq!(c.advance(), 'l');
    assert_eq!(c.advance(), 'i');
    assert_eq!(c.advance(), 'c');
    assert!(c.is_eof());
    assert_eq!(c.pos_within_token(), 11); // 6 + 5
    assert_eq!(c.token_decoded_text(), "public");
}

#[test]
fn backslash_not_followed_by_u() {
    // \n is not a unicode escape
    let mut c = JavaCursor::new("\\n");
    c.start_token();
    assert_eq!(c.first(), '\\');
    assert_eq!(c.second(), 'n');
    assert_eq!(c.advance(), '\\');
    assert_eq!(c.advance(), 'n');
    assert_eq!(c.pos_within_token(), 2);
}

#[test]
fn incomplete_unicode_escape() {
    // \u00 — not enough hex digits, treat as literal characters
    let mut c = JavaCursor::new("\\u00");
    c.start_token();
    assert_eq!(c.first(), '\\');
    assert_eq!(c.advance(), '\\');
    assert_eq!(c.advance(), 'u');
    assert_eq!(c.advance(), '0');
    assert_eq!(c.advance(), '0');
    assert!(c.is_eof());
}

#[test]
fn unicode_escape_surrogate() {
    // \uD83D is a surrogate — not a valid Rust char, so decode fails
    // and we treat it as literal backslash + u + D + 8 + 3 + D
    let mut c = JavaCursor::new("\\uD83D");
    c.start_token();
    assert_eq!(c.first(), '\\');
    assert_eq!(c.advance(), '\\');
    assert_eq!(c.advance(), 'u');
    assert_eq!(c.advance(), 'D');
    assert_eq!(c.advance(), '8');
    assert_eq!(c.advance(), '3');
    assert_eq!(c.advance(), 'D');
    assert!(c.is_eof());
}

#[test]
fn eat_while_with_escapes() {
    // \u0061\u0062\u0063 = "abc"
    let mut c = JavaCursor::new("\\u0061\\u0062\\u0063!");
    c.start_token();
    c.eat_while(|ch| ch.is_ascii_alphabetic());
    assert_eq!(c.pos_within_token(), 18); // 3 * 6 bytes
    assert_eq!(c.first(), '!');
}

#[test]
fn comment_delimiter_escape() {
    // \u002f\u002f = "//"
    let mut c = JavaCursor::new("\\u002f\\u002f hello");
    c.start_token();
    assert_eq!(c.first(), '/');
    assert_eq!(c.second(), '/');
}

#[test]
fn string_delimiter_escape() {
    // \u0022 = '"'
    let mut c = JavaCursor::new("\\u0022hello\\u0022");
    c.start_token();
    assert_eq!(c.first(), '"');
    assert_eq!(c.advance(), '"');
    assert_eq!(c.pos_within_token(), 6);
}

#[test]
fn newline_escape() {
    // \u000A = LF
    let mut c = JavaCursor::new("a\\u000Ab");
    c.start_token();
    assert_eq!(c.advance(), 'a');
    assert_eq!(c.first(), '\n');
    assert_eq!(c.advance(), '\n');
    assert_eq!(c.pos_within_token(), 7); // 'a' + \u000A = 1 + 6
    assert_eq!(c.first(), 'b');
}

#[test]
fn token_boundary_tracking() {
    // Two tokens: "ab" then "\u0063d"
    let mut c = JavaCursor::new("ab\\u0063d");
    c.start_token();
    c.advance(); // a
    c.advance(); // b
    assert_eq!(c.pos_within_token(), 2);

    c.start_token();
    c.advance(); // c (from \u0063)
    c.advance(); // d
    assert_eq!(c.pos_within_token(), 7); // \u0063 (6) + d (1)
}

#[test]
fn backslash_pairing_suppresses_escape() {
    // \\u0041 — two backslashes, second one is paired, NOT a unicode escape
    let mut c = JavaCursor::new("\\\\u0041");
    c.start_token();
    assert_eq!(c.first(), '\\');
    assert_eq!(c.second(), '\\');
    assert_eq!(c.third(), 'u');
    assert_eq!(c.advance(), '\\');
    assert_eq!(c.advance(), '\\');
    assert_eq!(c.advance(), 'u');
    assert_eq!(c.advance(), '0');
    assert_eq!(c.advance(), '0');
    assert_eq!(c.advance(), '4');
    assert_eq!(c.advance(), '1');
    assert!(c.is_eof());
    assert_eq!(c.pos_within_token(), 7);
}

#[test]
fn triple_backslash_escape() {
    // \\\u0041 — three backslashes: first two pair, third starts escape
    let mut c = JavaCursor::new("\\\\\\u0041");
    c.start_token();
    assert_eq!(c.advance(), '\\'); // first (paired with second)
    assert_eq!(c.advance(), '\\'); // second (consumed as pair)
    assert_eq!(c.advance(), 'A'); // \u0041 decoded
    assert!(c.is_eof());
    assert_eq!(c.pos_within_token(), 8); // 1 + 1 + 6
}

#[test]
fn unicode_escape_producing_backslash() {
    // \u005c\u0041 — first escape produces \, which pairs with... nothing.
    // Actually \u005c produces \, then wasBackslash=true for next.
    // Next is \u0041 — but wasBackslash is true from a unicode escape,
    // Per JLS: if the backslash arose from a unicode escape, it IS eligible.
    // So \u005c\u0041 should decode as \ then A? No —
    // \u005c produces \. Per the JDK rule, wasBackslash = (ch == '\\').
    // Next char is \ (start of \u0041). wasBackslash is true from \u005c.
    // The JDK code says: `if (character == '\\' && (!wasBackslash || wasUnicodeEscape))`
    // wasUnicodeEscape = true (from \u005c), so the condition is met.
    // So \u0041 IS decoded. Result: '\' 'A'.
    let mut c = JavaCursor::new("\\u005c\\u0041");
    c.start_token();
    assert_eq!(c.advance(), '\\'); // \u005c → '\'
    assert_eq!(c.advance(), 'A'); // \u0041 → 'A'
    assert!(c.is_eof());
}

#[test]
fn translated_token_text_borrows_ordinary_numeric_spelling() {
    for spelling in ["1.5", "0x1p128f", "1_000.0d", ""] {
        assert!(
            matches!(translated_token_text(spelling), Cow::Borrowed(value) if value == spelling)
        );
    }
    assert!(matches!(translated_token_text(r"0x1p\u0031\u0032\u0038f"),
        Cow::Owned(value) if value == "0x1p128f"));
    assert!(matches!(translated_token_text(r"1\uuuu005f0.5"),
        Cow::Owned(value) if value == "1_0.5"));
}
