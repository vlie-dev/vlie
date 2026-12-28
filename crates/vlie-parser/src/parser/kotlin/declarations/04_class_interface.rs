// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Class / Interface ===

/// Parse class or interface declaration.
pub(crate) fn parse_class_or_interface(
    p: &mut Parser,
    m: crate::parser::marker::Marker,
    is_enum: bool,
    is_expect: bool,
    is_external: bool,
) {
    // Kotlin interface, expect-class, and external-class members may omit bodies.
    let is_interface = p.at(SyntaxKind::KT_INTERFACE_KW);
    if is_interface || is_expect || is_external {
        p.implicit_no_body_depth += 1;
    }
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
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Optional primary constructor (may be preceded by modifiers/annotations)
    if p.at(SyntaxKind::L_PAREN)
        || (p.at(SyntaxKind::IDENT) && p.current_text() == "constructor")
        || (p.at(SyntaxKind::AT) && looks_like_primary_constructor(p))
        || (p.at(SyntaxKind::IDENT)
            && is_modifier_keyword(p.current_text())
            && looks_like_primary_constructor(p))
    {
        parse_primary_constructor(p);
    }

    // Optional supertype list: `: SuperType, Interface`
    if p.at(SyntaxKind::COLON) {
        parse_super_type_list(p);
    }

    // Optional type constraint list: `where T : A, T : B`
    if p.at(SyntaxKind::IDENT) && p.current_text() == "where" {
        types::parse_type_constraint_list(p);
    }

    // Optional body
    if p.at(SyntaxKind::L_BRACE) {
        if is_enum {
            parse_enum_class_body(p);
        } else {
            parse_class_body(p);
        }
    }

    if is_interface || is_expect || is_external {
        p.implicit_no_body_depth -= 1;
    }
    m.complete(p, SyntaxKind::KT_CLASS_DECL);
}

/// Lookahead: does this look like modifiers/annotations followed by `constructor` or `(`?
/// Used to detect `@Ann constructor(...)` or `private constructor(...)` patterns.
pub(crate) fn looks_like_primary_constructor(p: &Parser) -> bool {
    let mut offset = 0;
    loop {
        let kind = p.nth(offset);
        match kind {
            SyntaxKind::L_PAREN => return true,
            SyntaxKind::IDENT => {
                let text = p.nth_text(offset);
                if text == "constructor" {
                    return true;
                }
                if is_modifier_keyword(text) {
                    offset += 1;
                    continue;
                }
                // Not a modifier, not constructor — e.g. supertype identifier
                return false;
            }
            SyntaxKind::AT => {
                // Skip annotation: @Ident possibly followed by (...)
                offset += 1; // @
                if p.nth(offset) == SyntaxKind::IDENT {
                    offset += 1; // name
                    // Skip qualified parts
                    while p.nth(offset) == SyntaxKind::DOT && p.nth(offset + 1) == SyntaxKind::IDENT
                    {
                        offset += 2;
                    }
                    // Skip optional parens (balanced)
                    if p.nth(offset) == SyntaxKind::L_PAREN {
                        offset += 1;
                        let mut depth = 1u32;
                        while depth > 0 {
                            match p.nth(offset) {
                                SyntaxKind::L_PAREN => depth += 1,
                                SyntaxKind::R_PAREN => depth -= 1,
                                SyntaxKind::EOF => return false,
                                _ => {}
                            }
                            offset += 1;
                        }
                    }
                }
                continue;
            }
            // Skip whitespace/newlines in lookahead is handled by nth() already
            _ => return false,
        }
    }
}

