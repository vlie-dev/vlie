// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The values the pieces of a Kotlin string template denote: a literal part's
//! characters once its escapes are interpreted, and the name a `$name`
//! reference reads. Kotlin escapes differ from Java's: no octal escape, a `$`
//! escape, and none at all in a raw `"""` string, so Kotlin keeps a decoder of
//! its own.

/// The characters the `STRING_TEMPLATE_PART` token `text` denotes. A part of
/// a raw `"""` string, `multi_line`, holds no escapes; a part of a quoted
/// string interprets `\t`, `\b`, `\n`, `\r`, `\'`, `\"`, `\\`, `\$` and
/// `\uXXXX`. An escape the lexer reported as invalid keeps its characters as
/// written. An unpaired surrogate reads as U+FFFD in the resulting UTF-8 string.
pub fn kotlin_template_part_value(text: &str, multi_line: bool) -> String {
    if multi_line {
        return text.to_string();
    }
    let mut chars = text.chars();
    let mut out = String::with_capacity(text.len());
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some((decoded, rest)) = decode_escape(chars.as_str())
        {
            out.push(decoded);
            chars = rest.chars();
            continue;
        }
        out.push(ch);
    }
    out
}

fn decode_escape(text: &str) -> Option<(char, &str)> {
    let (escape, rest) = text.split_at_checked(1)?;
    let ch =
        match escape {
            "t" => '\t',
            "b" => '\u{0008}',
            "n" => '\n',
            "r" => '\r',
            "'" => '\'',
            "\"" => '"',
            "\\" => '\\',
            "$" => '$',
            "u" => {
                let (unit, rest) = decode_unicode_code_unit(rest)?;
                return Some(decode_surrogate_pair(unit, rest).unwrap_or_else(|| {
                    (char::from_u32(u32::from(unit)).unwrap_or('\u{FFFD}'), rest)
                }));
            }
            _ => return None,
        };
    Some((ch, rest))
}

fn decode_unicode_code_unit(text: &str) -> Option<(u16, &str)> {
    let (hex, rest) = text.split_at_checked(4)?;
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some((u16::from_str_radix(hex, 16).ok()?, rest))
}

fn decode_surrogate_pair(first: u16, text: &str) -> Option<(char, &str)> {
    if !(0xD800..=0xDBFF).contains(&first) {
        return None;
    }
    let (second, rest) = decode_unicode_code_unit(text.strip_prefix("\\u")?)?;
    let scalar = char::decode_utf16([first, second]).next()?.ok()?;
    Some((scalar, rest))
}

/// The name the `STRING_REF` token `text`, `$name`, `$$name` or
/// `` $`a name` ``, reads.
pub fn kotlin_string_ref_name(text: &str) -> &str {
    let name = text.trim_start_matches('$');
    name.strip_prefix('`')
        .and_then(|n| n.strip_suffix('`'))
        .unwrap_or(name)
}

/// Whether the `STRING_TEMPLATE_START` token `text` opens a raw `"""`
/// string, `"""` or `$$"""`.
pub fn kotlin_template_is_raw(text: &str) -> bool {
    text.trim_start_matches('$') == "\"\"\""
}

#[cfg(test)]
mod tests {
    use super::{kotlin_string_ref_name, kotlin_template_is_raw, kotlin_template_part_value};

    #[test]
    fn quoted_parts_interpret_kotlin_escapes() {
        // `%` stands for a backslash that starts a `\uXXXX` escape.
        let escaped = |s: &str| s.replace('%', "\\");
        assert_eq!(kotlin_template_part_value(r"a\tb\$c\\", false), "a\tb$c\\");
        assert_eq!(kotlin_template_part_value(&escaped("%u0041"), false), "A");
        assert_eq!(kotlin_template_part_value(r"\101", false), r"\101");
        assert_eq!(kotlin_template_part_value(r"a\tb", true), r"a\tb");
    }

    #[test]
    fn quoted_parts_decode_surrogate_pairs_and_preserve_following_text() {
        assert_eq!(
            kotlin_template_part_value(r"\uD83C\uDF09F", false),
            "\u{1F309}F"
        );
        assert_eq!(kotlin_template_part_value(r"\uD83C-\uDF09", false), "�-�");
    }

    #[test]
    fn references_name_their_variable() {
        assert_eq!(kotlin_string_ref_name("$name"), "name");
        assert_eq!(kotlin_string_ref_name("$$name"), "name");
        assert_eq!(kotlin_string_ref_name("$`a b`"), "a b");
        assert!(kotlin_template_is_raw("\"\"\""));
        assert!(kotlin_template_is_raw("$$\"\"\""));
        assert!(!kotlin_template_is_raw("\""));
    }
}
