// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::JvmString;
use vlie_syntax_kind::SyntaxKind;

use vlie_lexing::lexer::java_literal::{java_char_value, java_string_value};

fn string(text: &str) -> JvmString {
    java_string_value(SyntaxKind::STRING_LITERAL, text)
}

#[test]
fn string_escapes_denote_their_characters() {
    // `%` stands for a backslash that starts a `\uXXXX` escape.
    let escaped = |s: &str| s.replace('%', "\\");
    assert_eq!(string(&escaped(r#""%u0041%uu0042""#)), "AB".into());
    assert_eq!(string(&escaped(r#""%uD83D%uDE00""#)), "\u{1F600}".into());
    assert_eq!(string(r#""a\tb\n""#), "a\tb\n".into());
    assert_eq!(string(r#""\0\377\101\08""#), "\0\u{ff}A\08".into());
    assert_eq!(string(r#""\"\'\\\s""#), "\"'\\ ".into());
    assert_eq!(string(r#""\\u0041""#), "\\u0041".into());
    assert_eq!(
        string(r#""a\uD800b""#),
        JvmString::from_units(&[0x61, 0xD800, 0x62])
    );
}

#[test]
fn character_literals_denote_one_unit() {
    let escaped = |s: &str| s.replace('%', "\\");
    let cases = [
        ("'a'", 0x61),
        ("'%n'", 0x0A),
        ("'%377'", 0xFF),
        ("'%u0041'", 0x41),
        ("'%uuD800'", 0xD800),
        ("'%u005cn'", 0x0A),
        ("''", 0),
    ];
    for (text, unit) in cases {
        assert_eq!(java_char_value(&escaped(text)), unit, "input: {text}");
    }
}

#[test]
fn text_blocks_strip_incidental_whitespace() {
    let block = "\"\"\"\n    one  \n      two\n\n    \"\"\"";
    assert_eq!(
        java_string_value(SyntaxKind::TEXT_BLOCK, block),
        "one\n  two\n\n".into()
    );
    let joined = "\"\"\"\n  a \\\n  b\\s\"\"\"";
    assert_eq!(
        java_string_value(SyntaxKind::TEXT_BLOCK, joined),
        "a b ".into()
    );
}

#[test]
fn text_block_decoder_rejects_non_whitespace_on_the_opening_line() {
    for (block, expected) in [
        ("\"\"\"bad\n x \n \"\"\"", "bad\n x \n "),
        ("\"\"\"\u{00a0}\n x \n \"\"\"", "\u{00a0}\n x \n "),
        ("\"\"\" \t\x0c\r\n x \n \"\"\"", "x\n"),
        ("\"\"\"\\u0009\n x \n \"\"\"", "x\n"),
    ] {
        assert_eq!(
            java_string_value(SyntaxKind::TEXT_BLOCK, block),
            expected.into(),
            "{block:?}"
        );
    }
}
