// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value a Java string literal or text block denotes (JLS 3.10.5 to
//! 3.10.7): its `\uXXXX` escapes translated as javac reads the source
//! (JLS 3.3), a text block's incidental whitespace stripped, and then its
//! escape sequences interpreted.

use vlie_common::SyntaxKind;

use crate::lexer::java_cursor::translate_unicode_escapes;

/// The characters the `STRING_LITERAL` or `TEXT_BLOCK` token `text` denotes,
/// or the text inside its delimiters as written for a malformed token. A
/// lone surrogate, which a Java string holds but a Rust one can't, reads as
/// U+FFFD, one UTF-16 unit as it is.
pub fn java_string_value(kind: SyntaxKind, text: &str) -> String {
    let (chars, _) = translate_unicode_escapes(text);
    let translated: String = chars.into_iter().collect();
    let body = if kind == SyntaxKind::TEXT_BLOCK {
        match text_block_content(&translated) {
            Some(content) => strip_indent(&content),
            None => return strip_delimiters(&translated, "\"\"\"").to_string(),
        }
    } else {
        strip_delimiters(&translated, "\"").to_string()
    };
    translate_escapes(&body)
}

fn strip_delimiters<'a>(text: &'a str, delimiter: &str) -> &'a str {
    let text = text.strip_prefix(delimiter).unwrap_or(text);
    text.strip_suffix(delimiter).unwrap_or(text)
}

/// The content of a text block whose `\uXXXX` escapes are translated, from
/// after the opening delimiter's line terminator to the closing delimiter,
/// each line terminator read as `\n`, or `None` for a malformed block.
pub(crate) fn text_block_content(translated: &str) -> Option<String> {
    let text = translated.strip_prefix("\"\"\"")?.strip_suffix("\"\"\"")?;
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let (_, content) = normalized.split_once('\n')?;
    Some(content.to_string())
}

/// Java's `Character.isWhitespace`: the space separators but the no-break
/// ones, the line and paragraph separators, and the ASCII controls `\t`
/// through `\r` and `\u001C` through `\u001F`.
pub(crate) fn is_white(c: char) -> bool {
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
pub(crate) fn indent(line: &str) -> usize {
    line.chars().take_while(|c| is_white(*c)).count()
}

/// Whether `line` holds only whitespace.
pub(crate) fn is_blank(line: &str) -> bool {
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
fn translate_escapes(body: &str) -> String {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != '\\' || i + 1 >= chars.len() {
            out.push(c);
            i += 1;
            continue;
        }
        let next = chars[i + 1];
        i += 2;
        match next {
            'b' => out.push('\u{0008}'),
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'f' => out.push('\u{000C}'),
            'r' => out.push('\r'),
            's' => out.push(' '),
            '"' | '\'' | '\\' => out.push(next),
            '\n' => {}
            '0'..='7' => {
                let max = if next <= '3' { 3 } else { 2 };
                let mut value = next.to_digit(8).unwrap_or(0);
                let mut digits = 1;
                while digits < max && i < chars.len() && ('0'..='7').contains(&chars[i]) {
                    value = value * 8 + chars[i].to_digit(8).unwrap_or(0);
                    i += 1;
                    digits += 1;
                }
                out.push(char::from_u32(value).unwrap_or('\u{FFFD}'));
            }
            'u' => {
                while i < chars.len() && chars[i] == 'u' {
                    i += 1;
                }
                i = (i + 4).min(chars.len());
                out.push('\u{FFFD}');
            }
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::java_string_value;
    use vlie_common::SyntaxKind;

    fn string(text: &str) -> String {
        java_string_value(SyntaxKind::STRING_LITERAL, text)
    }

    #[test]
    fn string_escapes_denote_their_characters() {
        // `%` stands for a backslash that starts a `\uXXXX` escape.
        let escaped = |s: &str| s.replace('%', "\\");
        assert_eq!(string(&escaped(r#""%u0041%uu0042""#)), "AB");
        assert_eq!(string(&escaped(r#""%uD83D%uDE00""#)), "\u{1F600}");
        assert_eq!(string(r#""a\tb\n""#), "a\tb\n");
        assert_eq!(string(r#""\0\377\101\08""#), "\0\u{ff}A\08");
        assert_eq!(string(r#""\"\'\\\s""#), "\"'\\ ");
        assert_eq!(string(r#""\\u0041""#), "\\u0041");
        assert_eq!(string(r#""\uD800""#).encode_utf16().count(), 1);
    }

    #[test]
    fn text_blocks_strip_incidental_whitespace() {
        let block = "\"\"\"\n    one  \n      two\n\n    \"\"\"";
        assert_eq!(
            java_string_value(SyntaxKind::TEXT_BLOCK, block),
            "one\n  two\n\n"
        );
        let joined = "\"\"\"\n  a \\\n  b\\s\"\"\"";
        assert_eq!(java_string_value(SyntaxKind::TEXT_BLOCK, joined), "a b ");
    }
}