/// Parse primary constructor: `[modifiers] constructor(val x: Int, y: String)` or just `(params)`
pub(crate) fn parse_primary_constructor(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    let m = p.start();
    // Optional modifiers/annotations before `constructor`
    if p.at(SyntaxKind::AT) || (p.at(SyntaxKind::IDENT) && is_modifier_keyword(p.current_text())) {
        parse_modifiers(p);
    }
    // Optional `constructor` keyword
    let has_ctor = p.at(SyntaxKind::IDENT) && p.current_text() == "constructor";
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
            while !p.at(SyntaxKind::R_PAREN)
                && !p.at_end()
                && !crate::parser::kotlin::statements::at_unclosed_parameter_list_end(p)
            {
                let before = p.current_pos();
                parse_class_param(p);
                if !p.at(SyntaxKind::R_PAREN) {
                    p.kt_expect(SyntaxKind::COMMA);
                }
                // If neither parse_class_param nor expect(COMMA) advanced, skip one token
                // to prevent infinite looping on invalid input (e.g. `<T>` in param position).
                if p.current_pos() == before && !p.at(SyntaxKind::R_PAREN) && !p.at_end() {
                    let em = p.start();
                    p.bump_any();
                    em.complete(p, SyntaxKind::ERROR);
                }
            }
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
    // Optional modifiers (annotations, vararg, visibility modifiers) — only parse
    // if the current token is actually a modifier (not a parameter name).
    // Use is_param_modifier_context which correctly handles: annotation, val/var,
    // modifier followed by another modifier, and modifier followed by name:.
    if p.at(SyntaxKind::AT)
        || (p.at(SyntaxKind::IDENT) && p.current_text() == "vararg")
        || (p.at(SyntaxKind::IDENT) && is_param_modifier_context(p))
    {
        parse_modifiers(p);
    }
    // Optional val/var
    if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
        p.bump();
    }
    // Name
    kt_parse_name(p);
    // Type
    if p.eat(SyntaxKind::COLON) {
        types::parse_type(p);
    }
    // Default value
    if p.eat(SyntaxKind::EQ) {
        expressions::parse_required_expr(p);
    }
    m.complete(p, SyntaxKind::KT_CLASS_PARAM);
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

/// Public wrapper for object literal parsing.
pub(crate) fn parse_super_type_list_public(p: &mut Parser) {
    parse_super_type_list(p);
}

/// Public wrapper for class body parsing (non-enum).
pub(crate) fn parse_class_body_public(p: &mut Parser) {
    parse_class_body(p);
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

/// Parse class body: `{ members }`
pub(crate) fn parse_class_body(p: &mut Parser) {
    parse_class_body_inner(p, false);
}

/// Parse enum class body: `{ entries; members }`
pub(crate) fn parse_enum_class_body(p: &mut Parser) {
    parse_class_body_inner(p, true);
}

pub(crate) fn parse_class_body_inner(p: &mut Parser, is_enum: bool) {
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
    p.with_newlines_reset(|p| {
        p.with_class_body(|p| {
            while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
                had_content = true;
                // Standalone `;` between class members is valid Kotlin.
                if p.eat(SyntaxKind::SEMICOLON) {
                    continue;
                }
                // Enum entries (if this is an enum class)
                if is_enum && is_enum_entry_start(p) {
                    parse_enum_entry(p);
                    continue;
                }
                // Modifier keyword used directly as an enum entry name: `enum class E { inline }`
                if is_enum
                    && p.at(SyntaxKind::IDENT)
                    && is_modifier_keyword(p.current_text())
                    && is_modifier_keyword_as_enum_entry_name(p)
                {
                    parse_enum_entry(p);
                    continue;
                }
                // Enum entries with modifiers/annotations: modifier keywords or @ followed by an entry name
                if is_enum
                    && ((p.at(SyntaxKind::IDENT) && is_modifier_keyword(p.current_text()))
                        || p.at(SyntaxKind::KT_IN_KW)
                        || p.at(SyntaxKind::AT))
                    && is_enum_entry_with_modifiers(p)
                {
                    parse_enum_entry_with_modifiers(p);
                    continue;
                }
                let before = p.current_pos();
                let cp = p.checkpoint();
                if !parse_declaration(p) {
                    p.rollback(cp);
                    // If current token starts a modifier, emit a KT_MODIFIER_LIST (e.g. dangling @Ann).
                    // Do NOT call bump_any() afterwards — parse_modifiers already consumed tokens.
                    // Only call bump_any() when nothing was consumed to avoid infinite loop.
                    if is_modifier_start(p) {
                        parse_modifiers(p);
                        p.error_context_diagnostic(DiagnosticKind::KUnexpectedInClassBody);
                    } else if p.current_pos() == before {
                        // Nothing consumed — skip one token as recovery to prevent infinite loop.
                        // Guard: don't bump R_BRACE (loop exit) or EOF.
                        if !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
                            p.error_and_bump_context_diagnostic(
                                DiagnosticKind::KUnexpectedInClassBody,
                            );
                        }
                    }
                }
            }
        });
    }); // with_newlines_reset

    p.kt_expect_block_close(had_content);
    m.complete(p, SyntaxKind::KT_CLASS_BODY);
    p.context_error_code = saved_ctx;
}

