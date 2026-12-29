// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use vlie_common::depth;

use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::lookahead::{self, Scope};

// === Modifiers and Annotations ===

/// Parse a modifier list: annotations, modifier keywords, `sealed` and
/// `non-sealed`. Always builds a `MODIFIER_LIST`, and leaves in
/// `method_body_required` whether a method with these modifiers has a body in
/// the type around it.
pub(crate) fn parse_modifiers(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    let mut body_declared = true;
    let mut concrete = false;
    while let Some(modifier) = parse_modifier(p) {
        match modifier {
            SyntaxKind::ABSTRACT_KW | SyntaxKind::NATIVE_KW => body_declared = false,
            SyntaxKind::DEFAULT_KW | SyntaxKind::STATIC_KW | SyntaxKind::PRIVATE_KW => {
                concrete = true;
            }
            _ => {}
        }
    }
    p.method_body_required = body_declared
        && match p.method_bodies {
            MethodBodies::All => true,
            MethodBodies::Concrete => concrete,
            MethodBodies::None => false,
        };
    m.complete(p, SyntaxKind::MODIFIER_LIST)
}

/// Parse the annotation or the modifier at the cursor, all three tokens of a
/// `non-sealed` included, and return the kind of its first token. `None` when
/// none stands there.
pub(super) fn parse_modifier(p: &mut Parser) -> Option<SyntaxKind> {
    let kind = p.current();
    if kind == SyntaxKind::AT && p.nth(1) != SyntaxKind::INTERFACE_KW {
        parse_annotation(p);
        return Some(kind);
    }
    let tokens = if lookahead::is_modifier_keyword(kind) {
        1
    } else {
        lookahead::contextual_modifier_at(p, 0, Scope::Member)?
    };
    for _ in 0..tokens {
        p.bump();
    }
    Some(kind)
}

/// Parse a single annotation: `@Name` or `@Name(value)` or `@Name(key = val, ...)`
pub(crate) fn parse_annotation(p: &mut Parser) {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::AT, DiagnosticKind::JExpectedAt);
    if p.at(SyntaxKind::IDENT) {
        parse_name_ref(p, DiagnosticKind::JExpectedAnnotationName);
    } else {
        // The name is missing after the `@`. The token after it is left to
        // what follows the annotation, as javac's parser leaves it, so
        // `@ class C {}` is one fault and a class.
        p.missing_token_diagnostic(DiagnosticKind::JExpectedAnnotationName);
        m.complete(p, SyntaxKind::ANNOTATION);
        return;
    }
    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
        p.bump(); // .
        parse_name_ref(p, DiagnosticKind::JExpectedIdent); // qualified segment
    }
    // Optional arguments
    if p.at(SyntaxKind::L_PAREN) {
        // An argument may be an annotation itself.
        if let Some(_depth) = depth::enter() {
            p.bump(); // (
            parse_annotation_elements(p);
        } else {
            p.depth_exceeded(DiagnosticKind::JInternalLimit);
        }
    }
    m.complete(p, SyntaxKind::ANNOTATION);
}

/// Parse an annotation's arguments and their `)`: `name = value` pairs, or one
/// value (JLS 9.7). A value among several arguments still reads as one, for the
/// check that asks for its name.
pub(crate) fn parse_annotation_elements(p: &mut Parser) {
    if p.eat(SyntaxKind::R_PAREN) {
        return;
    }
    loop {
        parse_annotation_element(p);
        if !p.eat(SyntaxKind::COMMA) {
            break;
        }
    }
    if p.at(SyntaxKind::R_PAREN) || p.at_end() {
        p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        return;
    }
    // javac reports the `)` it expected at the end of the last value. What
    // stands before the `)` belongs to that fault, up to a token no argument
    // list reaches past.
    let em = p.start();
    p.error_after_previous(DiagnosticKind::JUnexpectedInAnnotationArg);
    p.skip_into_error(em, |p| {
        matches!(
            p.current(),
            SyntaxKind::R_PAREN | SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE
        )
    });
    p.eat(SyntaxKind::R_PAREN);
}

fn parse_annotation_element(p: &mut Parser) {
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::EQ {
        parse_annotation_elem(p);
    } else if matches!(p.current(), SyntaxKind::AT | SyntaxKind::L_BRACE)
        || expressions::is_expr_start(p.current())
        || lookahead::is_primitive_or_void(p.current())
    {
        let m = p.start();
        parse_annotation_value(p);
        m.complete(p, SyntaxKind::ANNOTATION_ELEM);
    } else if !p.at_end() {
        // At the end of the file the annotation reports its missing `)`.
        expressions::missing_expr(p, DiagnosticKind::JUnexpectedInAnnotationArg);
    }
}

pub(crate) fn parse_annotation_elem(p: &mut Parser) {
    let m = p.start();
    // The element key references the annotation interface's element method → NAME_REF.
    parse_name_ref(p, DiagnosticKind::JExpectedIdent); // key
    p.expect_diagnostic(SyntaxKind::EQ, DiagnosticKind::JExpectedEq); // =
    parse_annotation_value(p);
    m.complete(p, SyntaxKind::ANNOTATION_ELEM);
}

pub(crate) fn parse_annotation_value(p: &mut Parser) {
    if p.at(SyntaxKind::AT) {
        // Nested annotation
        parse_annotation(p);
    } else if p.at(SyntaxKind::L_BRACE) {
        let Some(_depth) = depth::enter() else {
            p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        // Array initializer: { val, val, ... }
        p.bump(); // {
        // `{,}` is an empty initializer (JLS 9.7.1), but a comma that opens
        // one with values after it stands before no element value, which is
        // missing at the comma's end, where javac reports it.
        if p.eat(SyntaxKind::COMMA) && !p.at(SyntaxKind::R_BRACE) {
            p.missing_token_diagnostic(DiagnosticKind::MissingAnnotationArrayElement);
        }
        if !p.at(SyntaxKind::R_BRACE) {
            parse_annotation_value(p);
            while p.eat(SyntaxKind::COMMA) {
                if p.at(SyntaxKind::R_BRACE) {
                    break;
                }
                parse_annotation_value(p);
            }
        }
        if !p.eat(SyntaxKind::R_BRACE) {
            p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
        }
    } else {
        // Expression (constant)
        expressions::parse_element_value(p);
    }
}
