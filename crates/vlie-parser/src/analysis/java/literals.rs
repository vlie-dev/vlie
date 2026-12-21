// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J00028 — IntegerOverflow
//! J00029 — FloatOverflow
//! J00030 — FloatUnderflow

use std::borrow::Cow;
use std::num::IntErrorKind;

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::parser::SyntaxNode;

/// Check if an integer literal text overflows its type bounds.
fn integer_overflow(text: &str, kind: SyntaxKind) -> bool {
    let normalized = without_underscores(text);
    let normalized = normalized.as_ref();
    let has_long_suffix = normalized.ends_with('L') || normalized.ends_with('l');

    // Strip L suffix before checking for hex/binary/octal prefix, so that `0L`
    // is not mistakenly treated as octal (starts with `0`, len > 1 due to `L`).
    let prefix_text = if has_long_suffix {
        &normalized[..normalized.len() - 1]
    } else {
        normalized
    };

    let has_hex = prefix_text.starts_with("0x") || prefix_text.starts_with("0X");
    let has_bin = prefix_text.starts_with("0b") || prefix_text.starts_with("0B");
    let radix = if has_hex {
        16
    } else if has_bin {
        2
    } else if prefix_text.starts_with('0') && prefix_text.len() > 1 && !prefix_text.contains('.') {
        8
    } else {
        10
    };

    let parse_text = if has_hex || has_bin {
        &prefix_text[2..]
    } else if radix == 8 {
        &prefix_text[1..]
    } else {
        prefix_text
    };

    let is_decimal = radix == 10;

    match kind {
        SyntaxKind::INT_LITERAL if !has_long_suffix => {
            // int literal:
            //   decimal: signed i32 range (i32::MIN..=i32::MAX)
            //   hex/binary/octal: unsigned 32-bit range (0..=0xFFFFFFFF)
            //     per JLS §3.10.1: "The largest hexadecimal literal of type int is 0xFFFFFFFF"
            match i64::from_str_radix(parse_text, radix) {
                Ok(val) => {
                    if is_decimal {
                        val > i64::from(i32::MAX) || val < i64::from(i32::MIN)
                    } else {
                        val > 0xFFFF_FFFF_i64
                    }
                }
                Err(e) => *e.kind() == IntErrorKind::PosOverflow,
            }
        }
        SyntaxKind::INT_LITERAL | SyntaxKind::LONG_LITERAL => {
            // long literal:
            //   decimal: signed i64 range (parse succeeds ↔ fits in i64)
            //   hex/binary/octal: unsigned 64-bit range (0..=0xFFFFFFFFFFFFFFFF)
            if is_decimal {
                i64::from_str_radix(parse_text, radix).is_err()
            } else {
                u64::from_str_radix(parse_text, radix).is_err()
            }
        }
        _ => false,
    }
}

fn unary_minus_min_value_literal(node: &SyntaxNode, text: &str, kind: SyntaxKind) -> bool {
    let normalized = without_underscores(text);
    let normalized = normalized.as_ref();
    let min_value_literal = match kind {
        SyntaxKind::INT_LITERAL => normalized == "2147483648",
        SyntaxKind::LONG_LITERAL => {
            let Some(prefix_text) = normalized.strip_suffix(['L', 'l']) else {
                return false;
            };
            prefix_text == "9223372036854775808"
        }
        _ => false,
    };
    if !min_value_literal {
        return false;
    }

    let Some(parent) = node.parent() else {
        return false;
    };
    if parent.kind() != SyntaxKind::UNARY_EXPR {
        return false;
    }

    parent
        .children_with_tokens()
        .filter_map(|child| child.into_token())
        .find(|token| !token.kind().is_trivia())
        .is_some_and(|token| token.kind() == SyntaxKind::MINUS)
}

#[cfg(test)]
fn float_overflow(text: &str) -> bool {
    java_float_range(text).overflow
}

#[cfg(test)]
fn float_underflow(text: &str) -> bool {
    java_float_range(text).underflow
}

