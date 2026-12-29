// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Parameter Lists ===

/// Parse a method's parameter list. Returns `false` when no `,` or `)`
/// follows a parameter, which ends the list there, as javac ends it.
pub(crate) fn parse_param_list(p: &mut Parser) -> bool {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    if !p.at(SyntaxKind::R_PAREN) {
        parse_param(p);
        loop {
            if p.eat(SyntaxKind::COMMA) {
                parse_param(p);
            } else if !p.at(SyntaxKind::R_PAREN) && !p.at_end() && can_start_param(p.current()) {
                // Missing comma between parameters
                p.error_after_previous(DiagnosticKind::JExpectedComma);
                m.complete(p, SyntaxKind::PARAM_LIST);
                return false;
            } else {
                break;
            }
        }
    }
    skip_to_list_close_after_fault(p);
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    m.complete(p, SyntaxKind::PARAM_LIST);
    true
}

/// Inside a fault in a parameter list, skip, reporting nothing, to the `)`
/// that closes the list, stopping at a `{`, `;` or `}`, which it can't pass,
/// or after `MAX_RECOVERY_TOKENS` tokens.
fn skip_to_list_close_after_fault(p: &mut Parser) {
    if !p.inside_fault()
        || p.at_end()
        || matches!(
            p.current(),
            SyntaxKind::R_PAREN | SyntaxKind::L_BRACE | SyntaxKind::SEMICOLON | SyntaxKind::R_BRACE
        )
    {
        return;
    }
    let mut depth = 0u32;
    p.skip_to_recovery_point(|p| {
        match p.current() {
            SyntaxKind::L_BRACE | SyntaxKind::SEMICOLON | SyntaxKind::R_BRACE => return true,
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN if depth == 0 => return true,
            SyntaxKind::R_PAREN => depth -= 1,
            _ => {}
        }
        false
    });
}

fn can_start_param(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::AT
            | SyntaxKind::FINAL_KW
            | SyntaxKind::IDENT
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::CHAR_KW
            | SyntaxKind::BYTE_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::BOOLEAN_KW
    )
}

/// Looks ahead past the current IDENT to decide whether it is the leading
/// qualifier of a `Outer.Inner.this` receiver path rather than a binding name.
fn ident_begins_qualified_receiver(p: &Parser) -> bool {
    let mut index = 1usize; // skip the leading IDENT we are standing on
    while p.nth(index) == SyntaxKind::DOT && p.nth(index + 1) == SyntaxKind::IDENT {
        index += 2;
    }
    p.nth(index) == SyntaxKind::DOT && p.nth(index + 1) == SyntaxKind::THIS_KW
}

fn parse_qualified_receiver_tail(p: &mut Parser) {
    // Each qualifier segment references an enclosing class type → NAME_REF.
    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
        p.bump(); // .
        parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    }
    if p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::THIS_KW {
        p.bump();
        p.bump();
    }
}

pub(crate) fn parse_param(p: &mut Parser) {
    let m = p.start();
    // Optional annotations/final
    if p.at(SyntaxKind::AT) || p.at(SyntaxKind::FINAL_KW) {
        let method_body_required = p.method_body_required;
        parse_modifiers(p);
        p.method_body_required = method_body_required;
    }
    let type_start_is_primitive =
        types::is_primitive_type(p.current()) || p.at(SyntaxKind::VOID_KW);
    if types::parse_type(p).is_none() {
        // At EOF let expect_diagnostic(R_PAREN) emit PrematureEOF; only emit J01045 for real
        // unexpected tokens so we don't produce noise before the single J01053 fires.
        if !p.at_end() {
            p.error_diagnostic(DiagnosticKind::JUnexpectedInParameterList);
        }
        if !p.at_end() && !p.at(SyntaxKind::R_PAREN) && !p.at(SyntaxKind::COMMA) {
            p.bump_any();
        }
        m.complete(p, SyntaxKind::ERROR);
        return;
    }
    // Annotations on varargs dimension: `Object @A @B...`
    // These annotate the implicit array type of the varargs parameter
    while p.at(SyntaxKind::AT) {
        parse_annotation(p);
    }
    // Varargs
    if p.at(SyntaxKind::ELLIPSIS) {
        p.bump();
    }
    // Parameter name: IDENT, or `this` / `Outer.this` for receiver parameters
    if p.at(SyntaxKind::THIS_KW) {
        p.bump();
    } else if p.at(SyntaxKind::IDENT) {
        // Qualified receiver: `ClassName.this` or `Outer.Inner.this` — the leading
        // identifiers are qualifier references, not a binding name.
        if ident_begins_qualified_receiver(p) {
            parse_name_ref(p, DiagnosticKind::JExpectedIdent); // leading qualifier segment
            parse_qualified_receiver_tail(p);
        } else {
            parse_name(p, DiagnosticKind::JExpectedIdent);
            // `T a.b`: only a receiver parameter's name is qualified, and it
            // ends in `this` (JLS 8.4). The range is the qualified part,
            // `.b`, and javac's parser reports it once it has read the whole
            // name, at the token after it.
            if p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                let qualified_start = p.current_token_start();
                while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                    p.bump(); // .
                    parse_name_ref(p, DiagnosticKind::JExpectedIdent);
                }
                let name_end = p.previous_token_text_end();
                let after = p.current_token_start();
                p.error_over_reported_past(
                    DiagnosticKind::WrongReceiverName,
                    qualified_start,
                    name_end,
                    after,
                );
            }
        }
    } else if keyword_as_name(p.current()).is_some() {
        // `assert` or `enum` as the parameter's name.
        parse_name(p, DiagnosticKind::JExpectedIdent);
    } else {
        // No parameter name: if the "type" was actually an IDENT (could be the name, not the type),
        // emit ExpectedType (J01007); for primitive types emit UnexpectedInParameterList (J01045).
        // javac finds the name missing at the end of the type.
        if type_start_is_primitive {
            p.error_after_previous(DiagnosticKind::JUnexpectedInParameterList);
            if !p.at_end() {
                p.bump_any();
            }
        } else {
            p.error_after_previous(DiagnosticKind::JExpectedType);
        }
    }
    // Optional C-style array dims after name
    parse_extra_dims(p);
    m.complete(p, SyntaxKind::PARAM);
}
