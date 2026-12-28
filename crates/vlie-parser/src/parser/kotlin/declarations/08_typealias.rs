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
    // An alias takes no bounds. They are one fault, reported where the `=` was
    // due, and the alias goes on after them.
    let bounded = p.at_ident("where");
    if bounded {
        p.missing_token_at_current(DiagnosticKind::KExpectedEq);
        skip_as_error(p, |p| {
            types::parse_type_constraint_list(p);
        });
    }
    if p.eat(SyntaxKind::EQ) {
        types::expect_type(p);
    } else {
        if !bounded {
            // Kotlinc points at the aliased type when the equals sign is absent.
            p.missing_token_at_current(DiagnosticKind::KExpectedEq);
        }
        recover_unassigned_type(p);
    }
    m.complete(p, SyntaxKind::KT_TYPEALIAS_DECL);
}

/// Skip the type after a missing `=`. The declaration on the next line is
/// left alone.
fn recover_unassigned_type(p: &mut Parser) {
    if p.at(SyntaxKind::IDENT)
        && crate::parser::kotlin::statements::declaration_on_new_line(p).is_some()
    {
        return;
    }
    skip_as_error(p, |p| {
        types::expect_type(p);
    });
}

/// Skip what `fragment` parses into one `ERROR` node that holds its tokens
/// and no node. The fragment may not be what it looks like, so it leaves no
/// type, parameter or name for a later stage to resolve, and no error beside
/// the one its caller reported.
fn skip_as_error(p: &mut Parser, fragment: impl FnOnce(&mut Parser)) {
    let start = p.checkpoint();
    fragment(p);
    let end = p.current_pos();
    p.rollback(start);
    if p.current_pos() == end {
        return;
    }
    let skipped = p.start();
    while p.current_pos() < end {
        p.bump_any();
    }
    skipped.complete(p, SyntaxKind::ERROR);
}
