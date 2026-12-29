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
    if !opened && !can_start_param(p.current()) {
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
        p.skip_into_error(em, |p| {
            p.at(SyntaxKind::R_PAREN) || p.at(SyntaxKind::L_BRACE)
        });
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    m.complete(p, SyntaxKind::PARAM_LIST);
}

pub(crate) fn parse_record_component(p: &mut Parser) {
    let m = p.start();
    // No modifier is legal on a component (JLS 8.10.1); the syntax analysis
    // reports each.
    while parse_modifier(p).is_some() {}
    if types::parse_type(p).is_none() {
        p.error_diagnostic(DiagnosticKind::JUnexpectedInRecordComponent);
        skip_faulty_list_item(p);
        m.complete(p, SyntaxKind::RECORD_COMPONENT);
        return;
    }
    // Annotations on varargs dimension
    while p.at(SyntaxKind::AT) {
        parse_annotation(p);
    }
    // Varargs
    if p.at(SyntaxKind::ELLIPSIS) {
        p.bump();
    }
    if p.at(SyntaxKind::IDENT) || keyword_as_name(p.current()).is_some() {
        parse_name(p, DiagnosticKind::JUnexpectedInRecordComponent);
    } else {
        p.error_diagnostic(DiagnosticKind::JUnexpectedInRecordComponent);
        skip_faulty_list_item(p);
    }
    // C-style array dimensions after name: `int i[]` or `int i @A []`
    types::parse_dimensions(p);
    m.complete(p, SyntaxKind::RECORD_COMPONENT);
}
