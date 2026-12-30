// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Enum Body ===

/// Parse an enum body. Each entry is read as a constant or a member by its
/// first tokens, as javac estimates it: a name followed by `(`, `{`, `,` or
/// `;` is a constant, unless it's the enum's own name, `enum_name`, which
/// starts a constructor; a name, `@` or `<` otherwise is a constant before
/// the `;` that ends the constants and a member after it; anything else is a
/// member. A member before that `;` reports `J01038` once, and a constant
/// after it reports `J01100` once. `brace_reported` tells that the header
/// already reported the `{` missing.
pub(crate) fn parse_enum_body(p: &mut Parser, enum_name: Option<&str>, brace_reported: bool) {
    let m = p.start();
    // A missing `{` leaves the constants and members to read, as javac reads
    // them, unlike a class body's.
    if !brace_reported {
        p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
    }

    // A leading comma is allowed: `enum E { , }`.
    p.eat(SyntaxKind::COMMA);
    let mut after_semicolon = false;
    let mut reported = false;
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        if p.at(SyntaxKind::SEMICOLON) {
            p.bump();
            after_semicolon = true;
            continue;
        }
        let constant = match estimate_entry(p, enum_name) {
            EnumEntry::Constant => true,
            EnumEntry::Member => false,
            EnumEntry::Unknown => !after_semicolon,
        };
        if constant {
            if after_semicolon && !reported {
                p.error_diagnostic(DiagnosticKind::JEnumConstantNotExpected);
                reported = true;
            }
            parse_enum_constant(p);
            if !p.eat(SyntaxKind::COMMA)
                && !p.at(SyntaxKind::SEMICOLON)
                && !p.at(SyntaxKind::R_BRACE)
                && !after_semicolon
            {
                break;
            }
        } else {
            if !after_semicolon && !reported {
                p.error_diagnostic(DiagnosticKind::JUnexpectedInEnumBody);
                reported = true;
            }
            parse_class_member(p, BodyOwner::Other);
            recovery::resync_after_fault(p, recovery::ResyncStops::MEMBERS);
        }
    }

    if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    m.complete(p, SyntaxKind::ENUM_BODY);
}

/// How an enum body entry reads from its first tokens.
enum EnumEntry {
    Constant,
    Member,
    /// A constant before the constants' `;`, a member after it.
    Unknown,
}

fn estimate_entry(p: &Parser, enum_name: Option<&str>) -> EnumEntry {
    if p.at(SyntaxKind::IDENT) {
        let record = p.current_text() == "record" && p.nth(1) == SyntaxKind::IDENT;
        if record {
            return EnumEntry::Member;
        }
        if Some(p.current_text()) != enum_name
            && matches!(
                p.nth(1),
                SyntaxKind::L_PAREN
                    | SyntaxKind::L_BRACE
                    | SyntaxKind::COMMA
                    | SyntaxKind::SEMICOLON
            )
        {
            return EnumEntry::Constant;
        }
        return EnumEntry::Unknown;
    }
    match p.current() {
        SyntaxKind::AT | SyntaxKind::LT => EnumEntry::Unknown,
        _ => EnumEntry::Member,
    }
}

pub(crate) fn parse_enum_constant(p: &mut Parser) {
    let m = p.start();
    // Optional annotations
    if p.at(SyntaxKind::AT) {
        parse_modifiers(p);
    }
    if p.at(SyntaxKind::IDENT) {
        parse_name(p, DiagnosticKind::JUnexpectedInEnumBody);
    } else {
        // Invalid token in enum body
        p.error_diagnostic(DiagnosticKind::JUnexpectedInEnumBody);
        if !p.at_end() {
            p.bump_any();
        }
        m.complete(p, SyntaxKind::ERROR);
        return;
    }
    // Optional arguments
    if p.at(SyntaxKind::L_PAREN) {
        expressions::parse_arg_list(p);
    }
    // Optional anonymous class body
    if p.at(SyntaxKind::L_BRACE) {
        parse_class_body(p);
    }
    m.complete(p, SyntaxKind::ENUM_CONSTANT);
}
