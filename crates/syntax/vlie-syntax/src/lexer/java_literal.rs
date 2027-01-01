// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value a Java string literal or text block denotes (JLS 3.10.5 to
//! 3.10.7): its `\uXXXX` escapes translated as javac reads the source
//! (JLS 3.3), a text block's incidental whitespace stripped, and then its
//! escape sequences interpreted.

use vlie_core::JvmString;
use vlie_syntax_kind::SyntaxKind;

use crate::lexer::java_cursor::translate_unicode_escapes;

/// The string the `STRING_LITERAL` or `TEXT_BLOCK` token `text` denotes, or
/// the text inside its delimiters as written for a malformed token.
pub fn java_string_value(kind: SyntaxKind, text: &str) -> JvmString {
    let (chars, _) = translate_unicode_escapes(text);
    let translated: String = chars.into_iter().collect();
    let body = if kind == SyntaxKind::TEXT_BLOCK {
        match text_block_content(&translated) {
            Some(content) => strip_indent(&content),
            None => return strip_delimiters(&translated, "\"\"\"").into(),
        }
    } else {
        strip_delimiters(&translated, "\"").to_string()
    };
    JvmString::from_units(&translate_escapes(&body))
}

/// The UTF-16 unit the `CHAR_LITERAL` token `text` denotes (JLS 3.10.4), the
/// first for malformed text, or zero for an empty literal.
pub fn java_char_value(text: &str) -> u16 {
    let (chars, _) = translate_unicode_escapes(text);
    let translated: String = chars.into_iter().collect();
    translate_escapes(strip_delimiters(&translated, "'"))
        .first()
        .copied()
        .unwrap_or(0)
}

fn strip_delimiters<'a>(text: &'a str, delimiter: &str) -> &'a str {
    let text = text.strip_prefix(delimiter).unwrap_or(text);
    text.strip_suffix(delimiter).unwrap_or(text)
}

/// The content of a text block whose `\uXXXX` escapes are translated, from
/// after the opening delimiter's line terminator to the closing delimiter,
/// each line terminator read as `\n`, or `None` for a malformed block.
pub fn text_block_content(translated: &str) -> Option<String> {
    let text = translated.strip_prefix("\"\"\"")?.strip_suffix("\"\"\"")?;
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let (_, content) = normalized.split_once('\n')?;
    Some(content.to_string())
}

/// Java's `Character.isWhitespace`: the space separators but the no-break
/// ones, the line and paragraph separators, and the ASCII controls `\t`
/// through `\r` and `\u001C` through `\u001F`.
pub fn is_white(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | '\u{001C}'..='\u{001F}'
            | ' '
            | '\u{1680}'
            | '\u{2000}'..='\u{2006}'
            | '\u{2008}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

/// The leading whitespace characters of `line`.
pub fn indent(line: &str) -> usize {
    line.chars().take_while(|c| is_white(*c)).count()
}

/// Whether `line` holds only whitespace.
pub fn is_blank(line: &str) -> bool {
    line.chars().all(is_white)
}

/// `content` with its incidental whitespace stripped, as `String.stripIndent`
/// strips a text block (JLS 3.10.6): every line loses the least indentation
/// of the non-blank lines and the last line, which holds the closing
/// delimiter, and its trailing whitespace; a blank line becomes empty.
fn strip_indent(content: &str) -> String {
    let lines: Vec<&str> = content.split('\n').collect();
    let last = lines.last().map_or(0, |l| indent(l));
    let outdent = lines
        .iter()
        .filter(|l| !is_blank(l))
        .map(|l| indent(l))
        .fold(last, usize::min);
    lines
        .iter()
        .map(|line| {
            if is_blank(line) {
                String::new()
            } else {
                let kept: String = line.chars().skip(outdent).collect();
                kept.trim_end_matches(is_white).to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `body` with its escape sequences interpreted (JLS 3.10.7): the simple
/// escapes, an octal escape of up to three digits whose first is `0` to `3`,
/// and a backslash before a line terminator, which a text block uses to join
/// lines and which stands for nothing. A `\u` the translation left is a lone
/// surrogate.
fn translate_escapes(body: &str) -> Vec<u16> {
    let chars: Vec<char> = body.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != '\\' || i + 1 >= chars.len() {
            push_char(&mut out, c);
            i += 1;
            continue;
        }
        let next = chars[i + 1];
        i += 2;
        match next {
            'b' => push_char(&mut out, '\u{0008}'),
            't' => push_char(&mut out, '\t'),
            'n' => push_char(&mut out, '\n'),
            'f' => push_char(&mut out, '\u{000C}'),
            'r' => push_char(&mut out, '\r'),
            's' => push_char(&mut out, ' '),
            '"' | '\'' | '\\' => push_char(&mut out, next),
            '\n' => {}
            '0'..='7' => {
                let max = if next <= '3' { 3 } else { 2 };
                let mut value = next.to_digit(8).unwrap_or(0);
                let mut digits = 1;
                while digits < max
                    && let Some(digit) = chars.get(i).and_then(|c| c.to_digit(8))
                {
                    value = value * 8 + digit;
                    i += 1;
                    digits += 1;
                }
                // At most `\377`, so the value is one Latin-1 character.
                push_char(&mut out, char::from_u32(value).unwrap_or_default());
            }
            'u' => {
                while chars.get(i) == Some(&'u') {
                    i += 1;
                }
                let hex = chars.get(i..i + 4).and_then(|digits| {
                    digits
                        .iter()
                        .try_fold(0u16, |unit, c| Some(unit << 4 | c.to_digit(16)? as u16))
                });
                match hex {
                    Some(surrogate) => {
                        out.push(surrogate);
                        i += 4;
                    }
                    None => {
                        push_char(&mut out, '\\');
                        push_char(&mut out, 'u');
                    }
                }
            }
            other => {
                push_char(&mut out, '\\');
                push_char(&mut out, other);
            }
        }
    }
    out
}

fn push_char(out: &mut Vec<u16>, c: char) {
    out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
}

#[cfg(test)]
mod tests {
    use vlie_core::JvmString;
    use vlie_syntax_kind::SyntaxKind;

    use super::{java_char_value, java_string_value};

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
}