/// Heuristic: are we looking at modifier(s) followed by an enum entry name?
/// Looks ahead past modifier keywords to find an IDENT that looks like an entry.
pub(crate) fn is_enum_entry_with_modifiers(p: &Parser) -> bool {
    // Look ahead past modifier keywords (IDENT modifiers, `in` keyword, and annotations)
    let mut offset = 0;
    loop {
        let kind = p.nth(offset);
        if (kind == SyntaxKind::IDENT && is_modifier_keyword(p.nth_text(offset)))
            || kind == SyntaxKind::KT_IN_KW
        {
            offset += 1;
        } else if kind == SyntaxKind::AT {
            // Skip annotation: `@ [IDENT :] IDENT optional (...)` — includes use-site targets
            // e.g. `@Ann(...)` or `@property:Ann(...)` or `@[Ann1, Ann2]`
            offset += 1; // skip @
            if p.nth(offset) == SyntaxKind::L_BRACKET {
                // Bracket annotation: @[Ann1 Ann2] — skip to matching ]
                offset += 1;
                let mut depth = 1;
                while depth > 0 {
                    let k = p.nth(offset);
                    if k == SyntaxKind::L_BRACKET {
                        depth += 1;
                    } else if k == SyntaxKind::R_BRACKET {
                        depth -= 1;
                    } else if k == SyntaxKind::EOF {
                        return false;
                    }
                    offset += 1;
                }
            } else {
                if p.nth(offset) == SyntaxKind::IDENT {
                    offset += 1; // skip annotation name or use-site target
                }
                // Use-site target: `@property:Ann` — skip the colon and annotation name
                if p.nth(offset) == SyntaxKind::COLON {
                    offset += 1; // skip :
                    if p.nth(offset) == SyntaxKind::IDENT {
                        offset += 1; // skip annotation name after target
                    }
                }
                if p.nth(offset) == SyntaxKind::L_PAREN {
                    // Skip balanced parens
                    offset += 1;
                    let mut depth = 1;
                    while depth > 0 {
                        let k = p.nth(offset);
                        if k == SyntaxKind::L_PAREN {
                            depth += 1;
                        } else if k == SyntaxKind::R_PAREN {
                            depth -= 1;
                        } else if k == SyntaxKind::EOF {
                            return false;
                        }
                        offset += 1;
                    }
                }
            }
        } else {
            break;
        }
    }
    // After modifiers, we need a non-modifier IDENT
    if p.nth(offset) != SyntaxKind::IDENT {
        return false;
    }
    let text = p.nth_text(offset);
    if is_modifier_keyword(text) {
        return false;
    }
    // These identifiers start declarations, not enum entries
    if matches!(
        text,
        "constructor" | "init" | "fun" | "val" | "var" | "typealias" | "companion" | "context"
    ) {
        return false;
    }
    // Check what follows the entry name — should be entry-like tokens
    let after = p.nth(offset + 1);
    matches!(
        after,
        SyntaxKind::L_PAREN
            | SyntaxKind::COMMA
            | SyntaxKind::SEMICOLON
            | SyntaxKind::L_BRACE
            | SyntaxKind::R_BRACE
    )
}

