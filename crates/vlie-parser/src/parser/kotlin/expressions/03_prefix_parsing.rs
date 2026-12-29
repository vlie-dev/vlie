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

/// Parse the signature of an anonymous or named function expression after the
/// `fun` keyword, stopping before its body (`{` or `=`). Returns `true` if a
/// name was parsed (caller should complete as `KT_FUN_DECL`).
pub(crate) fn parse_anon_fun_header(p: &mut Parser<'_>) -> bool {
    while p.at(SyntaxKind::AT) {
        crate::parser::kotlin::declarations::parse_annotation(p);
    }
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }
    crate::parser::kotlin::declarations::skip_missing_receiver(p);
    let mut has_name = false;
    if p.at(SyntaxKind::IDENT) && speculate_anon_fun_has_receiver(p) {
        parse_receiver_type_for_anon_fun(p);
        if p.at(SyntaxKind::LT) {
            types::parse_type_param_list(p);
        }
        if p.at(SyntaxKind::IDENT) && p.nth(1) != SyntaxKind::COLON {
            p.bump(); // name
            has_name = true;
        }
    } else if p.at(SyntaxKind::IDENT)
        && p.nth(1) != SyntaxKind::COLON
        && p.nth(1) != SyntaxKind::DOT
    {
        p.bump(); // name
        has_name = true;
    }
    if p.at(SyntaxKind::L_PAREN) {
        crate::parser::kotlin::declarations::parse_fun_param_list(p);
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
    }
    if p.eat(SyntaxKind::COLON) {
        types::expect_type(p);
    }
    if p.at(SyntaxKind::IDENT) && p.current_text() == "where" {
        types::parse_type_constraint_list(p);
    }
    has_name
}

/// Skip the tokens of a collection literal that are no element, up to its `]`
/// or to the `;`, `}` or declaration that shows the `]` is missing.
pub(crate) fn skip_to_literal_end(p: &mut Parser) {
    p.skip_unexpected(DiagnosticKind::KUnexpectedInCollectionLiteral, |p| {
        matches!(
            p.current(),
            SyntaxKind::R_BRACKET | SyntaxKind::R_BRACE | SyntaxKind::SEMICOLON
        ) || crate::parser::kotlin::statements::declaration_on_new_line(p).is_some()
    });
}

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
