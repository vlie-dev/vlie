// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::borrow::Cow;

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;
use vlie_parser::lexer::kotlin_literal::kotlin_integer_value;

use crate::source_map::CstPtr;

pub(crate) fn child_node(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == kind)
}

pub(crate) fn child_nodes(node: &SyntaxNode, kind: SyntaxKind) -> Vec<SyntaxNode> {
    node.children().filter(|c| c.kind() == kind).collect()
}

/// The left spine of the left-associative operator chain rooted at `node`,
/// outermost first: `node`, then each first child of `node`'s kind, while
/// `operator` reads an operator off it. Empty when `node` itself has none.
///
/// The parser builds `a + b + c` as `((a + b) + c)`, so a chain of `n`
/// operands nests `n - 1` levels down its first children. Lowering walks
/// this list instead of recursing down the spine, so a chain of any length
/// takes one level of the recursion budget, not one per operand.
pub(crate) fn left_spine<Op>(
    node: &SyntaxNode,
    operator: impl Fn(&SyntaxNode) -> Option<Op>,
) -> Vec<(SyntaxNode, Op)> {
    let mut spine = Vec::new();
    let mut next = Some(node.clone());
    while let Some(link) = next.take() {
        let Some(op) = operator(&link) else {
            break;
        };
        next = link.first_child().filter(|c| c.kind() == node.kind());
        spine.push((link, op));
    }
    spine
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
                    Some(SmolStr::new(vlie_parser::identifier_name(t.text())))
                }
                _ => None,
            })
        })
    {
        return Some(name);
    }
    node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
            Some(SmolStr::new(vlie_parser::identifier_name(t.text())))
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
    let raw = text.trim_end_matches(['l', 'L']);
    let digits: Cow<'_, str> = if raw.contains('_') {
        Cow::Owned(raw.replace('_', ""))
    } else {
        Cow::Borrowed(raw)
    };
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
        (digits.as_ref(), 10)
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

/// The value of a signed Kotlin integer literal and whether it overflowed
/// `Long.MAX_VALUE`. Any value past `Long`'s range — including
/// `9223372036854775808`, which `kotlinc` rejects with
/// `INT_LITERAL_OUT_OF_RANGE` (`K00016`) even under unary minus — saturates to
/// `i64::MAX` with `overflowed = true`, so no downstream check reads an
/// overflowed literal as zero or as `IntLiteral` while constant evaluation
/// rejects it via `Body::overflowing_literals`.
pub(crate) fn parse_kotlin_int_literal_checked(text: &str) -> (i64, bool) {
    match kotlin_integer_value(text).and_then(|value| i64::try_from(value).ok()) {
        Some(v) => (v, false),
        None => (i64::MAX, true),
    }
}

/// The value of an unsigned Kotlin integer literal and whether it overflowed
/// `ULong.MAX_VALUE`. One past 64 bits, which Kotlin rejects (K00016),
/// saturates to `u64::MAX` with `overflowed = true`.
pub(crate) fn parse_kotlin_unsigned_literal_checked(text: &str) -> (u64, bool) {
    match kotlin_integer_value(text) {
        Some(v) => (v, false),
        None => (u64::MAX, true),
    }
}

#[cfg(test)]
pub(crate) fn parse_kotlin_int_literal(text: &str) -> i64 {
    parse_kotlin_int_literal_checked(text).0
}

#[cfg(test)]
pub(crate) fn parse_kotlin_unsigned_literal(text: &str) -> u64 {
    parse_kotlin_unsigned_literal_checked(text).0
}

pub(crate) fn ptr_of(node: &SyntaxNode) -> CstPtr {
    CstPtr::new(node.text_range(), node.kind())
}

#[cfg(test)]
mod tests {
    use super::{parse_java_int_literal, parse_kotlin_int_literal, parse_kotlin_unsigned_literal};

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
        assert_eq!(parse_kotlin_int_literal("0xFFFF_FFFF_FFFF_FFFF"), i64::MAX);
        assert_eq!(parse_kotlin_int_literal("0x8000_0000_0000_0000"), i64::MAX);
        assert_eq!(parse_kotlin_int_literal("99999999999999999999"), i64::MAX);
        assert_eq!(
            parse_kotlin_unsigned_literal("99999999999999999999u"),
            u64::MAX
        );
        assert_eq!(parse_kotlin_int_literal("0b1010_1010"), 0xaa);
        assert_eq!(parse_kotlin_int_literal("1_000L"), 1000);
        assert_eq!(
            parse_kotlin_int_literal("0123"),
            123,
            "Kotlin has no octal literals"
        );
        assert_eq!(parse_kotlin_int_literal("9223372036854775807L"), i64::MAX);
        assert_eq!(parse_kotlin_int_literal("9223372036854775808"), i64::MAX);
        assert_eq!(parse_kotlin_int_literal("9223372036854775808L"), i64::MAX);
    }

    #[test]
    fn kotlin_unsigned_literals_keep_all_64_bits() {
        assert_eq!(parse_kotlin_unsigned_literal("1u"), 1);
        assert_eq!(
            parse_kotlin_unsigned_literal("0xFFFF_FFFF_FFFF_FFFFuL"),
            u64::MAX
        );
        assert_eq!(parse_kotlin_unsigned_literal("4294967296U"), 4_294_967_296);
        assert_eq!(parse_kotlin_unsigned_literal("0b1u"), 1);
    }
}
