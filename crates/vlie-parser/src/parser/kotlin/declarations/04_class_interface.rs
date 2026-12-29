// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::core::MemberBodies;

// === Class / Interface ===

/// Parse class or interface declaration.
pub(crate) fn parse_class_or_interface(
    p: &mut Parser,
    m: crate::parser::marker::Marker,
    modifiers: ConsumedModifiers,
) {
    let is_interface = p.at(SyntaxKind::KT_INTERFACE_KW);
    p.bump(); // class or interface keyword

    // Name
    if p.at(SyntaxKind::IDENT) {
        kt_parse_name(p);
    } else {
        // Restore the enclosing context afterwards, because a class nested
        // in a class body would otherwise leave that body with none.
        let saved = p
            .context_error_code
            .replace(DiagnosticKind::KExpectedClassName);
        p.kt_expect(SyntaxKind::IDENT);
        p.context_error_code = saved;
    }

    // Optional type parameters
    let has_type_params = types::parse_optional_type_params(p);

    // Optional primary constructor (may be preceded by modifiers/annotations)
    if at_primary_constructor(p) {
        parse_primary_constructor(p);
    }

    // Optional supertype list: `: SuperType, Interface`
    if p.at(SyntaxKind::COLON) {
        parse_super_type_list(p);
    }

    // Optional type constraint list: `where T : A, T : B`
    types::parse_optional_type_constraints(p, has_type_params);

    // Optional body
    if p.at(SyntaxKind::L_BRACE) {
        parse_declared_class_body(
            p,
            ClassBody {
                is_enum: modifiers.is_enum,
                is_interface,
                is_bodiless: modifiers.is_bodiless,
            },
        );
    }

    m.complete(p, SyntaxKind::KT_CLASS_DECL);
}

/// Whether a primary constructor starts at the current token: its parameter
/// list or the `constructor` keyword, past annotations and modifiers.
pub(super) fn at_primary_constructor(p: &Parser) -> bool {
    let at = skip_modifiers(p, 0);
    p.nth(at) == SyntaxKind::L_PAREN || p.nth_is_ident(at, "constructor")
}

/// Parse primary constructor: `[modifiers] constructor(val x: Int, y: String)` or just `(params)`
pub(crate) fn parse_primary_constructor(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    let m = p.start();
    if is_modifier_start(p) {
        parse_modifiers(p);
    }
    let has_ctor = p.at_ident("constructor");
    if has_ctor {
        p.bump();
    }
    // Parameter list wrapped in KT_CLASS_PARAM_LIST (matches PSI VALUE_PARAMETER_LIST)
    let has_parens = p.at(SyntaxKind::L_PAREN);
    if has_parens {
        let list_m = p.start();
        p.with_disabled_newlines(|p| {
            if p.context_error_code.is_none() {
                p.context_error_code = Some(DiagnosticKind::KUnexpectedInClassParameterList);
            }
            p.bump(); // (
            parse_comma_list(
                p,
                SyntaxKind::R_PAREN,
                DiagnosticKind::KUnexpectedInClassParameterList,
                crate::parser::kotlin::statements::at_unclosed_parameter_list_end,
                parse_class_param,
            );
            p.kt_expect(SyntaxKind::R_PAREN);
        });
        list_m.complete(p, SyntaxKind::KT_CLASS_PARAM_LIST);
    } else if has_ctor {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
    }
    m.complete(p, SyntaxKind::KT_PRIMARY_CONSTRUCTOR);
    p.context_error_code = saved_ctx;
}

/// Parse a class parameter: `val name: Type = default` or just `name: Type`
pub(crate) fn parse_class_param(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInClassParameterList);
    }
    let m = p.start();
    let before = p.current_pos();
    parse_param_modifiers(p);
    // Optional val/var
    if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
        p.bump();
    }
    // Name
    kt_parse_name(p);
    // Type
    types::parse_type_clause(p);
    // Default value
    if p.eat(SyntaxKind::EQ) {
        expressions::parse_required_expr(p);
    }
    m.complete_unless_empty(p, before, SyntaxKind::KT_CLASS_PARAM);
    p.context_error_code = saved_ctx;
}

/// Parse supertype list: `: Base(args), Interface`
pub(crate) fn parse_super_type_list(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    let m = p.start();
    p.bump(); // :
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInSuperTypeList);
    }
    parse_super_type_entry(p);
    while p.eat(SyntaxKind::COMMA) {
        parse_super_type_entry(p);
    }
    m.complete(p, SyntaxKind::KT_SUPER_TYPE_LIST);
    p.context_error_code = saved_ctx;
}

/// Parse a single supertype entry: `Base(args)` or `Interface` or `Interface by delegate`.
/// Every entry is wrapped in KT_DELEGATION_SPECIFIER so the supertype list is uniform,
/// matching `KtDelegationSpecifier = KtType KtValueArgList? | 'by' KtExpr`.
pub(crate) fn parse_super_type_entry(p: &mut Parser) {
    let del = p.start();
    types::expect_type(p);
    // Optional constructor call
    if p.at(SyntaxKind::L_PAREN) {
        expressions::parse_value_arg_list_raw(p);
    }
    // Optional delegation: `by expr`
    if p.at(SyntaxKind::IDENT) && p.current_text() == "by" {
        p.bump(); // by
        // Suppress trailing lambda: `{ }` after the delegation expression is the class body
        let old = p.no_trailing_lambda;
        p.no_trailing_lambda = true;
        expressions::parse_required_expr(p);
        p.no_trailing_lambda = old;
    }
    del.complete(p, SyntaxKind::KT_DELEGATION_SPECIFIER);
}

