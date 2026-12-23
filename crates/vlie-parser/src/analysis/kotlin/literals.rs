// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K00016 — KIntegerOverflow
//! K00018 — KFloatOverflow
//! K00019 — KFloatUnderflow
//!
//! A signed literal in any radix holds at most `Long.MAX_VALUE`, an unsigned
//! one (`u`, `uL`) at most `ULong.MAX_VALUE`; kotlinc promotes an unsuffixed
//! literal past `Int` or `UInt` to the 64-bit type. A floating-point literal is
//! judged as a `Double` even with an `f` suffix, because kotlinc accepts an `f`
//! literal past the range of `Float`.

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::lexer::float_literal::double_literal_value;
use crate::lexer::kotlin_literal::kotlin_integer_value;
use crate::parser::SyntaxNode;

/// Whether the integer literal's value is out of range. The lexer reports a
/// literal with no digits or a wrong one, so malformed text is not judged here.
fn kt_integer_overflow(text: &str, kind: SyntaxKind) -> bool {
    let well_formed = {
        let digits = text
            .trim_end_matches(['l', 'L'])
            .trim_end_matches(['u', 'U']);
        match digits.get(..2) {
            Some("0x" | "0X") => digits[2..].bytes().any(|b| b.is_ascii_hexdigit()),
            Some("0b" | "0B") => {
                digits[2..].bytes().any(|b| b != b'_')
                    && digits[2..].bytes().all(|b| matches!(b, b'0' | b'1' | b'_'))
            }
            _ => true,
        }
    };
    if !well_formed {
        return false;
    }
    let value = kotlin_integer_value(text);
    match kind {
        SyntaxKind::UINT_LITERAL | SyntaxKind::ULONG_LITERAL => value.is_none(),
        _ => value.is_none_or(|v| i64::try_from(v).is_err()),
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FloatRange {
    overflow: bool,
    underflow: bool,
}

fn kt_float_range(text: &str) -> FloatRange {
    let value = double_literal_value(text.trim_end_matches(['f', 'F']));
    FloatRange {
        overflow: value.is_some_and(f64::is_infinite),
        underflow: value.is_some_and(f64::is_subnormal),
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
        super::LANGUAGES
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
            if !matches!(
                kind,
                SyntaxKind::INT_LITERAL
                    | SyntaxKind::LONG_LITERAL
                    | SyntaxKind::UINT_LITERAL
                    | SyntaxKind::ULONG_LITERAL
            ) {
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
        super::LANGUAGES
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

    /// Integer verdicts recorded from kotlinc 2.4.20, `true` for
    /// `INT_LITERAL_OUT_OF_RANGE`.
    #[test]
    fn integer_ranges_match_kotlinc() {
        let cases = [
            ("42", false),
            ("99999999999999", false),
            ("9223372036854775807L", false),
            ("9223372036854775808", true),
            ("-9223372036854775808L", true),
            ("0xFFFFFFFF", false),
            ("0x7FFFFFFFFFFFFFFF", false),
            ("0x8000000000000000L", true),
            ("0xFFFFFFFFFFFFFFFF", true),
            ("0b10000000000000000000000000000000", false),
            ("10uL", false),
            ("4294967296u", false),
            ("18446744073709551615u", false),
            ("18446744073709551616u", true),
            ("0xFFFFFFFFFFFFFFFFu", false),
            ("0x10000000000000000uL", true),
        ];
        for (literal, overflows) in cases {
            let diags = check_kotlin(&format!("val x = {literal}"), IntegerOverflow);
            let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
            let expected: &[_] = if overflows {
                &[DiagnosticKind::KIntegerOverflow]
            } else {
                &[]
            };
            assert_eq!(kinds, expected, "input: {literal}");
        }
    }

    /// The bounds of `Double` (IEEE 754) apply to an `f` literal too, since
    /// kotlinc 2.4.20 accepts one past the range of `Float`. A literal that
    /// rounds to zero is not flagged.
    #[test]
    fn floating_point_ranges_are_those_of_double() {
        use DiagnosticKind::{KFloatOverflow, KFloatUnderflow};
        let cases = [
            ("3.14", None),
            ("0.0", None),
            ("0.0f", None),
            ("1e1000", Some(KFloatOverflow)),
            ("1e39", None),
            ("3.4028235e38f", None),
            ("3.5e38f", None),
            ("1e39F", None),
            ("1e1000f", Some(KFloatOverflow)),
            ("1e-310", Some(KFloatUnderflow)),
            ("1e-40", None),
            ("1e-40f", None),
            ("1e-310f", Some(KFloatUnderflow)),
            ("1e-99999", None),
        ];
        for (literal, expected) in cases {
            let diags = check_kotlin(&format!("val x = {literal}"), FloatRangeCheck);
            let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
            assert_eq!(kinds, Vec::from_iter(expected), "input: {literal}");
        }
    }
}