/// Parse an enum entry that starts with modifier keywords.
pub(crate) fn parse_enum_entry_with_modifiers(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
    }
    let m = p.start();
    // Parse modifiers — includes variance modifiers (in/out) which may be hard keywords
    parse_enum_modifiers(p);
    kt_parse_name(p); // entry name
    // Optional args
    if p.at(SyntaxKind::L_PAREN) {
        expressions::parse_value_arg_list_raw(p);
    }
    // Optional body
    if p.at(SyntaxKind::L_BRACE) {
        parse_class_body(p);
    }
    // Separator
    if !p.eat(SyntaxKind::COMMA) {
        p.eat(SyntaxKind::SEMICOLON);
    }
    m.complete(p, SyntaxKind::KT_ENUM_ENTRY);
    p.context_error_code = saved_ctx;
}

/// Parse modifiers in enum entry context — handles `in` keyword as variance modifier.
pub(crate) fn parse_enum_modifiers(p: &mut Parser) {
    let has_mods = is_modifier_start(p) || p.at(SyntaxKind::KT_IN_KW);
    if !has_mods {
        return;
    }
    let m = p.start();
    let mut consumed = false;
    while is_modifier_start(p) || p.at(SyntaxKind::KT_IN_KW) {
        if p.at(SyntaxKind::AT) {
            parse_annotation(p);
            consumed = true;
        } else if p.at(SyntaxKind::KT_IN_KW) {
            p.bump();
            consumed = true;
        } else if p.at(SyntaxKind::IDENT) {
            let text = p.current_text();
            let next = p.nth(1);
            if (text == "enum"
                || text == "data"
                || text == "value"
                || text == "sealed"
                || text == "annotation")
                && (next == SyntaxKind::KT_CLASS_KW || next == SyntaxKind::KT_INTERFACE_KW)
            {
                break;
            }
            if text == "companion" && next == SyntaxKind::KT_OBJECT_KW {
                break;
            }
            p.bump();
            consumed = true;
        } else {
            break;
        }
    }
    if consumed {
        m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
    } else {
        m.abandon(p);
    }
}

/// Heuristic: is a modifier keyword being used directly as an enum entry name?
/// E.g. `enum class My { inline }` — `inline` is a modifier keyword but the entry name here.
/// Requires no non-modifier IDENT to follow (that would be handled by `is_enum_entry_with_modifiers`).
pub(crate) fn is_modifier_keyword_as_enum_entry_name(p: &Parser) -> bool {
    debug_assert!(p.at(SyntaxKind::IDENT) && is_modifier_keyword(p.current_text()));
    let next = p.nth(1);
    matches!(
        next,
        SyntaxKind::L_PAREN
            | SyntaxKind::COMMA
            | SyntaxKind::SEMICOLON
            | SyntaxKind::L_BRACE
            | SyntaxKind::R_BRACE
    )
}

/// Heuristic: is this an enum entry? (IDENT followed by `(`, `,`, `;`, `{`, or at end of enum)
pub(crate) fn is_enum_entry_start(p: &Parser) -> bool {
    if !p.at(SyntaxKind::IDENT) {
        return false;
    }
    // Not a modifier keyword that starts a declaration
    if is_modifier_keyword(p.current_text()) {
        return false;
    }
    // Not a class-body declaration keyword
    let text = p.current_text();
    if matches!(
        text,
        "constructor" | "init" | "fun" | "val" | "var" | "typealias" | "companion" | "context"
    ) {
        return false;
    }
    let next = p.nth(1);
    matches!(
        next,
        SyntaxKind::L_PAREN
            | SyntaxKind::COMMA
            | SyntaxKind::SEMICOLON
            | SyntaxKind::L_BRACE
            | SyntaxKind::R_BRACE
    )
}

/// Parse an enum entry: `ENTRY(args) { body }` followed by `,` or `;`
pub(crate) fn parse_enum_entry(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
    }
    let m = p.start();
    kt_parse_name(p); // entry name
    // Optional args
    if p.at(SyntaxKind::L_PAREN) {
        expressions::parse_value_arg_list_raw(p);
    }
    // Optional body
    if p.at(SyntaxKind::L_BRACE) {
        parse_class_body(p);
    }
    // Separator
    if !p.eat(SyntaxKind::COMMA) {
        p.eat(SyntaxKind::SEMICOLON);
    }
    m.complete(p, SyntaxKind::KT_ENUM_ENTRY);
    p.context_error_code = saved_ctx;
}
