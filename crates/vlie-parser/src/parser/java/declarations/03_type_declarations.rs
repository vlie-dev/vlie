// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::lookahead::{self, Scope};

// === Type Declarations ===

/// Parse a type declaration (class, interface, enum, record, annotation type).
pub(crate) fn parse_type_declaration(p: &mut Parser, scope: Scope) {
    // javac 25 accepts a compilation unit that ends in annotations with no
    // declaration after them, so they parse as a modifier list with nothing
    // to modify and no error.
    if lookahead::annotations_end(p, 0).is_some_and(|end| end > 0 && p.nth(end) == SyntaxKind::EOF)
    {
        parse_modifiers(p);
        return;
    }

    // A module declaration outside a descriptor is parsed as one, for the
    // check that reports it.
    if lookahead::at_misplaced_module_decl(p) {
        module_info::parse_module_decl(p);
        return;
    }

    // Normal type declaration - parse modifiers first
    let modifiers = parse_modifiers(p);

    parse_type_decl_after_modifiers(p, modifiers, scope);
}

/// Parse the type declaration whose keyword is at the cursor, or give the
/// modifiers back when none is.
pub(super) fn parse_type_decl_keyword(
    p: &mut Parser,
    modifiers: CompletedMarker,
    scope: Scope,
) -> Result<(), CompletedMarker> {
    match p.current() {
        SyntaxKind::CLASS_KW => parse_class_decl(p, modifiers),
        SyntaxKind::INTERFACE_KW => parse_interface_decl(p, modifiers),
        SyntaxKind::ENUM_KW => parse_enum_decl(p, modifiers),
        SyntaxKind::AT if p.nth(1) == SyntaxKind::INTERFACE_KW => {
            parse_annotation_type_decl(p, modifiers);
        }
        _ if lookahead::record_decl_at(p, 0, scope) => parse_record_decl(p, modifiers),
        _ => return Err(modifiers),
    }
    Ok(())
}

fn parse_type_decl_after_modifiers(p: &mut Parser, modifiers: CompletedMarker, scope: Scope) {
    match parse_type_decl_keyword(p, modifiers, scope) {
        Ok(()) => {}
        Err(modifiers) => {
            // A token that starts no type declaration is one fault with the
            // tokens after it: the unit's loop skips them, reporting none, up
            // to the next declaration, as javac does. The modifiers before it
            // modify nothing, so javac attributes none of their annotations,
            // and they stay inside the fault.
            let fault = modifiers.precede(p);
            if p.at_end() {
                p.error_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
            } else if p.at(SyntaxKind::IDENT) && p.current_text() == "open" {
                // javac reads `open` as the start of a module declaration
                // and reports the `module` it expected at the next token.
                let at = p.nth_token_start(1);
                p.error_and_bump_found_at(DiagnosticKind::JUnexpectedInDeclaration, at);
            } else {
                p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
            }
            fault.complete(p, SyntaxKind::ERROR);
        }
    }
}

pub(crate) fn parse_class_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // class
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);

    // Optional type parameters
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Optional extends
    if p.eat(SyntaxKind::EXTENDS_KW) {
        let ext = p.start();
        if types::parse_type(p).is_none() && !p.at_end() {
            p.error_diagnostic(DiagnosticKind::JExpectedExtendsImplements);
        }
        ext.complete(p, SyntaxKind::SUPER_CLASS);
    }

    // Optional implements
    if p.eat(SyntaxKind::IMPLEMENTS_KW) {
        parse_type_list(
            p,
            SyntaxKind::IMPLEMENTS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Optional permits (sealed classes)
    if p.at_ident("permits") {
        p.bump();
        parse_type_list(
            p,
            SyntaxKind::PERMITS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Class body
    parse_class_body(p);
    m.complete(p, SyntaxKind::CLASS_DECL);
}

pub(crate) fn parse_interface_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // interface
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);

    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Optional extends (interfaces can extend multiple)
    if p.eat(SyntaxKind::EXTENDS_KW) {
        parse_type_list(
            p,
            SyntaxKind::EXTENDS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Optional permits
    if p.at_ident("permits") {
        p.bump();
        parse_type_list(
            p,
            SyntaxKind::PERMITS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    parse_interface_body(p, MethodBodies::Concrete);
    m.complete(p, SyntaxKind::INTERFACE_DECL);
}

pub(crate) fn parse_enum_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // enum
    let name = p
        .at(SyntaxKind::IDENT)
        .then(|| smol_str::SmolStr::new(p.current_text()));
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);

    // Enums cannot be generic; parse the list so the rest of the declaration
    // reads as written (the syntax analysis reports J14028).
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Enums cannot extend a class; parse for error recovery (syntax analysis reports J14001).
    if p.eat(SyntaxKind::EXTENDS_KW) {
        parse_type_list(
            p,
            SyntaxKind::EXTENDS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Optional implements
    if p.eat(SyntaxKind::IMPLEMENTS_KW) {
        parse_type_list(
            p,
            SyntaxKind::IMPLEMENTS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Enum body
    parse_enum_body(p, name.as_deref());
    m.complete(p, SyntaxKind::ENUM_DECL);
}

pub(crate) fn parse_record_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // record (contextual keyword)
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);

    // Optional type parameters
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Record components (required)
    parse_record_components(p);

    // Records cannot extend a class; parse for error recovery (syntax analysis reports J14002).
    if p.eat(SyntaxKind::EXTENDS_KW) {
        parse_type_list(
            p,
            SyntaxKind::EXTENDS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Optional implements
    if p.eat(SyntaxKind::IMPLEMENTS_KW) {
        parse_type_list(
            p,
            SyntaxKind::IMPLEMENTS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    parse_record_body(p);
    m.complete(p, SyntaxKind::RECORD_DECL);
}

pub(crate) fn parse_annotation_type_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // @
    p.bump(); // interface
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);
    // Allow (invalid but parseable) type params and extends
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }
    if p.eat(SyntaxKind::EXTENDS_KW) {
        parse_type_list(
            p,
            SyntaxKind::EXTENDS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }
    parse_interface_body(p, MethodBodies::None);
    m.complete(p, SyntaxKind::ANNOTATION_DECL);
}