fn without_underscores(text: &str) -> Cow<'_, str> {
    if text.as_bytes().contains(&b'_') {
        Cow::Owned(text.replace('_', ""))
    } else {
        Cow::Borrowed(text)
    }
}

fn strip_float_suffix(text: &str) -> &str {
    if let Some((index, suffix)) = text.char_indices().next_back()
        && matches!(suffix, 'f' | 'F' | 'd' | 'D')
    {
        return &text[..index];
    }
    text
}

fn has_float_suffix(text: &str) -> bool {
    text.char_indices()
        .next_back()
        .is_some_and(|(_, suffix)| matches!(suffix, 'f' | 'F'))
}

fn has_non_zero_significand_digit(text: &str) -> bool {
    strip_float_suffix(text)
        .split(['e', 'E', 'p', 'P'])
        .next()
        .is_some_and(|significand| {
            significand
                .chars()
                .any(|ch| matches!(ch, '1'..='9' | 'a'..='f' | 'A'..='F'))
        })
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FloatRange {
    overflow: bool,
    underflow: bool,
}

fn java_float_range(text: &str) -> FloatRange {
    let normalized = without_underscores(text);
    let parse_text = strip_float_suffix(normalized.as_ref());
    let has_non_zero_significand = has_non_zero_significand_digit(normalized.as_ref());
    if has_float_suffix(normalized.as_ref()) {
        return match parse_text.parse::<f32>() {
            Ok(value) => FloatRange {
                overflow: value.is_infinite(),
                underflow: has_non_zero_significand && value == 0.0,
            },
            Err(_) => FloatRange {
                overflow: false,
                underflow: false,
            },
        };
    }

    match parse_text.parse::<f64>() {
        Ok(value) => FloatRange {
            overflow: value.is_infinite(),
            underflow: has_non_zero_significand && value == 0.0,
        },
        Err(_) => FloatRange {
            overflow: false,
            underflow: false,
        },
    }
}

pub(super) struct IntegerOverflow;

impl SyntaxCheck for IntegerOverflow {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JIntegerOverflow]
    }

    fn name(&self) -> &'static str {
        "IntegerOverflow"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::LITERAL_EXPR {
            return;
        }
        for child in node.children_with_tokens() {
            let Some(token) = child.into_token() else {
                continue;
            };
            if !matches!(
                token.kind(),
                SyntaxKind::INT_LITERAL | SyntaxKind::LONG_LITERAL
            ) {
                continue;
            }
            if integer_overflow(token.text(), token.kind())
                && !unary_minus_min_value_literal(node, token.text(), token.kind())
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::JIntegerOverflow,
                    token.text_range(),
                ));
            }
        }
    }
}

#[cfg(test)]
pub(super) struct FloatOverflow;

#[cfg(test)]
impl SyntaxCheck for FloatOverflow {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JFloatOverflow]
    }

    fn name(&self) -> &'static str {
        "FloatOverflow"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::LITERAL_EXPR {
            return;
        }
        for child in node.children_with_tokens() {
            let Some(token) = child.into_token() else {
                continue;
            };
            if !matches!(
                token.kind(),
                SyntaxKind::FLOAT_LITERAL | SyntaxKind::DOUBLE_LITERAL
            ) {
                continue;
            }
            let text = token.text().to_string();
            if float_overflow(&text) {
                out.push(Diagnostic::new(
                    DiagnosticKind::JFloatOverflow,
                    token.text_range(),
                ));
            }
        }
    }
}

#[cfg(test)]
pub(super) struct FloatUnderflow;

#[cfg(test)]
impl SyntaxCheck for FloatUnderflow {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JFloatUnderflow]
    }

    fn name(&self) -> &'static str {
        "FloatUnderflow"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::LITERAL_EXPR {
            return;
        }
        for child in node.children_with_tokens() {
            let Some(token) = child.into_token() else {
                continue;
            };
            if !matches!(
                token.kind(),
                SyntaxKind::FLOAT_LITERAL | SyntaxKind::DOUBLE_LITERAL
            ) {
                continue;
            }
            let text = token.text().to_string();
            if float_underflow(&text) {
                out.push(Diagnostic::new(
                    DiagnosticKind::JFloatUnderflow,
                    token.text_range(),
                ));
            }
        }
    }
}

