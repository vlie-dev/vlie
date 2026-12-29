// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Property Declaration ===

/// Parse property: `val/var name: Type = expr` or `val/var name by delegate`
///
/// In diet mode the initializer expression is skipped into an `EXPRESSION_BODY_STUB`
/// unless the property is `const`: a declaration extracted from the diet tree reads
/// only explicit types, so an inferred-type initializer carries nothing it needs.
pub(crate) fn parse_property_decl(
    p: &mut Parser,
    m: crate::parser::marker::Marker,
    is_const: bool,
) {
    p.bump(); // val or var

    // Optional type parameters (for extension properties)
    let has_type_params = types::parse_optional_type_params(p);

    // Destructuring: `val (x, y) = expr` or `val [x, y] = expr`.
    // But `val (Type & Any).prop` is a property with parenthesized intersection receiver.
    // Discriminate: if `)` is followed by `.` at paren depth 0, it's a receiver type.
    if p.at(SyntaxKind::L_BRACKET) || (p.at(SyntaxKind::L_PAREN) && !looks_like_paren_receiver(p)) {
        crate::parser::kotlin::statements::parse_destructuring_decl(p);
    } else {
        // Property name, possibly with receiver type (including parenthesized receiver)
        parse_property_name_and_receiver(p);
    }

    // Optional type annotation
    types::parse_type_clause(p);

    // Optional type constraint list
    types::parse_optional_type_constraints(p, has_type_params);

    // Initializer, delegate, or nothing
    if p.at(SyntaxKind::EQ) && p.is_diet() && !is_const {
        p.diet_skip_expression_body();
    } else if p.eat(SyntaxKind::EQ) {
        expressions::parse_required_expr(p);
    } else if p.at(SyntaxKind::IDENT) && p.current_text() == "by" {
        parse_property_delegate(p);
    }

    // Only top-level and member properties can have accessors.
    if p.in_local_body {
        m.complete(p, SyntaxKind::KT_PROPERTY_DECL);
        return;
    }
    loop {
        // `val x: Int = 1; private set`
        let separated = usize::from(p.at(SyntaxKind::SEMICOLON));
        let Some(part) = property_part_at(p, separated) else {
            break;
        };
        if separated == 1 {
            p.bump(); // ;
        }
        parse_property_part(p, part);
    }
    // `val a = 1 val b = 2`: a declaration after a member or top-level
    // property needs a line of its own or a `;`. A diet parse skips what
    // the initializer holds, so only the full parse reports it.
    if !p.is_diet()
        && !p.has_newline_before_nth(0)
        && p.nth_back(1) != SyntaxKind::SEMICOLON
        && crate::parser::kotlin::statements::starts_declaration(p)
    {
        p.error_diagnostic(DiagnosticKind::KMissingStatementSeparator);
    }

    m.complete(p, SyntaxKind::KT_PROPERTY_DECL);
}

/// Parse a full-form name-based destructuring declaration:
/// `(val local = selected, var other: Type) = source`.
pub(crate) fn parse_full_form_destructuring_property(p: &mut Parser) {
    let m = p.start();
    crate::parser::kotlin::statements::parse_destructuring_decl(p);
    if p.kt_expect_in(SyntaxKind::EQ, DiagnosticKind::KExpectedEq) {
        expressions::parse_required_expr(p);
    } else {
        let saved = p
            .context_error_code
            .replace(DiagnosticKind::KUnexpectedInExpression);
        expressions::parse_expr(p);
        p.context_error_code = saved;
    }
    m.complete(p, SyntaxKind::KT_PROPERTY_DECL);
}

