// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Modifiers and Annotations ===

/// Parse a modifier list (annotations + keywords). Always emits MODIFIER_LIST node.
pub(crate) fn parse_modifiers(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    // Reset: body is required unless we're in an implicit-no-body context (interface,
    // @interface) or we see abstract/native modifiers.
    p.method_body_required = p.implicit_no_body_depth == 0;
    loop {
        match p.current() {
            SyntaxKind::AT if p.nth(1) != SyntaxKind::INTERFACE_KW => {
                parse_annotation(p);
            }
            SyntaxKind::ABSTRACT_KW | SyntaxKind::NATIVE_KW => {
                p.method_body_required = false;
                p.bump();
            }
            SyntaxKind::PUBLIC_KW
            | SyntaxKind::PRIVATE_KW
            | SyntaxKind::PROTECTED_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::TRANSIENT_KW
            | SyntaxKind::VOLATILE_KW
            | SyntaxKind::STRICTFP_KW
            | SyntaxKind::DEFAULT_KW => {
                p.bump();
            }
            SyntaxKind::IDENT => {
                // Contextual keywords: sealed, non-sealed (as modifiers)
                let text = p.current_text();
                if text == "sealed" || text == "non" {
                    if text == "non" {
                        // non-sealed: consume `non`, `-`, `sealed`
                        p.bump(); // non
                        p.eat(SyntaxKind::MINUS);
                        // Expect "sealed" as ident
                        if p.at(SyntaxKind::IDENT) && p.current_text() == "sealed" {
                            p.bump();
                        }
                    } else {
                        p.bump();
                    }
                } else {
                    break;
                }
            }
            _ if p.nth_is_lost(0) => {
                // javac's modifier loop steps over a token its lexer lost and
                // the token after it, reporting neither.
                let lost = p.start();
                p.bump_any();
                if !p.at_end() {
                    p.bump_any();
                }
                lost.complete(p, SyntaxKind::ERROR);
            }
            _ => break,
        }
    }
    m.complete(p, SyntaxKind::MODIFIER_LIST)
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
        p.bump(); // (
        if !p.at(SyntaxKind::R_PAREN) {
            parse_annotation_elements(p);
        }
        p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    }
    m.complete(p, SyntaxKind::ANNOTATION);
}

pub(crate) fn parse_annotation_elements(p: &mut Parser) {
    // A single value (`@Foo(42)`) or key-value pairs (`@Foo(a = 1, b = 2)`);
    // a list that mixes them is read for error tolerance.
    let list = if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::EQ {
        ElementList::Named
    } else {
        ElementList::Value
    };
    parse_annotation_field(p, list);
    while p.eat(SyntaxKind::COMMA) {
        parse_annotation_field(p, list);
    }
    // Recovery: unexpected tokens before ) that aren't commas (J01035)
    // javac reports the `)` it expected at the end of the value.
    if !p.at(SyntaxKind::R_PAREN) && !p.at_end() {
        let em = p.start();
        p.error_after_previous(DiagnosticKind::JUnexpectedInAnnotationArg);
        p.skip_into_error(em, |p| p.at(SyntaxKind::R_PAREN));
    }
}

/// How an annotation's argument list starts.
#[derive(Copy, Clone, PartialEq, Eq)]
enum ElementList {
    /// With `name =`.
    Named,
    /// With a value.
    Value,
}

/// Whether a second value follows the current token, which in a named list
/// only a missing `=` explains. A token that may instead continue the value,
/// as `.`, `(` or an operator, doesn't count.
fn value_follows(p: &Parser) -> bool {
    let next = p.nth(1);
    matches!(next, SyntaxKind::L_BRACE | SyntaxKind::AT)
        || (expressions::is_expr_start(next)
            && !expressions::is_infix_op(next)
            && next != SyntaxKind::L_PAREN)
}

/// Parse one `name = value` pair or value of an annotation's argument list.
fn parse_annotation_field(p: &mut Parser, list: ElementList) {
    if p.at(SyntaxKind::IDENT)
        && (p.nth(1) == SyntaxKind::EQ || (list == ElementList::Named && value_follows(p)))
    {
        parse_annotation_elem(p);
    } else if p.at(SyntaxKind::AT) || p.at(SyntaxKind::L_BRACE) || is_annotation_value_start(p) {
        let m = p.start();
        parse_annotation_value(p);
        m.complete(p, SyntaxKind::ANNOTATION_ELEM);
    } else if expressions::ends_expr(p.current()) {
        // No element stands here, only the missing expression's node.
        expressions::missing_expr(p, DiagnosticKind::JUnexpectedInAnnotationArg);
    } else if !p.at_end() {
        // At the end of the input there is no token to skip, and the caller
        // reports the missing `)`.
        p.error_diagnostic(DiagnosticKind::JUnexpectedInAnnotationArg);
        p.bump_any();
    }
}

fn is_annotation_value_start(p: &Parser) -> bool {
    expressions::is_expr_start(p.current())
        || p.at(SyntaxKind::VOID_KW)
        || types::is_primitive_type(p.current())
}

pub(crate) fn parse_annotation_elem(p: &mut Parser) {
    let m = p.start();
    let named = p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::EQ;
    if !named && (p.at(SyntaxKind::AT) || p.at(SyntaxKind::L_BRACE) || is_annotation_value_start(p))
    {
        // A value with no name and `=` before it is a value without an
        // element's name, as javac reads it. It reports the end of the
        // arguments it expected after the value, where the `=` is missing.
        parse_annotation_value(p);
        m.complete(p, SyntaxKind::ANNOTATION_ELEM);
        if !p.at(SyntaxKind::COMMA) && !p.at(SyntaxKind::R_PAREN) && !p.at_end() {
            let rest = p.start();
            p.missing_token_diagnostic(DiagnosticKind::JExpectedEq);
            p.skip_into_error(rest, |p| p.at(SyntaxKind::R_PAREN));
        }
        return;
    }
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
        expressions::parse_expr(p);
    }
}
