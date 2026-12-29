// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

/// Parse a type argument list: `<Type, Type, ...>`.
///
/// Handles `>>` splitting for nested generics (`List<Map<K,V>>`).
pub(crate) fn parse_type_arg_list(p: &mut Parser) {
    debug_assert!(p.at(SyntaxKind::LT));
    let m = p.start();
    p.bump(); // '<'

    if !p.at(SyntaxKind::GT) {
        parse_type_arg(p);
        while p.eat(SyntaxKind::COMMA) {
            parse_type_arg(p);
        }
    }

    // Close with '>' — handle '>>' and '>>>' via bump_split
    expect_closing_angle(p);

    m.complete(p, SyntaxKind::TYPE_ARG_LIST);
}

/// Parse a single type argument (type or wildcard).
pub(crate) fn parse_type_arg(p: &mut Parser) {
    let m = p.start();
    if p.at(SyntaxKind::AT) && p.nth(1) != SyntaxKind::INTERFACE_KW && is_annotated_wildcard(p) {
        // `@Anno ?` — annotations before wildcard stay outside the wildcard in TYPE_ARG
        while p.at(SyntaxKind::AT) && p.nth(1) != SyntaxKind::INTERFACE_KW {
            parse_type_annotation(p);
        }
    }
    // A broken annotation can end short of the `?` the lookahead found past
    // it, so the wildcard is read only where one stands.
    if p.at(SyntaxKind::QUESTION) {
        parse_wildcard(p);
    } else if parse_type(p).is_none() {
        // Token can't start a type arg — J01060
        if !p.at(SyntaxKind::GT)
            && !p.at(SyntaxKind::GT_GT)
            && !p.at(SyntaxKind::GT_GT_GT)
            && !p.at(SyntaxKind::COMMA)
            && !p.at_end()
        {
            p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInTypeArgumentList);
        }
    }
    m.complete(p, SyntaxKind::TYPE_ARG);
}

/// Parse a wildcard type: `?`, `? extends T`, `? super T`.
pub(crate) fn parse_wildcard(p: &mut Parser) {
    debug_assert!(p.at(SyntaxKind::QUESTION));
    let m = p.start();
    p.bump(); // '?'

    if p.at(SyntaxKind::EXTENDS_KW) {
        p.bump(); // 'extends'
        parse_type(p);
    } else if p.at(SyntaxKind::SUPER_KW) {
        p.bump(); // 'super'
        parse_type(p);
    } else if !p.at(SyntaxKind::GT)
        && !p.at(SyntaxKind::GT_GT)
        && !p.at(SyntaxKind::GT_GT_GT)
        && !p.at(SyntaxKind::COMMA)
        && !p.at_end()
    {
        // J01062: unexpected token after '?' in wildcard type
        let em = p.start();
        if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
            p.error_diagnostic(DiagnosticKind::JUnexpectedInWildcardType);
            crate::parser::java::declarations::parse_annotation(p);
        } else {
            p.error_diagnostic(DiagnosticKind::JUnexpectedInWildcardType);
            p.bump_any();
        }
        em.complete(p, SyntaxKind::ERROR);
    }

    m.complete(p, SyntaxKind::WILDCARD_TYPE);
}

/// Speculatively check if we have `@Anno... ?` (annotated wildcard).
fn is_annotated_wildcard(p: &mut Parser) -> bool {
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