/// Lookahead: does `(...)` here look like a parenthesized receiver type (not destructuring)?
/// True when the closing `)` at depth 0 is followed by `.`, `?.`, or a bare identifier that
/// continues the *same* declaration as a receiver-type name.
/// e.g. `(B & Any).prop` → true; `(String) length: Int` (missing DOT) → true; `(x, y)` → false.
///
/// The bare-identifier case requires no newline before it and that its text isn't `by`:
/// `val (a, b)\n    a` (destructuring followed by a statement starting with `a`) and
/// `val (a, b) by delegate` (destructuring with an invalid — but structurally complete —
/// delegate) must NOT be misparsed as parenthesized receiver types. Nor must
/// `val (a, b) field = pair`: a receiver is one type, so a comma between the
/// parentheses makes them a destructuring's.
pub(crate) fn looks_like_paren_receiver(p: &Parser) -> bool {
    let Some(end) = parenthesized_receiver_end(p, 0) else {
        return false;
    };
    matches!(p.nth(end), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
        || (p.nth(end) == SyntaxKind::IDENT
            && !p.has_newline_before_nth(end)
            && !matches!(p.nth_text(end), "by" | "where" | "contract")
            && !has_top_level_comma(p, end))
}

/// Whether a comma separates what the parentheses that open at the current
/// token and close before `end` hold.
fn has_top_level_comma(p: &Parser, end: usize) -> bool {
    let mut at = 1;
    while at + 1 < end {
        match p.nth(at) {
            SyntaxKind::COMMA => return true,
            SyntaxKind::LT => at = skip_balanced_angles(p, at),
            _ => at = p.group_end(at).unwrap_or(at + 1),
        }
    }
    false
}

/// The offset after a parenthesized extension receiver and its nullable markers.
pub(crate) fn parenthesized_receiver_end(p: &Parser, start: usize) -> Option<usize> {
    if p.nth(start) != SyntaxKind::L_PAREN {
        return None;
    }
    let mut end = p.group_end(start)?;
    while p.nth(end) == SyntaxKind::QUESTION {
        end += 1;
    }
    Some(end)
}

/// Parse property name with optional receiver type.
/// Pattern: `Type.propertyName`, `(Type & Any).propertyName`, or just `propertyName`
pub(crate) fn parse_property_name_and_receiver(p: &mut Parser) {
    let saved_ctx = p
        .context_error_code
        .replace(DiagnosticKind::KExpectedIdentifier);
    parse_optional_receiver(p);
    kt_parse_name(p);
    p.context_error_code = saved_ctx;
}

/// Parse property delegate: `by expr`
pub(crate) fn parse_property_delegate(p: &mut Parser) {
    let m = p.start();
    p.bump(); // by (IDENT)
    if p.is_diet() {
        // Wrap the delegate expression in EXPRESSION_BODY_STUB — the delegate type
        // is a semantic concern resolved from the delegate's getValue return type.
        let stub_m = p.start();
        p.diet_skip_expression(stub_m);
    } else {
        expressions::parse_required_expr(p);
    }
    m.complete(p, SyntaxKind::KT_PROPERTY_DELEGATE);
}

/// What can follow a property's initializer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PropertyPart {
    Getter,
    Setter,
    BackingField,
}

/// The accessor or explicit backing field of a property that starts at
/// `offset`, past its annotations and modifiers.
///
/// `get`, `set` and `field` are common names, so the token after one tells
/// whether it is a part or starts something else.
fn property_part_at(p: &Parser, offset: usize) -> Option<PropertyPart> {
    let at = skip_modifiers(p, offset);
    if p.nth(at) != SyntaxKind::IDENT {
        return None;
    }
    match p.nth_text(at) {
        "get" if is_accessor_at(p, at) => Some(PropertyPart::Getter),
        "set" if is_accessor_at(p, at) => Some(PropertyPart::Setter),
        "field" if matches!(p.nth(at + 1), SyntaxKind::COLON | SyntaxKind::EQ) => {
            Some(PropertyPart::BackingField)
        }
        _ => None,
    }
}

