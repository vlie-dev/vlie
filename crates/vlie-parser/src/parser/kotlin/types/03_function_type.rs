// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Function Type Helpers ===

/// Consume the `suspend` modifiers of a function type and report each one past
/// the first. `suspend.Foo` names a type.
pub(crate) fn eat_suspend_modifiers(p: &mut Parser) {
    let mut first = true;
    while p.at(SyntaxKind::IDENT)
        && p.current_text() == "suspend"
        && !matches!(p.nth(1), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
    {
        if !first {
            p.error_diagnostic(DiagnosticKind::KDuplicateSuspendModifier);
        }
        first = false;
        p.bump();
    }
}

/// Whether the parser is at the `context(...)` prefix of a function type.
pub(crate) fn at_context_type_list(p: &Parser) -> bool {
    p.at(SyntaxKind::IDENT) && p.current_text() == "context" && p.nth(1) == SyntaxKind::L_PAREN
}

/// Skip stuck tokens in a function type parameter list up to `,` or `)`.
pub(crate) fn skip_to_fn_type_param_recovery(p: &mut Parser) {
    p.skip_to_recovery_point(|p| {
        matches!(
            p.current(),
            SyntaxKind::R_PAREN
                | SyntaxKind::COMMA
                | SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::SEMICOLON
        )
    });
}

/// Parse a parenthesized type: `(Type)`
pub(crate) fn parse_paren_type(p: &mut Parser) -> CompletedMarker {
    crate::parser::kotlin::driver::run_parse_paren_type(p)
}
