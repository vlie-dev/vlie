// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Object Declaration ===

/// Parse object declaration: `object Name : Super { }` or `companion object { }`
pub(crate) fn parse_object_decl(
    p: &mut Parser,
    m: crate::parser::marker::Marker,
    modifiers: ConsumedModifiers,
) {
    p.bump(); // object keyword

    // Optional name
    if p.at(SyntaxKind::IDENT) {
        kt_parse_name(p);
    }

    // Optional type parameters (invalid but PSI parses them for diagnostics)
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Optional primary constructor (invalid but PSI parses for diagnostics)
    if at_primary_constructor(p) {
        parse_primary_constructor(p);
    }

    // Optional supertype list
    if p.at(SyntaxKind::COLON) {
        parse_super_type_list(p);
    }

    // Optional body
    if p.at(SyntaxKind::L_BRACE) {
        parse_declared_class_body(
            p,
            ClassBody {
                is_enum: false,
                is_interface: false,
                is_bodiless: modifiers.is_bodiless,
            },
        );
    }
    m.complete(p, SyntaxKind::KT_OBJECT_DECL);
}