/// Whether the `get` or `set` at `offset` is an accessor. One with no
/// parentheses only carries a visibility or annotations, and the next member,
/// accessor or the end of the class follows it.
fn is_accessor_at(p: &Parser, offset: usize) -> bool {
    match p.nth(offset + 1) {
        SyntaxKind::L_PAREN
        | SyntaxKind::EQ
        | SyntaxKind::COLON
        | SyntaxKind::L_BRACE
        | SyntaxKind::R_BRACE
        | SyntaxKind::SEMICOLON
        | SyntaxKind::EOF
        | SyntaxKind::AT
        | SyntaxKind::KT_VAR_KW
        | SyntaxKind::KT_VAL_KW
        | SyntaxKind::KT_FUN_KW
        | SyntaxKind::KT_CLASS_KW
        | SyntaxKind::KT_INTERFACE_KW
        | SyntaxKind::KT_OBJECT_KW
        | SyntaxKind::KT_TYPEALIAS_KW => true,
        SyntaxKind::DOT | SyntaxKind::L_BRACKET | SyntaxKind::LT => false,
        SyntaxKind::IDENT => {
            let next = p.nth_text(offset + 1);
            matches!(next, "get" | "set" | "field" | "init" | "constructor")
                || is_modifier_keyword(next)
        }
        _ => p.has_newline_before_nth(offset),
    }
}

/// Parse the `part` of a property at the current token.
fn parse_property_part(p: &mut Parser, part: PropertyPart) {
    let m = p.start();
    parse_modifiers(p);
    p.bump(); // get, set or field
    if part == PropertyPart::BackingField {
        types::parse_type_clause(p);
        if p.eat(SyntaxKind::EQ) {
            expressions::parse_required_expr(p);
        }
        m.complete(p, SyntaxKind::KT_BACKING_FIELD);
        return;
    }

    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
    }
    if p.at(SyntaxKind::L_PAREN) {
        parse_accessor_params(p, part);
    }
    // A setter's return type is always wrong, which a later stage reports.
    types::parse_type_clause(p);
    parse_contract_clause(p);
    if p.at(SyntaxKind::L_BRACE) || p.at(SyntaxKind::EQ) {
        parse_accessor_body(p);
    }
    let kind = if part == PropertyPart::Getter {
        SyntaxKind::KT_GETTER
    } else {
        SyntaxKind::KT_SETTER
    };
    m.complete(p, kind);
    p.context_error_code = saved_ctx;
}

/// Parse an accessor's parameter list: `()` of a getter, or `(value)` of a
/// setter, whose type is optional. What a getter has there is skipped with no
/// report, because the syntax check of getter parameters owns that error.
fn parse_accessor_params(p: &mut Parser, part: PropertyPart) {
    let list = p.start();
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInParameterList);
    p.with_disabled_newlines(|p| {
        p.bump(); // (
        if part == PropertyPart::Setter {
            let param = p.start();
            let before = p.current_pos();
            parse_param_modifiers(p);
            if p.at(SyntaxKind::IDENT) {
                kt_parse_name(p);
            } else {
                p.error_diagnostic(DiagnosticKind::KExpectedIdentifier);
            }
            types::parse_type_clause(p);
            param.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);
            p.eat(SyntaxKind::COMMA);
            p.recover_to(
                DiagnosticKind::KUnexpectedInParameterList,
                at_accessor_params_end,
            );
        } else {
            p.skip_fault(at_accessor_params_end);
        }
        p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
    });
    p.context_error_code = saved_ctx;
    list.complete(p, SyntaxKind::KT_PARAM_LIST);
}

/// Whether an accessor's parameter list ends at the current token, with its
/// `)` or without one.
fn at_accessor_params_end(p: &Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::R_PAREN
            | SyntaxKind::EQ
            | SyntaxKind::L_BRACE
            | SyntaxKind::R_BRACE
            | SyntaxKind::SEMICOLON
    ) || crate::parser::kotlin::statements::declaration_on_new_line(p).is_some()
}

/// Parse an accessor's block body or `= expr` body, skipping it in diet mode.
fn parse_accessor_body(p: &mut Parser) {
    match (p.at(SyntaxKind::L_BRACE), p.is_diet()) {
        (true, true) => p.diet_skip_block(),
        (true, false) => crate::parser::kotlin::statements::parse_body_block(p),
        (false, true) => p.diet_skip_expression_body(),
        (false, false) => {
            p.bump(); // =
            expressions::parse_required_expr(p);
        }
    }
}
