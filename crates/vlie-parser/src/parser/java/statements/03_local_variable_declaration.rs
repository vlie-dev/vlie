// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Local Variable Declaration ===

pub(crate) fn parse_local_var_decl(p: &mut Parser) {
    let m = p.start();
    parse_local_var_inner(p);
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::LOCAL_VAR_DECL);
}

pub(crate) fn parse_local_var_decl_no_semi(p: &mut Parser) {
    let m = p.start();
    parse_local_var_inner(p);
    m.complete(p, SyntaxKind::LOCAL_VAR_DECL);
}

/// A try resource declares one variable (JLS 14.20.3), so a comma after it
/// is left to the resource list, which expects `)` there, as javac does.
pub(crate) fn parse_resource_var_decl(p: &mut Parser) {
    let m = p.start();
    parse_first_declarator(p);
    m.complete(p, SyntaxKind::LOCAL_VAR_DECL);
}

fn parse_local_var_inner(p: &mut Parser) {
    parse_first_declarator(p);
    // Whether `var` may declare several variables depends on the release,
    // which the parser doesn't know, so `VarCheck` reports J02001.
    while p.eat(SyntaxKind::COMMA) {
        let d = p.start();
        declarations::parse_name(p, DiagnosticKind::JExpectedIdent);
        declarations::parse_extra_dims_public(p);
        if p.eat(SyntaxKind::EQ) {
            expressions::parse_variable_initializer(p);
        }
        // javac declares a variable after each comma, named or not.
        d.complete(p, SyntaxKind::DECLARATOR);
    }
}

/// Parses the modifiers, the type and the first declarator.
fn parse_first_declarator(p: &mut Parser) {
    // Visibility modifiers not allowed on local variables — syntax analysis handles EJ2xxx
    if p.at(SyntaxKind::PUBLIC_KW) || p.at(SyntaxKind::PRIVATE_KW) || p.at(SyntaxKind::PROTECTED_KW)
    {
        p.bump();
    }
    // Optional modifiers (final, annotations)
    let had_modifiers = p.at(SyntaxKind::FINAL_KW) || p.at(SyntaxKind::AT);
    if p.at(SyntaxKind::FINAL_KW) || p.at(SyntaxKind::AT) {
        declarations::parse_modifiers(p);
    }
    // A `var` followed by a name is the declaration's type, not a missing one.
    let is_var = p.at(SyntaxKind::IDENT) && p.current_text() == "var";
    // J01054: missing type — `final x = 5` where modifier + bare ident + `=` with no type
    if had_modifiers
        && !is_var
        && p.at(SyntaxKind::IDENT)
        && matches!(
            p.nth(1),
            SyntaxKind::EQ | SyntaxKind::SEMICOLON | SyntaxKind::COMMA
        )
    {
        // javac reads the name as the type and reports the name it expected
        // after it at its end.
        let at = p.current_token_end();
        p.error_found_at(DiagnosticKind::JMissingTypeInDeclaration, at);
        types::parse_type(p);
        let decl = p.start();
        if p.eat(SyntaxKind::EQ) {
            expressions::parse_variable_initializer(p);
        }
        decl.complete(p, SyntaxKind::DECLARATOR);
        return;
    }
    if types::parse_type(p).is_none() {
        let missing_type = p.start();
        p.error_diagnostic(DiagnosticKind::JExpectedType);
        missing_type.complete(p, SyntaxKind::ERROR);
    }
    // First declarator: name + dims + initializer, wrapped in a DECLARATOR so every
    // declarator is uniform (`LocalVarDecl = ModifierList? Type Declarator*`).
    let first_decl = p.start();
    let start = p.current_pos();
    declarations::parse_name(p, DiagnosticKind::JExpectedIdent);
    // Optional array dims (including annotated: `name @A []`)
    declarations::parse_extra_dims_public(p);
    // Optional initializer
    if p.eat(SyntaxKind::EQ) {
        expressions::parse_variable_initializer(p);
    }
    // Before a comma javac declares a variable without a name, as it does
    // after one.
    if p.at(SyntaxKind::COMMA) {
        first_decl.complete(p, SyntaxKind::DECLARATOR);
    } else {
        first_decl.complete_unless_empty(p, start, SyntaxKind::DECLARATOR);
    }
}
