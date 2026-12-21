// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

use crate::source_map::CstPtr;

pub(crate) fn child_node(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == kind)
}

pub(crate) fn child_nodes(node: &SyntaxNode, kind: SyntaxKind) -> Vec<SyntaxNode> {
    node.children().filter(|c| c.kind() == kind).collect()
}

/// Whether a `TYPE_PATTERN` declares its variable `final`
/// (`o instanceof final String s`).
///
/// A pattern variable is otherwise an ordinary, mutable local: JEP 394 made
/// pattern matching for `instanceof` final in Java 16 and dropped the implicit
/// finality the earlier previews gave these, so `if (o instanceof Obj x) { x =
/// other; }` compiles. Treating every pattern variable as `final` reported
/// J21006 on it.
pub(crate) fn pattern_is_final(type_pattern: &SyntaxNode) -> bool {
    child_node(type_pattern, SyntaxKind::MODIFIER_LIST).is_some_and(|ml| {
        ml.children_with_tokens()
            .any(|it| matches!(it, rowan::NodeOrToken::Token(t) if t.text() == "final"))
    })
}

/// The value expression of a `KT_VALUE_ARG`. For a named argument `name = expr`
/// the leading `name` is a `KT_NAME_REF` label node — skip it so we lower the
/// actual expression. A value expression is never itself a `KT_NAME_REF`.
pub(crate) fn kt_value_arg_expr(arg: &SyntaxNode) -> Option<SyntaxNode> {
    arg.children().find(|c| c.kind() != SyntaxKind::KT_NAME_REF)
}

/// The `name` label of a `KT_VALUE_ARG` (`name = expr`), or `None` for a
/// positional argument. See [`kt_value_arg_expr`] for the label/value split.
pub(crate) fn kt_value_arg_name(arg: &SyntaxNode) -> Option<SmolStr> {
    arg.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        .and_then(|n| node_ident_text(&n))
}

/// Kotlin's backtick escaping (`` `when` ``, used to name a declaration or
/// reference one after a Kotlin keyword, or one containing characters an
/// ordinary identifier can't) does not change the identifier itself — it is
/// purely syntax for spelling a name that would otherwise collide with a
/// keyword. The lexer keeps the surrounding backticks as part of the raw
/// `IDENT` token text (like a string literal keeps its quotes), so this must
/// strip them before the text is used as an actual name: left unstripped,
/// every backtick-escaped reference carried its backticks into the `Name`
/// used for resolution and never matched the plain (never backticked, Java
/// has no such syntax at all) declaration it named — mockito's own
/// `` `when`(...) ``/`` `verify`(...) `` calls into `org.mockito.Mockito`
/// reported unresolved (K06004) on every use, since Java's `Mockito.when`
/// has no backticks in its name to match against.
pub(crate) fn strip_backtick_escaping(text: &str) -> &str {
    text.strip_prefix('`')
        .and_then(|t| t.strip_suffix('`'))
        .unwrap_or(text)
}

pub(crate) fn node_ident_text(node: &SyntaxNode) -> Option<SmolStr> {
    // A name may be wrapped in a NAME / NAME_REF (Java) or KT_NAME / KT_NAME_REF
    // (Kotlin) node; fall back to a bare IDENT token.
    if let Some(name) = node
        .children()
        .find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::NAME
                    | SyntaxKind::NAME_REF
                    | SyntaxKind::KT_NAME
                    | SyntaxKind::KT_NAME_REF
            )
        })
        .and_then(|n| {
            n.children_with_tokens().find_map(|it| match it {
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                    Some(SmolStr::new(strip_backtick_escaping(t.text())))
                }
                _ => None,
            })
        })
    {
        return Some(name);
    }
    node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
            Some(SmolStr::new(strip_backtick_escaping(t.text())))
        }
        _ => None,
    })
}

/// The range of the identifier [`node_ident_text`] reads.
pub(crate) fn node_ident_range(node: &SyntaxNode) -> Option<rowan::TextRange> {
    let ident = |n: &SyntaxNode| {
        n.children_with_tokens().find_map(|it| match it {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(t.text_range()),
            _ => None,
        })
    };
    node.children()
        .find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::NAME
                    | SyntaxKind::NAME_REF
                    | SyntaxKind::KT_NAME
                    | SyntaxKind::KT_NAME_REF
            )
        })
        .and_then(|n| ident(&n))
        .or_else(|| ident(node))
}

/// An integer literal's digits as an unsigned number, whether it was written
/// in decimal, and whether it carries an `L` suffix. Underscores are dropped
/// and a leading `0` before more digits reads as octal (JLS 3.10.1).
fn integer_literal_digits(text: &str) -> (u64, bool, bool) {
    let is_long = text.ends_with(['l', 'L']);
    let digits = text.trim_end_matches(['l', 'L']).replace('_', "");
    let (body, radix) = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (hex, 16)
    } else if let Some(bin) = digits
        .strip_prefix("0b")
        .or_else(|| digits.strip_prefix("0B"))
    {
        (bin, 2)
    } else if let Some(oct) = digits.strip_prefix('0').filter(|s| !s.is_empty()) {
        (oct, 8)
    } else {
        (digits.as_str(), 10)
    };
    let value = u64::from_str_radix(body, radix).unwrap_or(0);
    (value, radix == 10, is_long)
}

