// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Typealias ===

/// Parse typealias: `typealias Name<T> = Type`
pub(crate) fn parse_typealias_decl(p: &mut Parser, m: crate::parser::marker::Marker) {
    p.bump(); // typealias
    let saved = p
        .context_error_code
        .replace(DiagnosticKind::KExpectedTypeAliasName);
    kt_parse_name(p); // name
    p.context_error_code = saved;
    // Optional type parameters
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }
    p.kt_expect_in(SyntaxKind::EQ, DiagnosticKind::KExpectedEq);
    types::expect_type(p);
    m.complete(p, SyntaxKind::KT_TYPEALIAS_DECL);
}
