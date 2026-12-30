// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::java::lookahead::is_primitive_or_void;
use vlie_common::DiagnosticKind;

/// Parse a type parameter list: `<T, U extends Bound & Bound2>`.
pub(crate) fn parse_type_param_list(p: &mut Parser) {
    debug_assert!(p.at(SyntaxKind::LT));
    let m = p.start();
    p.bump(); // '<'

    parse_type_param(p);
    while p.eat(SyntaxKind::COMMA) {
        parse_type_param(p);
    }

    p.expect_diagnostic(SyntaxKind::GT, DiagnosticKind::JExpectedGt);
    m.complete(p, SyntaxKind::TYPE_PARAM_LIST);
}

/// Parse a single type parameter: `T` or `T extends Bound & Bound2`.
pub(crate) fn parse_type_param(p: &mut Parser) {
    let m = p.start();

    // Optional annotations on type parameter: `@A T`
    // If annotations appear without a following IDENT (the name), that's J01030.
    // They still annotate the parameter, as javac attributes them.
    if p.at(SyntaxKind::AT) {
        while p.at(SyntaxKind::AT) {
            parse_type_annotation(p);
        }
        if !p.at(SyntaxKind::IDENT) {
            let missing_name = p.start();
            p.error_after_previous(DiagnosticKind::JUnexpectedInType);
            missing_name.complete(p, SyntaxKind::ERROR);
            m.complete(p, SyntaxKind::TYPE_PARAM);
            return;
        }
    }

    // Where javac finds the identifier it expected missing: before a
    // primitive keyword written as the name, else after the name.
    let mut name_missing_at = None;
    if p.at(SyntaxKind::IDENT) {
        crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedIdent);
    } else if is_primitive_or_void(p.current()) {
        // Tolerate primitive keywords as names in recovery, wrapped in NAME like
        // the well-formed IDENT path so every binding name is uniformly wrapped.
        // J01040 may follow for annotations.
        name_missing_at = Some(p.missing_token_position());
        let nm = p.start();
        p.bump();
        nm.complete(p, SyntaxKind::NAME);
    } else if !p.at(SyntaxKind::GT)
        && !p.at(SyntaxKind::COMMA)
        && !p.at(SyntaxKind::EXTENDS_KW)
        && !p.at_end()
    {
        // javac reports the identifier it expected at the end of the token
        // before.
        p.error_after_previous(DiagnosticKind::JUnexpectedInTypeParameterList);
        p.bump_any();
        m.complete(p, SyntaxKind::ERROR);
        return;
    } else if !p.at_end() {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
    }

    // Annotation after the type param name is unexpected — J01040, which
    // javac reports where the parameter breaks: at the identifier it expected
    // in place of a primitive keyword, else at the `,` or `>` it expected
    // after the name.
    if p.at(SyntaxKind::AT) {
        let at = name_missing_at.unwrap_or_else(|| p.missing_token_position());
        let em = p.start();
        p.error_found_at(DiagnosticKind::JUnexpectedInTypeParams, at);
        while p.at(SyntaxKind::AT) {
            parse_type_annotation(p);
        }
        em.complete(p, SyntaxKind::ERROR);
    } else if let Some(at) = name_missing_at {
        p.error_found_at(DiagnosticKind::JExpectedIdent, at);
    }

    if p.at(SyntaxKind::EXTENDS_KW) {
        parse_type_bound(p);
    }

    m.complete(p, SyntaxKind::TYPE_PARAM);
}

/// Parse a type bound: `extends Type & Type & ...`.
pub(crate) fn parse_type_bound(p: &mut Parser) {
    debug_assert!(p.at(SyntaxKind::EXTENDS_KW));
    let m = p.start();
    p.bump(); // 'extends'

    require_type(p);
    while p.eat(SyntaxKind::AMP) {
        require_type(p);
    }

    m.complete(p, SyntaxKind::TYPE_BOUND);
}