/// What the declaration around a class body says about its members.
#[derive(Clone, Copy, Default)]
pub(crate) struct ClassBody {
    /// Whether the body starts with enum entries.
    pub(crate) is_enum: bool,
    /// Whether a member function may omit its body, although a class nested
    /// in this one may not leave out its members' bodies.
    pub(crate) is_interface: bool,
    /// Whether no declaration at any depth of it has a body.
    pub(crate) is_bodiless: bool,
}

/// Parse the body of an object literal or an enum entry: `{ members }`
pub(crate) fn parse_class_body(p: &mut Parser) {
    parse_declared_class_body(p, ClassBody::default());
}

/// Parse a class body: `{ members }`, or `{ entries; members }` of an enum.
pub(crate) fn parse_declared_class_body(p: &mut Parser, body: ClassBody) {
    let saved_members = p.member_bodies;
    p.member_bodies = if body.is_bodiless || saved_members == MemberBodies::Never {
        MemberBodies::Never
    } else if body.is_interface {
        MemberBodies::Optional
    } else {
        MemberBodies::Required
    };
    // A class body is its own scope: what's wrong inside it is wrong in a
    // class body, wherever the class is declared, so it never inherits the
    // code of the block or expression around it.
    let saved_ctx = p
        .context_error_code
        .replace(DiagnosticKind::KUnexpectedInClassBody);
    let m = p.start();
    p.kt_expect(SyntaxKind::L_BRACE);

    // Reset newlines so class body members are delimited by newlines correctly
    // even when the class body is nested inside a `with_disabled_newlines` context
    // (e.g. an object literal passed as a function argument).
    let mut had_content = false;
    // An enum's entries come first and end at a `;`.
    let mut in_entries = body.is_enum;
    p.with_newlines_reset(|p| {
        p.with_class_body(|p| {
            while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
                had_content = true;
                // Standalone `;` between class members is valid Kotlin.
                if p.eat(SyntaxKind::SEMICOLON) {
                    in_entries = false;
                    continue;
                }
                if in_entries {
                    if at_enum_entry(p) {
                        in_entries = parse_enum_entry(p);
                        continue;
                    }
                    p.missing_token_diagnostic(DiagnosticKind::KUnexpectedInClassBody);
                    in_entries = false;
                }
                if !try_parse_declaration(p) {
                    skip_non_declaration(p, DiagnosticKind::KUnexpectedInClassBody);
                }
            }
        });
    }); // with_newlines_reset

    p.kt_expect_block_close(had_content);
    m.complete(p, SyntaxKind::KT_CLASS_BODY);
    p.context_error_code = saved_ctx;
    p.member_bodies = saved_members;
}

/// Whether a modifier keyword at `offset` is an enum entry's name, which it is
/// only before a `,`, a `;` or the `}`: `enum class E { inline, open }`.
fn is_entry_name_at(p: &Parser, offset: usize) -> bool {
    matches!(
        p.nth(offset + 1),
        SyntaxKind::COMMA | SyntaxKind::SEMICOLON | SyntaxKind::R_BRACE
    )
}

/// Whether an enum entry starts at the current token: a name past annotations
/// and modifiers. `in` isn't one of an entry's modifiers, and a later stage
/// rejects it.
fn at_enum_entry(p: &Parser) -> bool {
    let mut at = 0;
    loop {
        at = skip_annotations(p, at);
        match p.nth(at) {
            SyntaxKind::KT_IN_KW => at += 1,
            SyntaxKind::IDENT
                if is_modifier_keyword(p.nth_text(at)) && !is_entry_name_at(p, at) =>
            {
                at += 1;
            }
            SyntaxKind::IDENT => return !matches!(p.nth_text(at), "constructor" | "init"),
            _ => return false,
        }
    }
}

/// Parse an enum entry with the `,` or the `;` after it:
/// `@Ann ENTRY(args) { body },`. Returns whether another entry can follow.
fn parse_enum_entry(p: &mut Parser) -> bool {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
    }
    let m = p.start();
    parse_modifiers_while(p, |p| {
        p.at(SyntaxKind::KT_IN_KW) || (is_modifier_start(p) && !is_entry_name_at(p, 0))
    });
    kt_parse_name(p); // entry name
    if p.at(SyntaxKind::L_PAREN) {
        expressions::parse_value_arg_list_raw(p);
    }
    if p.at(SyntaxKind::L_BRACE) {
        parse_class_body(p);
    }
    let comma = p.eat(SyntaxKind::COMMA);
    let semicolon = !comma && p.eat(SyntaxKind::SEMICOLON);
    if !comma && !semicolon && !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        p.missing_token_diagnostic(DiagnosticKind::KUnexpectedInClassBody);
    }
    m.complete(p, SyntaxKind::KT_ENUM_ENTRY);
    p.context_error_code = saved_ctx;
    !semicolon
}
