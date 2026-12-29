// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Postfix Suffixes ===

/// Speculatively check if current position starts a receiver type in an anonymous function.
/// Returns true if there's a DOT at the top level followed by `(` or `IDENT`.
pub(crate) fn speculate_anon_fun_has_receiver(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    let mut depth = 0u32;
    loop {
        if p.at_end() {
            p.rollback(cp);
            return false;
        }
        match p.current() {
            SyntaxKind::DOT => {
                if depth == 0
                    && (p.nth(1) == SyntaxKind::L_PAREN
                        || p.nth(1) == SyntaxKind::IDENT
                        || p.nth(1) == SyntaxKind::LT)
                {
                    p.rollback(cp);
                    return true;
                }
                p.bump_any();
            }
            // SAFE_DOT (`?.`) at depth 0 means nullable receiver separator: `Any?.()`
            SyntaxKind::SAFE_DOT => {
                if depth == 0 && p.nth(1) == SyntaxKind::L_PAREN {
                    p.rollback(cp);
                    return true;
                }
                p.rollback(cp);
                return false;
            }
            SyntaxKind::LT => {
                depth += 1;
                p.bump_any();
            }
            SyntaxKind::GT => {
                if depth == 0 {
                    p.rollback(cp);
                    return false;
                }
                depth -= 1;
                p.bump_any();
            }
            SyntaxKind::IDENT | SyntaxKind::QUESTION | SyntaxKind::COMMA | SyntaxKind::STAR => {
                p.bump_any();
            }
            SyntaxKind::L_PAREN => {
                if depth == 0 {
                    p.rollback(cp);
                    return false;
                }
                p.bump_any();
            }
            _ => {
                p.rollback(cp);
                return false;
            }
        }
    }
}

/// Parse receiver type for anonymous function, stopping at the final DOT.
/// Consumes the type segments and the DOT separator.
pub(crate) fn parse_receiver_type_for_anon_fun(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
    }
    // Use the user type parser but stop before the last segment
    // Strategy: parse simple_user_type segments separated by DOT,
    // stopping when DOT is followed by L_PAREN or IDENT not followed by DOT/LT
    let m = p.start();
    // First segment — wrap in KT_USER_TYPE for consistency with named extension functions
    let ut = p.start();
    // Type name segment references a type → KT_NAME_REF (matches parse_user_type).
    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
    if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
        types::parse_type_arg_list(p);
    }
    ut.complete(p, SyntaxKind::KT_USER_TYPE);
    // Nullable
    while p.at(SyntaxKind::QUESTION) {
        p.bump();
    }
    // Additional segments: only consume if the NEXT segment is also followed by DOT
    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
        // Peek ahead: if after this next segment there's still a DOT, consume it
        let cp = p.checkpoint();
        p.bump_any(); // .
        p.bump_any(); // IDENT
        // Skip optional type args
        if p.at(SyntaxKind::LT) {
            let mut d = 1u32;
            p.bump_any();
            while d > 0 && !p.at_end() {
                match p.current() {
                    SyntaxKind::LT => d += 1,
                    SyntaxKind::GT => d -= 1,
                    _ => {}
                }
                p.bump_any();
            }
        }
        // Skip nullable
        while p.at(SyntaxKind::QUESTION) {
            p.bump_any();
        }
        if p.at(SyntaxKind::DOT)
            && (p.nth(1) == SyntaxKind::L_PAREN
                || p.nth(1) == SyntaxKind::IDENT
                || p.nth(1) == SyntaxKind::LT)
        {
            // There's another DOT — the segment we just consumed is part of receiver
            p.rollback(cp);
            p.bump(); // .
            crate::parser::kotlin::declarations::kt_parse_name_ref(p);
            if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
                types::parse_type_arg_list(p);
            }
            while p.at(SyntaxKind::QUESTION) {
                p.bump();
            }
        } else {
            // This is the final segment (name or params) — rollback, we're done with receiver
            p.rollback(cp);
            break;
        }
    }
    m.complete(p, SyntaxKind::KT_RECEIVER_TYPE);
    // Consume the DOT or SAFE_DOT separator (SAFE_DOT = `?.` for nullable receivers)
    if !p.eat(SyntaxKind::DOT) {
        p.kt_expect(SyntaxKind::SAFE_DOT);
    }
    p.context_error_code = saved_ctx;
}

/// Skip stuck tokens in an index expression up to `]` or `,`, or to where an
/// expression with no `]` ends: a brace, a `;` or a declaration on a line of
/// its own.
pub(crate) fn skip_to_index_recovery(p: &mut Parser) {
    p.skip_unexpected(DiagnosticKind::KUnexpectedInIndexArguments, |p| {
        matches!(
            p.current(),
            SyntaxKind::R_BRACKET
                | SyntaxKind::COMMA
                | SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::SEMICOLON
        ) || crate::parser::kotlin::statements::declaration_on_new_line(p).is_some()
    });
}
