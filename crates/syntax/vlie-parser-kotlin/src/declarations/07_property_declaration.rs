// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Property Declaration ===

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
        crate::diet::diet_skip_expression(p, stub_m, |p| {
            expressions::parse_required_expr(p);
        });
    } else {
        expressions::parse_required_expr(p);
    }
    m.complete(p, SyntaxKind::KT_PROPERTY_DELEGATE);
}

/// What can follow a property's initializer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PropertyPart {
    Getter,
    Setter,
    BackingField,
}

/// The accessor or explicit backing field of a property that starts at
/// `offset`, past its annotations and modifiers.
///
/// `get`, `set` and `field` are common names, so the token after one tells
/// whether it is a part or starts something else.
pub(crate) fn property_part_at(p: &Parser, offset: usize) -> Option<PropertyPart> {
    property_part_head_at(p, skip_modifiers(p, offset))
}

/// Classify the actual head of a property part after parsing its modifiers.
pub(crate) fn property_part_head_at(p: &Parser, at: usize) -> Option<PropertyPart> {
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

/// Parse an accessor's parameter list: `()` of a getter, or `(value)` of a
/// setter, whose type is optional. A parameter that a getter has is parsed too,
/// and only a missing type in it is reported here, because the syntax check of
/// getter parameters owns the rest.
pub(crate) fn parse_accessor_params(p: &mut Parser, part: PropertyPart) {
    let is_setter = part == PropertyPart::Setter;
    let list = p.start();
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInParameterList);
    p.with_disabled_newlines(|p| {
        p.bump(); // (
        let param = p.start();
        let before = p.current_pos();
        parse_param_modifiers(p);
        if p.at(SyntaxKind::IDENT) {
            kt_parse_name(p);
        } else if is_setter {
            p.error_diagnostic(DiagnosticKind::KExpectedIdentifier);
        }
        types::parse_type_clause(p);
        param.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);
        p.eat(SyntaxKind::COMMA);
        if is_setter {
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
    ) || crate::statements::declaration_on_new_line(p).is_some()
}