/// The value of a Java integer literal (JLS 3.10.1). A hexadecimal, octal or
/// binary literal denotes its bits as a two's-complement `int`, or `long` with
/// an `L` suffix, so `0xFFFFFFFF` is `-1`; a decimal one is its magnitude,
/// which a unary minus may negate.
pub(crate) fn parse_java_int_literal(text: &str) -> i64 {
    match integer_literal_digits(text) {
        // JLS 3.10.1 permits 2^63 as the operand of unary minus. Preserve
        // its bits so Java's wrapping negation produces Long.MIN_VALUE.
        (value, true, true) if value == i64::MIN.unsigned_abs() => i64::MIN,
        (value, true, _) => i64::try_from(value).unwrap_or(0),
        (bits, false, true) => bits as i64,
        (bits, false, false) => i64::from(bits as u32 as i32),
    }
}

/// The value of a Kotlin integer literal: its magnitude in any radix, or `0`
/// past `Long`'s range, which Kotlin rejects.
pub(crate) fn parse_kotlin_int_literal(text: &str) -> i64 {
    i64::try_from(integer_literal_digits(text).0).unwrap_or(0)
}

pub(crate) fn parse_float_literal(text: &str) -> f64 {
    text.trim_end_matches(['f', 'F', 'd', 'D'])
        .replace('_', "")
        .parse()
        .unwrap_or(0.0)
}

pub(crate) fn parse_float32_literal(text: &str) -> f32 {
    text.trim_end_matches(['f', 'F'])
        .replace('_', "")
        .parse()
        .unwrap_or(0.0)
}

/// The UTF-16 code unit a character literal denotes: its escape sequence
/// (JLS 3.10.7, Kotlin's `\$` among them), an octal escape included, or the
/// Unicode escape (JLS 3.3) it is written as.
pub(crate) fn parse_char_literal(text: &str) -> u16 {
    let inner = text
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .unwrap_or(text);
    let Some(rest) = inner.strip_prefix('\\') else {
        let mut unit = [0u16; 2];
        return inner
            .chars()
            .next()
            .map_or(0, |c| c.encode_utf16(&mut unit)[0]);
    };
    match rest.chars().next() {
        Some('n') => 0x0a,
        Some('t') => 0x09,
        Some('r') => 0x0d,
        Some('b') => 0x08,
        Some('f') => 0x0c,
        Some('s') => 0x20,
        Some(c @ ('\\' | '\'' | '"' | '$')) => c as u16,
        Some('0'..='7') => u16::from_str_radix(rest, 8).unwrap_or(0),
        Some('u') => u16::from_str_radix(rest.trim_start_matches('u'), 16).unwrap_or(0),
        _ => 0,
    }
}

pub(crate) fn ptr_of(node: &SyntaxNode) -> CstPtr {
    CstPtr::new(node.text_range(), node.kind())
}

#[cfg(test)]
mod tests {
    use super::{parse_char_literal, parse_java_int_literal, parse_kotlin_int_literal};

    #[test]
    fn char_escapes_keep_distinct_values() {
        assert_eq!(parse_char_literal(r"'\013'"), 0x0b);
        assert_eq!(parse_char_literal(r"'\0'"), 0);
        assert_eq!(parse_char_literal(r"'\377'"), 0xff);
        assert_eq!(parse_char_literal(r"'\f'"), 0x0c);
        assert_eq!(parse_char_literal(r"'\b'"), 0x08);
        assert_eq!(parse_char_literal(r"'\s'"), 0x20);
        assert_eq!(parse_char_literal(r"'\''"), 0x27);
        assert_eq!(parse_char_literal(r"'\u0085'"), 0x85);
        assert_eq!(parse_char_literal(r"'\uuD800'"), 0xd800);
        assert_eq!(parse_char_literal("'é'"), 0xe9);
    }

    #[test]
    fn java_non_decimal_int_literals_denote_their_bits() {
        assert_eq!(parse_java_int_literal("0xFFFFFFFF"), -1);
        assert_eq!(parse_java_int_literal("0xFFFF_FFFF_FFFF_FFFFL"), -1);
        assert_eq!(parse_java_int_literal("0b1010_1010"), 0xaa);
        assert_eq!(parse_java_int_literal("0_17"), 15);
        assert_eq!(parse_java_int_literal("0"), 0);
        assert_eq!(parse_java_int_literal("1_000"), 1000);
        assert_eq!(parse_java_int_literal("2147483648"), 2_147_483_648);
    }

    #[test]
    fn kotlin_int_literals_keep_their_magnitude() {
        assert_eq!(parse_kotlin_int_literal("0xFFFFFFFF"), 4_294_967_295);
        assert_eq!(parse_kotlin_int_literal("0xFFFF_FFFF_FFFF_FFFF"), 0);
        assert_eq!(parse_kotlin_int_literal("0b1010_1010"), 0xaa);
        assert_eq!(parse_kotlin_int_literal("1_000L"), 1000);
    }
}
