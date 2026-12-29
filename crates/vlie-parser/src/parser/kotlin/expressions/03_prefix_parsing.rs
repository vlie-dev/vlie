// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Prefix Parsing Helpers ===

/// Representative (not exhaustive) set of tokens that can start a Kotlin
/// expression — attached only to give `vlie check`'s AI-agent output mode
/// (issue #318) a non-trivial `expected_tokens` hint at the "missing operand
/// after a prefix operator" recovery points. Never consulted for actual
/// parsing decisions.
pub(crate) const EXPR_START_TOKENS: &[SyntaxKind] = &[
    SyntaxKind::IDENT,
    SyntaxKind::INT_LITERAL,
    SyntaxKind::STRING_LITERAL,
    SyntaxKind::L_PAREN,
    SyntaxKind::KT_THIS_KW,
    SyntaxKind::KT_SUPER_KW,
    SyntaxKind::MINUS,
    SyntaxKind::PLUS,
    SyntaxKind::BANG,
];

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use crate::parser::parse_kotlin_expr;

    #[test]
    fn missing_unary_operand_records_expected_tokens_for_agent_mode() {
        let parsed = parse_kotlin_expr("-");
        let errors = parsed.errors();
        let err = errors
            .iter()
            .find(|d| d.kind == DiagnosticKind::KUnexpectedInExpression)
            .unwrap_or_else(|| panic!("expected KUnexpectedInExpression, got {errors:?}"));
        let context = err
            .context
            .as_ref()
            .expect("missing-operand diagnostic should carry expected-token context");
        assert!(
            context.expected_tokens.len() > 1,
            "expected a non-trivial (>1) expected-token set, got {:?}",
            context.expected_tokens
        );
    }
}
