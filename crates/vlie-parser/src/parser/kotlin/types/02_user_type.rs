// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === User Type ===

/// Parse a user (class) type: `com.example.Foo<Bar, Baz>`
pub(crate) fn parse_user_type(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    parse_simple_user_type(p);
    // Qualified: Foo.Bar.Baz
    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
        p.bump(); // .
        parse_simple_user_type(p);
    }
    m.complete(p, SyntaxKind::KT_USER_TYPE)
}

/// Parse a single segment: `Foo<T, U>`
pub(crate) fn parse_simple_user_type(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
    // Each name segment is wrapped in a KT_NAME_REF node.
    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
    p.context_error_code = saved_ctx;
    // Optional type arguments — in type context, `<` is always type args (no comparison ambiguity)
    if p.at(SyntaxKind::LT) {
        parse_type_arg_list(p);
    }
}
