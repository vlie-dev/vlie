// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Secondary Constructor ===

/// Parse secondary constructor: `constructor(params) : this/super(args) { }`
pub(crate) fn parse_secondary_constructor(p: &mut Parser, m: crate::parser::marker::Marker) {
    p.bump(); // constructor (IDENT)
    // Parameter list
    if p.at(SyntaxKind::L_PAREN) {
        parse_fun_param_list(p);
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
    }
    // Delegation call: `: this(args)` or `: super(args)`
    if p.eat(SyntaxKind::COLON) {
        let del = p.start();
        if p.at(SyntaxKind::KT_THIS_KW) || p.at(SyntaxKind::KT_SUPER_KW) {
            p.bump();
        } else {
            p.missing_token_diagnostic(DiagnosticKind::KExpectedConstructorDelegation);
        }
        if p.at(SyntaxKind::L_PAREN) {
            expressions::parse_value_arg_list_raw(p);
        }
        del.complete(p, SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL);
    }
    // Body
    if p.at(SyntaxKind::L_BRACE) {
        if p.is_diet() {
            p.diet_skip_block();
        } else {
            crate::parser::kotlin::statements::parse_body_block(p);
        }
    }
    m.complete(p, SyntaxKind::KT_SECONDARY_CONSTRUCTOR);
}
