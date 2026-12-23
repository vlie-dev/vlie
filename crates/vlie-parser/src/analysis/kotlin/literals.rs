// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K00016 — KIntegerOverflow
//! K00018 — KFloatOverflow
//! K00019 — KFloatUnderflow
//!
//! Kotlin integer literals: `INT_LITERAL` (32-bit, or unsigned `u`/`U` with no long
//! marker), `LONG_LITERAL` (64-bit, `L`/`l` suffix, optionally preceded by
//! `u`/`U` for `ULong`). An unsigned literal that does not fit `UInt` promotes
//! to `ULong`, so every unsigned literal is checked against `0..=u64::MAX`.
//! Float literals: `FLOAT_LITERAL` (`f`/`F` suffix), `DOUBLE_LITERAL` (no suffix, or `d`/`D`).

use std::borrow::Cow;
use std::num::IntErrorKind;

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::parser::SyntaxNode;

fn kt_integer_overflow(text: &str, kind: SyntaxKind) -> bool {
    let normalized = without_underscores(text);
    let normalized = normalized.as_ref();

    // Unsigned literals (`u`, `uL`, `lu`) promote from `UInt` to `ULong`, so the
    // only overflow is a value that does not fit in 64 bits, in any radix.
    if let Some(unsigned) = strip_unsigned_suffix(normalized) {
        let (radix, digits) = split_radix_prefix(unsigned);
        return u64_overflows(digits, radix);
    }

    if kind == SyntaxKind::LONG_LITERAL {
        // Strip `l`/`L` suffix — lexer includes it in the token text.
        let digits_part = strip_ascii_suffix(normalized, 'l');
        let (radix, digits) = if let Some(hex) = strip_ascii_prefix(digits_part, "0x") {
            (16u32, hex)
        } else if let Some(bin) = strip_ascii_prefix(digits_part, "0b") {
            (2u32, bin)
        } else {
            (10u32, digits_part)
        };
        if digits.is_empty() {
            return false;
        }
        // For hex/binary Long, any 64-bit bit pattern is valid (0x8000000000000000 = Long.MIN_VALUE).
        if radix != 10 {
            return match u64::from_str_radix(digits, radix) {
                Ok(_) => false,
                Err(e) => matches!(
                    e.kind(),
                    IntErrorKind::PosOverflow | IntErrorKind::NegOverflow
                ),
            };
        }
        return match i64::from_str_radix(digits, radix) {
            Ok(_) => false,
            Err(e) => matches!(
                e.kind(),
                IntErrorKind::PosOverflow | IntErrorKind::NegOverflow
            ),
        };
    }

    let (radix, digits): (u32, &str) = if let Some(hex) = strip_ascii_prefix(normalized, "0x") {
        (16, hex)
    } else if let Some(bin) = strip_ascii_prefix(normalized, "0b") {
        (2, bin)
    } else {
        (10, normalized)
    };

    if digits.is_empty() {
        return false;
    }

    // Hex/binary integer literals without `L` are promoted to Long when they
    // don't fit in Int, so the valid range is the full 64-bit unsigned pattern.
    // Only flag if the bit string doesn't fit in 64 bits at all.
    if radix != 10 {
        return match u64::from_str_radix(digits, radix) {
            Ok(_) => false,
            Err(e) => matches!(
                e.kind(),
                IntErrorKind::PosOverflow | IntErrorKind::NegOverflow
            ),
        };
    }

    // Decimal integer literals without `L` are promoted to Long when too large
    // for Int (Kotlin infers the type). Only flag when the value exceeds Long.MAX_VALUE.
    match i64::from_str_radix(digits, radix) {
        Ok(_) => false,
        Err(e) => matches!(
            e.kind(),
            IntErrorKind::PosOverflow | IntErrorKind::NegOverflow
        ),
    }
}

#[cfg(test)]
fn kt_float_overflow(text: &str) -> bool {
    kt_float_range(text).overflow
}

#[cfg(test)]
fn kt_float_underflow(text: &str) -> bool {
    kt_float_range(text).underflow
}

fn without_underscores(text: &str) -> Cow<'_, str> {
    if text.as_bytes().contains(&b'_') {
        Cow::Owned(text.replace('_', ""))
    } else {
        Cow::Borrowed(text)
    }
}

fn strip_unsigned_suffix(text: &str) -> Option<&str> {
    ["ul", "lu", "u"].iter().find_map(|suffix| {
        let index = text.len().checked_sub(suffix.len())?;
        let candidate = text.get(index..)?;
        candidate
            .eq_ignore_ascii_case(suffix)
            .then(|| &text[..index])
    })
}

fn split_radix_prefix(text: &str) -> (u32, &str) {
    if let Some(hex) = strip_ascii_prefix(text, "0x") {
        (16, hex)
    } else if let Some(bin) = strip_ascii_prefix(text, "0b") {
        (2, bin)
    } else {
        (10, text)
    }
}

