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

use vlie_lexing::lexer::kotlin_literal::kotlin_integer_value;
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::SyntaxNode;

/// Whether the integer literal's value is out of range. The lexer reports a
/// literal with no digits or a wrong one, so malformed text is not judged here.
fn kt_integer_overflow(text: &str, kind: SyntaxKind) -> bool {
    let well_formed = {
        let digits = text
            .trim_end_matches(['l', 'L'])
            .trim_end_matches(['u', 'U']);
        match digits.get(..2) {
            Some("0x" | "0X") => {
                digits[2..].bytes().any(|b| b.is_ascii_hexdigit())
                    && digits[2..]
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() || b == b'_')
            }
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
