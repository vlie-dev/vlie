// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J00028 — IntegerOverflow
//! J00029 — FloatOverflow
//! J00030 — FloatUnderflow

use std::borrow::Cow;
use std::num::IntErrorKind;

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_lexing::lexer::float_literal::{double_literal_value, float_literal_value};
use vlie_lexing::lexer::java_cursor::translated_token_text;
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::SyntaxNode;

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

fn without_underscores(text: &str) -> Cow<'_, str> {
    if text.as_bytes().contains(&b'_') {
        Cow::Owned(text.replace('_', ""))
    } else {
        Cow::Borrowed(text)
    }
}

fn has_non_zero_significand_digit(text: &str) -> bool {
    let text = text.trim_end_matches(['f', 'F', 'd', 'D']);
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return hex.split(['p', 'P']).next().is_some_and(|significand| {
            significand
                .chars()
                .any(|ch| matches!(ch, '1'..='9' | 'a'..='f' | 'A'..='F'))
        });
    }
    text.split(['e', 'E'])
        .next()
        .is_some_and(|significand| significand.chars().any(|ch| matches!(ch, '1'..='9')))
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FloatRange {
    overflow: bool,
    underflow: bool,
}

fn java_float_range(text: &str, kind: SyntaxKind) -> FloatRange {
    let has_non_zero_significand = has_non_zero_significand_digit(text);
    // Read the literal using the same correctly rounded decoder as constant
    // evaluation, including hexadecimal floating-point literals.
    let value = match kind {
        SyntaxKind::FLOAT_LITERAL => float_literal_value(text).map(f64::from),
        _ => double_literal_value(text),
    };
    FloatRange {
        overflow: value.is_some_and(f64::is_infinite),
        underflow: has_non_zero_significand && value == Some(0.0),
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
            let spelling = translated_token_text(token.text());
            if integer_overflow(&spelling, token.kind())
                && !unary_minus_min_value_literal(node, &spelling, token.kind())
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::JIntegerOverflow,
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
            let spelling = translated_token_text(token.text());
            let range = java_float_range(&spelling, token.kind());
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
