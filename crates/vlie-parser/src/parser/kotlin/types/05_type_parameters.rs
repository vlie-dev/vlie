// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Type Parameters ===

/// Parse a type parameter list: `<T : Comparable<T>, U>`
pub(crate) fn parse_type_param_list(p: &mut Parser) -> CompletedMarker {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInTypeParameterList);
    }
    let m = p.start();
    p.kt_expect(SyntaxKind::LT);
    loop {
        parse_type_param(p);
        if !type_list_goes_on(
            p,
            SyntaxKind::GT,
            DiagnosticKind::KUnexpectedInTypeParameterList,
        ) {
            break;
        }
    }
    p.kt_expect(SyntaxKind::GT);
    let cm = m.complete(p, SyntaxKind::KT_TYPE_PARAM_LIST);
    p.context_error_code = saved_ctx;
    cm
}

/// Whether the token at `offset` is a modifier of a type parameter.
fn is_type_param_modifier_at(p: &Parser, offset: usize) -> bool {
    p.nth(offset) == SyntaxKind::KT_IN_KW
        || p.nth_is_ident(offset, "out")
        || p.nth_is_ident(offset, "reified")
}

/// Parse a single type parameter: `T`, `T : Bound`, `out T : Bound`
fn parse_type_param(p: &mut Parser) {
    let m = p.start();
    let before = p.current_pos();
    // A `KT_MODIFIER_LIST` holds the annotations and modifiers when there is a
    // modifier among them. Annotations alone are children of the parameter.
    let at = crate::parser::kotlin::declarations::skip_annotations(p, 0);
    if is_type_param_modifier_at(p, at) {
        crate::parser::kotlin::declarations::parse_modifiers_while(p, |p| {
            is_type_param_modifier_at(p, 0)
        });
    } else {
        while p.at(SyntaxKind::AT) {
            crate::parser::kotlin::declarations::parse_annotation(p);
        }
    }
    // Name
    crate::parser::kotlin::declarations::kt_parse_name(p);
    // Optional upper bound: `: Type`
    if p.eat(SyntaxKind::COLON) {
        expect_type(p);
    }
    m.complete_unless_empty(p, before, SyntaxKind::KT_TYPE_PARAM);
}

/// Whether a constraint list ends at the current token: at the end of its line,
/// at a body or an initializer, or at what else can follow it on its line,
/// which is a contract, a delegate, an accessor or the next declaration.
fn at_constraint_list_end(p: &Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::L_BRACE | SyntaxKind::R_BRACE | SyntaxKind::EQ | SyntaxKind::SEMICOLON
    ) || p.at_newline_boundary()
        || crate::parser::kotlin::statements::starts_declaration(p)
        || (p.at(SyntaxKind::IDENT)
            && (matches!(p.current_text(), "get" | "set" | "by" | "contract")
                || crate::parser::kotlin::declarations::is_modifier_keyword(p.current_text())))
}

/// Parse the type parameters of a declaration, if it has any, and return
/// whether it has.
pub(crate) fn parse_optional_type_params(p: &mut Parser) -> bool {
    let has_params = p.at(SyntaxKind::LT);
    if has_params {
        parse_type_param_list(p);
    }
    has_params
}

/// Parse the constraints of a declaration, `where T : A, T : B`, if it has any.
/// They constrain its own type parameters, so it can have none without them.
///
/// The `where` keyword is emitted as a sibling before the list's node (matches PSI).
pub(crate) fn parse_optional_type_constraints(p: &mut Parser, has_type_params: bool) {
    if !p.at_ident("where") {
        return;
    }
    if !has_type_params {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInTypeConstraintList);
    }
    p.bump(); // where — goes to parent
    let saved_ctx = p.context_error_code;
    let m = p.start();
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInTypeConstraintList);
    loop {
        parse_type_constraint(p);
        // Nothing closes the list: `T : A U : B` lacks a comma, and any other
        // token on the line that ends no list is a mistake.
        if !crate::parser::kotlin::declarations::list_goes_on(
            p,
            SyntaxKind::EOF,
            DiagnosticKind::KUnexpectedInTypeConstraintList,
            at_constraint_list_end,
            |p| p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON,
        ) {
            break;
        }
    }
    m.complete(p, SyntaxKind::KT_TYPE_CONSTRAINT_LIST);
    p.context_error_code = saved_ctx;
}

/// Parse a single type constraint: `[@Ann] T : Bound`
fn parse_type_constraint(p: &mut Parser) {
    let m = p.start();
    // Optional annotations before the type parameter name
    while p.at(SyntaxKind::AT) {
        crate::parser::kotlin::declarations::parse_annotation(p);
    }
    // The constrained name references a type parameter declared earlier → KT_NAME_REF.
    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
    p.kt_expect(SyntaxKind::COLON);
    expect_type(p);
    m.complete(p, SyntaxKind::KT_TYPE_CONSTRAINT);
}
