// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Record Components ===

pub(crate) fn parse_record_components(p: &mut Parser) {
    let m = p.start();
    let opened = p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    // `record R {}`: with no `(`, javac reads the `{` as the start of a
    // component's type and reports it there, and the body still follows,
    // so the header takes no component and leaves the `{` to the body.
    if !opened && p.at(SyntaxKind::L_BRACE) {
        // Its own fault at its own position, which the missing `(` before
        // it doesn't hide.
        p.error_beside_frontier(DiagnosticKind::JUnexpectedInRecordComponent);
        m.complete(p, SyntaxKind::PARAM_LIST);
        return;
    }
    if !p.at(SyntaxKind::R_PAREN) {
        parse_record_component(p);
        while p.eat(SyntaxKind::COMMA) {
            parse_record_component(p);
        }
    }
    // Recovery: unexpected tokens before ) in record component list (J01037)
    if !p.at(SyntaxKind::R_PAREN) && !p.at_end() && !p.at(SyntaxKind::L_BRACE) {
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::JUnexpectedInRecordComponent);
        while !p.at(SyntaxKind::R_PAREN) && !p.at_end() && !p.at(SyntaxKind::L_BRACE) {
            p.bump_any();
        }
        em.complete(p, SyntaxKind::ERROR);
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    m.complete(p, SyntaxKind::PARAM_LIST);
}

pub(crate) fn parse_record_component(p: &mut Parser) {
    let m = p.start();
    // Optional annotations and modifiers
    // Note: modifiers like `final` are illegal on record components but we still parse them
    loop {
        match p.current() {
            SyntaxKind::AT => {
                parse_annotation(p);
            }
            SyntaxKind::PUBLIC_KW
            | SyntaxKind::PRIVATE_KW
            | SyntaxKind::PROTECTED_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::NATIVE_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::TRANSIENT_KW
            | SyntaxKind::VOLATILE_KW
            | SyntaxKind::STRICTFP_KW
            | SyntaxKind::DEFAULT_KW => {
                p.bump();
            }
            SyntaxKind::IDENT => {
                let text = p.current_text();
                if text == "sealed" || text == "non" {
                    if text == "non" {
                        p.bump();
                        p.eat(SyntaxKind::MINUS);
                        if p.at(SyntaxKind::IDENT) && p.current_text() == "sealed" {
                            p.bump();
                        }
                    } else {
                        p.bump();
                    }
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    types::parse_type(p);
    // Annotations on varargs dimension
    while p.at(SyntaxKind::AT) {
        parse_annotation(p);
    }
    // Varargs
    if p.at(SyntaxKind::ELLIPSIS) {
        p.bump();
    }
    if p.at(SyntaxKind::IDENT) {
        parse_name(p, DiagnosticKind::JUnexpectedInRecordComponent);
    } else {
        // Invalid token in record component
        p.error_diagnostic(DiagnosticKind::JUnexpectedInRecordComponent);
        if !p.at_end() {
            p.bump_any();
        }
    }
    // C-style array dimensions after name: `int i[]` or `int i @A []`
    parse_extra_dims(p);
    m.complete(p, SyntaxKind::RECORD_COMPONENT);
}