pub(super) struct FloatRangeCheck;

impl SyntaxCheck for FloatRangeCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JFloatOverflow,
            DiagnosticKind::JFloatUnderflow,
        ]
    }

    fn name(&self) -> &'static str {
        "FloatRange"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::LITERAL_EXPR {
            return;
        }
        for child in node.children_with_tokens() {
            let Some(token) = child.into_token() else {
                continue;
            };
            if !matches!(
                token.kind(),
                SyntaxKind::FLOAT_LITERAL | SyntaxKind::DOUBLE_LITERAL
            ) {
                continue;
            }
            let range = java_float_range(token.text());
            if range.overflow {
                out.push(Diagnostic::new(
                    DiagnosticKind::JFloatOverflow,
                    token.text_range(),
                ));
            }
            if range.underflow {
                out.push(Diagnostic::new(
                    DiagnosticKind::JFloatUnderflow,
                    token.text_range(),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;
    use crate::analysis::test_support::check_java;

    #[test]
    fn big_long_detected() {
        let diags = check_java(
            "class T { long x = 999999999999999999999L; }",
            IntegerOverflow,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JIntegerOverflow);
    }

    #[test]
    fn normal_int_ok() {
        let diags = check_java("class T { int x = 42; }", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn max_int_ok() {
        let diags = check_java("class T { int x = 2147483647; }", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn overflow_int_gt_max_detected() {
        let diags = check_java("class T { int x = 2147483648; }", IntegerOverflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JIntegerOverflow);
    }

    #[test]
    fn min_int_unary_minus_ok() {
        let diags = check_java("class T { int x = -2147483648; }", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn min_long_unary_minus_ok() {
        let diags = check_java(
            "class T { long x = -9223372036854775808L; }",
            IntegerOverflow,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn max_hex_int_ok() {
        let diags = check_java("class T { int x = 0xFFFFFFFF; }", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn max_binary_int_ok() {
        let diags = check_java(
            "class T { int x = 0b11111111111111111111111111111111; }",
            IntegerOverflow,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn hex_int_exceed_unsigned_range_detected() {
        let diags = check_java("class T { int x = 0x1FFFFFFFF; }", IntegerOverflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JIntegerOverflow);
    }

    #[test]
    fn hex_long_within_unsigned_64_detected() {
        let diags = check_java("class T { long x = 0xFFFFFFFFFFFFFFFFL; }", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn hex_long_exceeds_unsigned_64_detected() {
        let diags = check_java(
            "class T { long x = 0x1FFFFFFFFFFFFFFFFL; }",
            IntegerOverflow,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JIntegerOverflow);
    }

    #[test]
    fn float_overflow_detected() {
        let diags = check_java("class T { double x = 1e1000; }", FloatOverflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JFloatOverflow);
    }

    #[test]
    fn normal_float_ok() {
        let diags = check_java("class T { double x = 3.14; }", FloatOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn float_underflow_detected() {
        let diags = check_java("class T { double x = 1e-325; }", FloatUnderflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JFloatUnderflow);
    }

    #[test]
    fn float_underflow_suffix_detected() {
        let diags = check_java("class T { float x = 1e-46f; }", FloatUnderflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JFloatUnderflow);
    }

    #[test]
    fn subnormal_double_ok() {
        let diags = check_java("class T { double x = 1e-310; }", FloatUnderflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn minimum_subnormal_double_ok() {
        let diags = check_java("class T { double x = 4.9e-324; }", FloatUnderflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn zero_literal_not_underflow() {
        let diags = check_java("class T { double x = 0e-999; }", FloatUnderflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn normal_double_ok() {
        let diags = check_java("class T { double x = 1.0; }", FloatUnderflow);
        assert!(diags.is_empty());
    }
}
