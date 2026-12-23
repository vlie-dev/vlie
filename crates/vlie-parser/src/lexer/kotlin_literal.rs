// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The values the pieces of a Kotlin string template denote: a literal part's
//! characters once its escapes are interpreted, and the name a `$name`
//! reference reads. Kotlin escapes differ from Java's: no octal escape, a `$`
//! escape, and none at all in a raw `"""` string, so Kotlin keeps a decoder of
//! its own.

use vlie_common::JvmString;

/// The string the `STRING_TEMPLATE_PART` token `text` denotes. A part of
/// a raw `"""` string, `multi_line`, holds no escapes; a part of a quoted
/// string interprets `\t`, `\b`, `\n`, `\r`, `\'`, `\"`, `\\`, `\$` and
/// `\uXXXX`. An escape the lexer reported as invalid keeps its characters as
/// written. A `\uXXXX` is one UTF-16 unit, a lone surrogate included.
pub fn kotlin_template_part_value(text: &str, multi_line: bool) -> JvmString {
    if multi_line || !text.contains('\\') {
        return text.into();
    }
    let mut units = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let Some((unit, len)) = decode_escape(rest) else {
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
            rest = &rest[c.len_utf8()..];
            continue;
        };
        units.push(unit);
        rest = &rest[len..];
    }
    JvmString::from_units(&units)
}

/// The UTF-16 unit the `CHAR_LITERAL` token `text` denotes, the first for
/// malformed text, or zero for an empty literal.
pub fn kotlin_char_value(text: &str) -> u16 {
    let body = text.strip_prefix('\'').unwrap_or(text);
    let body = body.strip_suffix('\'').unwrap_or(body);
    if let Some((unit, _)) = decode_escape(body) {
        return unit;
    }
    body.encode_utf16().next().unwrap_or(0)
}

/// The magnitude of a Kotlin integer literal in decimal, hexadecimal or
/// binary, any `u` and `L` suffix dropped, or `None` past 64 bits. Kotlin has
/// no octal literals, so `0123`, which it rejects, reads as decimal.
pub fn kotlin_integer_value(text: &str) -> Option<u64> {
    let digits = text
        .trim_end_matches(['l', 'L'])
        .trim_end_matches(['u', 'U'])
        .replace('_', "");
    let prefixed = |lower, upper| {
        digits
            .strip_prefix(lower)
            .or_else(|| digits.strip_prefix(upper))
    };
    let (digits, radix) = if let Some(hex) = prefixed("0x", "0X") {
        (hex, 16)
    } else if let Some(binary) = prefixed("0b", "0B") {
        (binary, 2)
    } else {
        (digits.as_str(), 10)
    };
    u64::from_str_radix(digits, radix).ok()
}

/// The unit the escape at the start of `text` denotes and its length in bytes.
fn decode_escape(text: &str) -> Option<(u16, usize)> {
    let escape = text.strip_prefix('\\')?;
    let unit = match escape.chars().next()? {
        't' => 0x09,
        'b' => 0x08,
        'n' => 0x0A,
        'r' => 0x0D,
        c @ ('\'' | '"' | '\\' | '$') => c as u16,
        'u' => {
            let hex = escape.get(1..5)?;
            if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            return Some((u16::from_str_radix(hex, 16).ok()?, 6));
        }
        _ => return None,
    };
    Some((unit, 2))
}

/// The name the `STRING_REF` token `text`, `$name`, `$$name` or
/// `` $`a name` ``, reads.
pub fn kotlin_string_ref_name(text: &str) -> &str {
    identifier_name(text.trim_start_matches('$'))
}

/// The name the identifier token `text` spells. Kotlin's backticks let a
/// keyword or a name with other characters stand where an identifier does,
/// and are no part of the name: `` `when` `` and `when` are one. Java has no
/// such form, so its identifiers are their own names.
pub fn identifier_name(text: &str) -> &str {
    text.strip_prefix('`')
        .and_then(|name| name.strip_suffix('`'))
        .unwrap_or(text)
}

/// Whether the `STRING_TEMPLATE_START` token `text` opens a raw `"""`
/// string, `"""` or `$$"""`.
pub fn kotlin_template_is_raw(text: &str) -> bool {
    text.trim_start_matches('$') == "\"\"\""
}

#[cfg(test)]
mod tests {
    use vlie_common::JvmString;

    use super::{
        kotlin_char_value, kotlin_integer_value, kotlin_string_ref_name, kotlin_template_is_raw,
        kotlin_template_part_value,
    };

    #[test]
    fn quoted_parts_interpret_kotlin_escapes() {
        let part = |text| kotlin_template_part_value(text, false);
        assert_eq!(part(r"a\tb\$c\\"), "a\tb$c\\".into());
        assert_eq!(part(r"\u00410"), "A0".into());
        assert_eq!(part(r"\101\f"), r"\101\f".into());
        assert_eq!(kotlin_template_part_value(r"a\tb", true), r"a\tb".into());
    }

    #[test]
    fn quoted_parts_pair_surrogates_and_keep_lone_ones() {
        let part = |text| kotlin_template_part_value(text, false);
        assert_eq!(part(r"\uD83C\uDF09F"), "\u{1F309}F".into());
        assert_eq!(
            part(r"\uD83C-\uDF09"),
            JvmString::from_units(&[0xD83C, 0x2D, 0xDF09])
        );
    }

    #[test]
    fn character_literals_denote_one_unit() {
        let cases = [
            (r"'a'", 0x61),
            (r"'\n'", 0x0A),
            (r"'\''", 0x27),
            (r"'\$'", 0x24),
            (r"'\uD800'", 0xD800),
            ("''", 0),
        ];
        for (text, unit) in cases {
            assert_eq!(kotlin_char_value(text), unit, "input: {text}");
        }
    }

    #[test]
    fn integers_keep_all_64_bits_and_have_no_octal_form() {
        let cases = [
            ("0123", Some(123)),
            ("1_000L", Some(1000)),
            ("0b1010_1010", Some(0xAA)),
            ("0xFFFF_FFFF_FFFF_FFFFuL", Some(u64::MAX)),
            ("18446744073709551616u", None),
        ];
        for (text, value) in cases {
            assert_eq!(kotlin_integer_value(text), value, "input: {text}");
        }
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
