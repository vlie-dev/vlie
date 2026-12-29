// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::lookahead::{self, Scope};

// === Enum Body ===

/// Parse an enum body. Each entry is read as a constant or a member by its
/// first tokens, as javac estimates it: a name followed by `(`, `{`, `,` or
/// `;` is a constant, unless it's the enum's own name, `enum_name`, which
/// starts a constructor; a name, `@` or `<` otherwise is a constant before
/// the `;` that ends the constants and a member after it; anything else is a
/// member. A member before that `;` reports `J01038` once, and a constant
/// after it reports `J01100` once.
pub(crate) fn parse_enum_body(p: &mut Parser, enum_name: Option<&str>) {
    with_method_bodies(p, MethodBodies::All, |p| parse_enum_entries(p, enum_name));
}

fn parse_enum_entries(p: &mut Parser, enum_name: Option<&str>) {
    let m = p.start();
    // A missing `{` leaves the constants and members to read, as javac reads
    // them, unlike a class body's.
    p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);

    // `enum E { , }` has no constants (JLS 8.9.1), so nothing but a `;` or
    // the `}` follows a leading comma.
    if p.eat(SyntaxKind::COMMA)
        && !matches!(p.current(), SyntaxKind::SEMICOLON | SyntaxKind::R_BRACE)
    {
        p.missing_token_diagnostic(DiagnosticKind::JUnexpectedInEnumBody);
    }
    let mut after_semicolon = false;
    let mut reported = false;
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        if p.eat(SyntaxKind::SEMICOLON) {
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
                && !matches!(p.current(), SyntaxKind::SEMICOLON | SyntaxKind::R_BRACE)
                && !p.at_end()
                && !after_semicolon
            {
                // javac asks for the `,`, `}` or `;` at the end of the
                // constant and reads the next entry.
                p.error_after_previous(DiagnosticKind::JExpectedRBrace);
            }
        } else {
            if !after_semicolon && !reported {
                p.error_diagnostic(DiagnosticKind::JUnexpectedInEnumBody);
                reported = true;
            }
            parse_class_member(p, BodyOwner::Other);
        }
        recovery::resync_after_fault(p, recovery::ResyncStops::MEMBERS);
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
        if lookahead::record_decl_at(p, 0, Scope::Member) {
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
    // A constant takes annotations and no other modifier (JLS 8.9.1), so
    // `sealed` or `non` after them is its name.
    if p.at(SyntaxKind::AT) {
        let modifiers = p.start();
        while p.at(SyntaxKind::AT) {
            parse_annotation(p);
        }
        modifiers.complete(p, SyntaxKind::MODIFIER_LIST);
    }
    if p.at(SyntaxKind::IDENT) {
        parse_name(p, DiagnosticKind::JUnexpectedInEnumBody);
    } else {
        // Invalid token in enum body
        p.error_diagnostic(DiagnosticKind::JUnexpectedInEnumBody);
        skip_faulty_list_item(p);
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