fn u64_overflows(digits: &str, radix: u32) -> bool {
    !digits.is_empty()
        && matches!(
            u64::from_str_radix(digits, radix),
            Err(ref e) if matches!(e.kind(), IntErrorKind::PosOverflow | IntErrorKind::NegOverflow)
        )
}

fn strip_ascii_suffix(text: &str, suffix: char) -> &str {
    if let Some((index, last)) = text.char_indices().next_back()
        && last.eq_ignore_ascii_case(&suffix)
    {
        return &text[..index];
    }
    text
}

fn strip_ascii_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let candidate = text.get(..prefix.len())?;
    if candidate.eq_ignore_ascii_case(prefix) {
        text.get(prefix.len()..)
    } else {
        None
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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FloatRange {
    overflow: bool,
    underflow: bool,
}

fn kt_float_range(text: &str) -> FloatRange {
    let normalized = without_underscores(text);
    let parse_text = strip_float_suffix(normalized.as_ref());
    let is_positive_literal = !parse_text.starts_with('-');
    match parse_text.parse::<f64>() {
        Ok(value) => FloatRange {
            overflow: value.is_infinite(),
            underflow: is_positive_literal && value.is_subnormal(),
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
        &[DiagnosticKind::KIntegerOverflow]
    }

    fn name(&self) -> &'static str {
        "KIntegerOverflow"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        for child in node.children_with_tokens() {
            let Some(tok) = child.into_token() else {
                continue;
            };
            let kind = tok.kind();
            if !matches!(kind, SyntaxKind::INT_LITERAL | SyntaxKind::LONG_LITERAL) {
                continue;
            }
            if kt_integer_overflow(tok.text(), kind) {
                out.push(Diagnostic::new(
                    DiagnosticKind::KIntegerOverflow,
                    tok.text_range(),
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
        &[DiagnosticKind::KFloatOverflow]
    }

    fn name(&self) -> &'static str {
        "KFloatOverflow"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        for child in node.children_with_tokens() {
            let Some(tok) = child.into_token() else {
                continue;
            };
            if !matches!(
                tok.kind(),
                SyntaxKind::FLOAT_LITERAL | SyntaxKind::DOUBLE_LITERAL
            ) {
                continue;
            }
            if kt_float_overflow(tok.text()) {
                out.push(Diagnostic::new(
                    DiagnosticKind::KFloatOverflow,
                    tok.text_range(),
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
        &[DiagnosticKind::KFloatUnderflow]
    }

    fn name(&self) -> &'static str {
        "KFloatUnderflow"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        for child in node.children_with_tokens() {
            let Some(tok) = child.into_token() else {
                continue;
            };
            if !matches!(
                tok.kind(),
                SyntaxKind::FLOAT_LITERAL | SyntaxKind::DOUBLE_LITERAL
            ) {
                continue;
            }
            if kt_float_underflow(tok.text()) {
                out.push(Diagnostic::new(
                    DiagnosticKind::KFloatUnderflow,
                    tok.text_range(),
                ));
            }
        }
    }
}

pub(super) struct FloatRangeCheck;

impl SyntaxCheck for FloatRangeCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KFloatOverflow,
            DiagnosticKind::KFloatUnderflow,
        ]
    }

    fn name(&self) -> &'static str {
        "KFloatRange"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        for child in node.children_with_tokens() {
            let Some(tok) = child.into_token() else {
                continue;
            };
            if !matches!(
                tok.kind(),
                SyntaxKind::FLOAT_LITERAL | SyntaxKind::DOUBLE_LITERAL
            ) {
                continue;
            }
            let range = kt_float_range(tok.text());
            if range.overflow {
                out.push(Diagnostic::new(
                    DiagnosticKind::KFloatOverflow,
                    tok.text_range(),
                ));
            }
            if range.underflow {
                out.push(Diagnostic::new(
                    DiagnosticKind::KFloatUnderflow,
                    tok.text_range(),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;

    fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        use crate::parser::AstNode;
        let parse = crate::parser::parse_kotlin(source, crate::parser::ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = crate::analysis::ParentMap::build(&root);
        crate::analysis::run_checks(
            &root,
            &parent_map,
            vlie_common::FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            vlie_common::TargetVersions::default(),
        )
    }

    #[test]
    fn integer_overflow_detected() {
        // 99999999999999999 exceeds Long.MAX_VALUE (9223372036854775807)
        let diags = check_kotlin("val x = 99999999999999999999", IntegerOverflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KIntegerOverflow);
    }

    #[test]
    fn long_range_int_ok() {
        // Kotlin auto-promotes to Long when the value exceeds Int range but fits in Long.
        let diags = check_kotlin("val x = 99999999999999", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn normal_int_ok() {
        let diags = check_kotlin("val x = 42", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn long_literal_max_ok() {
        let diags = check_kotlin("val x = 9223372036854775807L", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn long_literal_overflow_detected() {
        let diags = check_kotlin("val x = 99999999999999999999L", IntegerOverflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KIntegerOverflow);
    }

    #[test]
    fn unsigned_long_literal_not_falsely_flagged() {
        // Regression: K00016 false positive — `strip_ascii_suffix` stripped only the
        // trailing `l`/`L`, leaving a stray `u`/`U` that broke digit parsing and was
        // then misreported as overflow for every `uL` literal, however small.
        for text in [
            "val x = 10uL",
            "val x = 10Ul",
            "val x = 10ul",
            "val x = 10UL",
        ] {
            let diags = check_kotlin(text, IntegerOverflow);
            assert!(diags.is_empty(), "{text} must not be flagged");
        }
    }

    #[test]
    fn unsigned_literal_promotes_to_ulong() {
        // `4294967296u` exceeds `UInt` but promotes to `ULong`, as in `kotlinc`.
        for text in [
            "val x = 4294967295u",
            "val x = 4294967296u",
            "val x = 18446744073709551615u",
            "val x = 18446744073709551615uL",
            "val x = 0xFFFF_FFFF_FFFF_FFFFu",
        ] {
            let diags = check_kotlin(text, IntegerOverflow);
            assert!(diags.is_empty(), "{text} must not be flagged");
        }
    }

    #[test]
    fn unsigned_literal_beyond_u64_detected() {
        for text in [
            "val x = 18446744073709551616u",
            "val x = 18446744073709551616uL",
            "val x = 0x1_0000_0000_0000_0000u",
        ] {
            let diags = check_kotlin(text, IntegerOverflow);
            assert_eq!(diags.len(), 1, "{text} must be flagged");
            assert_eq!(diags[0].kind, DiagnosticKind::KIntegerOverflow);
        }
    }

    #[test]
    fn float32_range_follows_kotlinc() {
        // `kotlinc` accepts `f`/`F` literals beyond `f32::MAX`; only `f64` range applies.
        for text in ["val x = 3.5e38f", "val x = 3.4e38f", "val x = 3.5e38F"] {
            let diags = check_kotlin(text, FloatRangeCheck);
            assert!(diags.is_empty(), "{text} must not be flagged");
        }
    }

    #[test]
    fn hex_int_high_bit_ok() {
        // Regression: K00016 false positive — 0x80000000 = Int.MIN_VALUE, valid Int
        let diags = check_kotlin("val x = 0x80000000", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn hex_int_max_ok() {
        // 0xFFFFFFFF = -1 as Int — valid Kotlin Int
        let diags = check_kotlin("val x = 0xFFFFFFFF", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn hex_int_overflow_detected() {
        // 0x1_0000_0000_0000_0000 exceeds u64::MAX — genuine overflow
        let diags = check_kotlin("val x = 0x10000000000000000", IntegerOverflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KIntegerOverflow);
    }

    #[test]
    fn hex_long_range_int_ok() {
        // 0x100000000 fits in Long — Kotlin auto-promotes hex literals
        let diags = check_kotlin("val x = 0x100000000", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn hex_long_high_bit_ok() {
        // 0x8000000000000000L = Long.MIN_VALUE — valid Kotlin Long
        let diags = check_kotlin("val x = 0x8000000000000000L", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn hex_long_max_ok() {
        // 0xFFFFFFFFFFFFFFFFL = -1L — valid Kotlin Long
        let diags = check_kotlin("val x = 0xFFFFFFFFFFFFFFFFL", IntegerOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn binary_int_high_bit_ok() {
        // 0b10000000000000000000000000000000 = Int.MIN_VALUE — valid Kotlin Int
        let diags = check_kotlin(
            "val x = 0b10000000000000000000000000000000",
            IntegerOverflow,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn float_overflow_detected() {
        // No `f` suffix → DOUBLE_LITERAL in Kotlin
        let diags = check_kotlin("val x = 1e1000", FloatOverflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KFloatOverflow);
    }

    #[test]
    fn normal_float_ok() {
        let diags = check_kotlin("val x = 3.14", FloatOverflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn float_underflow_detected() {
        // No `f` suffix → DOUBLE_LITERAL
        let diags = check_kotlin("val x = 1e-310", FloatUnderflow);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KFloatUnderflow);
    }

    #[test]
    fn float_underflow_to_zero_not_flagged() {
        // 1e-99999 rounds to 0.0 in f64 but is not subnormal; only subnormals are flagged
        let diags = check_kotlin("val x = 1e-99999", FloatUnderflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn normal_float_underflow_ok() {
        let diags = check_kotlin("val x = 1.0", FloatUnderflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn zero_literal_not_underflow() {
        // Regression: K00019 false positive — 0.0 is a valid Kotlin double literal
        let diags = check_kotlin("val x = 0.0", FloatUnderflow);
        assert!(diags.is_empty());
    }

    #[test]
    fn zero_float_literal_not_underflow() {
        // Regression: K00019 false positive — 0.0f is a valid Kotlin float literal
        let diags = check_kotlin("val x = 0.0f", FloatUnderflow);
        assert!(diags.is_empty());
    }
}
