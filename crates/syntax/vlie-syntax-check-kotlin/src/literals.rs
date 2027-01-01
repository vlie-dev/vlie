// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K00016 — KIntegerOverflow
//!
//! A signed literal in any radix holds at most `Long.MAX_VALUE`, an unsigned
//! one (`u`, `uL`) at most `ULong.MAX_VALUE`; kotlinc promotes an unsuffixed
//! literal past `Int` or `UInt` to the 64-bit type.
//!
//! Kotlinc accepts floating-point literals that round to infinity or zero
//! and representable subnormals, as covered by the Kotlin lexical fixtures.

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::lexer::kotlin_literal::kotlin_integer_value;
use vlie_syntax::parser::SyntaxNode;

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

#[cfg(test)]
mod tests {
    use vlie_diagnostics::DiagnosticKind;

    use super::*;

    fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        use vlie_syntax::parser::AstNode;
        let parse = vlie_ast_kotlin::parse_kotlin(source, vlie_syntax::parser::ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = vlie_syntax::analysis::ParentMap::build(&root);
        vlie_syntax::analysis::run_checks(
            &root,
            &parent_map,
            vlie_core::FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            vlie_core::TargetVersions::default(),
        )
    }

    /// Integer verdicts recorded from the reference kotlinc, `true` for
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
}
