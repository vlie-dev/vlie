// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Init Block ===

/// Parse init block: `init { ... }`
pub(crate) fn parse_init_block(p: &mut Parser, m: crate::parser::marker::Marker) {
    p.bump(); // init (IDENT)
    if p.at(SyntaxKind::L_BRACE) {
        if p.is_diet() {
            p.diet_skip_block();
        } else {
            crate::parser::kotlin::statements::parse_body_block(p);
        }
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
    }
    m.complete(p, SyntaxKind::KT_INIT_BLOCK);
}
