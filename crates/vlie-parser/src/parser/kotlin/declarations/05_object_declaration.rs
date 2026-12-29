// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Object Declaration ===

/// Parse object declaration: `object Name : Super { }` or `companion object { }`.
/// Only a companion may leave its name out. `no_body` marks an `expect` or
/// `external` object, whose members omit bodies.
pub(crate) fn parse_object_decl(
    p: &mut Parser,
    m: crate::parser::marker::Marker,
    is_companion: bool,
    no_body: bool,
) {
    if no_body {
        p.implicit_no_body_depth += 1;
    }
    p.bump(); // object keyword

    if p.at(SyntaxKind::IDENT) || !is_companion {
        kt_parse_declared_name(
            p,
            DiagnosticKind::KExpectedIdentifier,
            &[SyntaxKind::LT, SyntaxKind::L_PAREN, SyntaxKind::COLON],
        );
    }

    // Optional type parameters (invalid but PSI parses them for diagnostics)
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Optional primary constructor (invalid but PSI parses for diagnostics)
    if p.at(SyntaxKind::L_PAREN) || (p.at(SyntaxKind::IDENT) && p.current_text() == "constructor") {
        parse_primary_constructor(p);
    }

    // Optional supertype list
    if p.at(SyntaxKind::COLON) {
        parse_super_type_list(p);
    }

    // Optional body
    if p.at(SyntaxKind::L_BRACE) {
        parse_class_body(p);
    }

    if no_body {
        p.implicit_no_body_depth -= 1;
    }
    m.complete(p, SyntaxKind::KT_OBJECT_DECL);
}
