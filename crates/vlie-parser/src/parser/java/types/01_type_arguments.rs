// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

/// Parse a type argument list: `<Type, Type, ...>`.
///
/// Handles `>>` splitting for nested generics (`List<Map<K,V>>`).
pub(crate) fn parse_type_arg_list(p: &mut Parser) {
    crate::parser::java::driver::run_parse_type_arg_list(p);
}

/// Speculatively check if we have `@Anno... ?` (annotated wildcard).
pub(crate) fn is_annotated_wildcard(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    while p.at(SyntaxKind::AT) && p.nth(1) != SyntaxKind::INTERFACE_KW {
        p.bump(); // @
        if p.at(SyntaxKind::IDENT) {
            p.bump();
            while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                p.bump();
                p.bump();
            }
        }
        if p.at(SyntaxKind::L_PAREN) {
            let mut depth = 1u32;
            p.bump();
            while !p.at_end() && depth > 0 {
                match p.current() {
                    SyntaxKind::L_PAREN => {
                        depth += 1;
                        p.bump();
                    }
                    SyntaxKind::R_PAREN => {
                        depth -= 1;
                        p.bump();
                    }
                    _ => {
                        p.bump();
                    }
                }
            }
        }
    }
    let result = p.at(SyntaxKind::QUESTION);
    p.rollback(cp);
    result
}

/// Expect a closing `>`. Handles `>>` → split into `>` + `>`, and `>>>` → `>` + `>>`.
pub(crate) fn expect_closing_angle(p: &mut Parser) {
    match p.current() {
        SyntaxKind::GT => {
            p.bump();
        }
        SyntaxKind::GT_GT => {
            // Split '>>' into '>' (consumed) + '>' (becomes next token)
            p.bump_split(SyntaxKind::GT, SyntaxKind::GT);
        }
        SyntaxKind::GT_GT_GT => {
            // Split '>>>' into '>' (consumed) + '>>' (becomes next token)
            p.bump_split(SyntaxKind::GT, SyntaxKind::GT_GT);
        }
        _ => {
            p.error_diagnostic(DiagnosticKind::JExpectedGt);
        }
    }
}
