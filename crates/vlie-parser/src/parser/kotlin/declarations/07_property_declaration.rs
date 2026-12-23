// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Property Declaration ===

/// Accessor names that end a skipped property initializer or delegate when they start
/// the next line.
const PROPERTY_ACCESSORS: &[&str] = &["get", "set"];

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
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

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
    if p.eat(SyntaxKind::COLON) && types::parse_type(p).is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInType);
    }

    // Optional type constraint list
    if p.at(SyntaxKind::IDENT) && p.current_text() == "where" {
        types::parse_type_constraint_list(p);
    }

    // Initializer, delegate, or nothing
    if p.at(SyntaxKind::EQ) && p.is_diet() && !is_const {
        p.diet_skip_expression_body(PROPERTY_ACCESSORS);
    } else if p.eat(SyntaxKind::EQ) {
        expressions::parse_required_expr(p);
    } else if p.at(SyntaxKind::IDENT) && p.current_text() == "by" {
        parse_property_delegate(p);
    }

    // Optional accessors (get/set/field) — only valid for class-level properties.
    // Skip the accessor loop whenever we are inside a function/lambda/try block AND there
    // is no class body (anonymous object, etc.) opened since we entered that function block.
    // class_body_inside_function_depth == 0 means every class-body context was opened
    // before any function body, so we are in a top-level or pure-class scope.
    if p.function_body_depth > 0 && p.class_body_inside_function_depth == 0 {
        m.complete(p, SyntaxKind::KT_PROPERTY_DECL);
        return;
    }
    loop {
        // Skip semicolons before accessors. The semicolon may be immediately followed by
        // `get`/`set`/`field` OR by modifier keywords (`public`, `private`, ...) or
        // annotations (`@`) that precede `get`/`set`. Use a lookahead scan to detect this.
        while p.at(SyntaxKind::SEMICOLON) && semicolon_before_accessor(p) {
            p.bump(); // ;
        }
        if !try_parse_property_accessor(p) {
            break;
        }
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
/// delegate) must NOT be misparsed as parenthesized receiver types.
pub(crate) fn looks_like_paren_receiver(p: &Parser) -> bool {
    let mut i = 0;
    if p.nth(i) != SyntaxKind::L_PAREN {
        return false;
    }
    i += 1;
    let mut depth = 1usize;
    loop {
        match p.nth(i) {
            SyntaxKind::EOF => return false,
            SyntaxKind::L_PAREN => {
                depth += 1;
                i += 1;
            }
            SyntaxKind::R_PAREN => {
                depth -= 1;
                if depth == 0 {
                    // Check what follows the closing paren
                    let next = p.nth(i + 1);
                    return next == SyntaxKind::DOT
                        || next == SyntaxKind::SAFE_DOT
                        || (next == SyntaxKind::IDENT
                            && !p.has_newline_before_nth(i + 1)
                            && p.nth_text(i + 1) != "by");
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
}

/// Parse property name with optional receiver type.
/// Pattern: `Type.propertyName`, `(Type & Any).propertyName`, or just `propertyName`
pub(crate) fn parse_property_name_and_receiver(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);

    // Parse annotations that precede the receiver type (e.g., `@receiver:Ann`)
    while p.at(SyntaxKind::AT) {
        parse_annotation(p);
    }

    // Parenthesized receiver type: `(Type & Any).name` or `(Type?).name`
    // Keep KT_PAREN_TYPE as a direct child of the property node.
    if p.at(SyntaxKind::L_PAREN) && looks_like_paren_receiver(p) {
        types::parse_paren_type(p);
        if !p.eat(SyntaxKind::DOT) {
            p.context_error_code = Some(DiagnosticKind::KExpectedDot);
            p.kt_expect(SyntaxKind::SAFE_DOT);
            p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
        }
        kt_parse_name(p);
        p.context_error_code = saved_ctx;
        return;
    }

    if p.at(SyntaxKind::IDENT)
        && matches!(
            p.nth(1),
            SyntaxKind::DOT | SyntaxKind::LT | SyntaxKind::QUESTION | SyntaxKind::SAFE_DOT
        )
    {
        let cp = p.checkpoint();
        if speculate_property_receiver_boundary(p) {
            p.rollback(cp);
            parse_extension_receiver(p);
            kt_parse_name(p);
        } else {
            p.rollback(cp);
            kt_parse_name(p);
        }
    } else {
        kt_parse_name(p);
    }

    p.context_error_code = saved_ctx;
}

/// Speculatively find receiver boundary for properties.
/// Like `speculate_receiver_boundary` but the name is followed by `:`, `=`, `by`, newline, etc.
pub(crate) fn speculate_property_receiver_boundary(p: &mut Parser) -> bool {
    loop {
        if p.at_end() {
            return false;
        }
        match p.current() {
            SyntaxKind::DOT => {
                // Check if next is IDENT NOT followed by DOT or LT (end of type)
                if p.nth(1) == SyntaxKind::IDENT
                    && p.nth(2) != SyntaxKind::DOT
                    && p.nth(2) != SyntaxKind::LT
                {
                    return true;
                }
                p.bump_any();
            }
            SyntaxKind::IDENT => {
                p.bump_any();
            }
            SyntaxKind::LT => {
                let mut depth = 1u32;
                p.bump_any();
                while depth > 0 && !p.at_end() {
                    match p.current() {
                        SyntaxKind::LT => depth += 1,
                        SyntaxKind::GT => depth -= 1,
                        SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => {
                            return false;
                        }
                        _ => {}
                    }
                    if depth > 0 {
                        p.bump_any();
                    }
                }
                if p.at(SyntaxKind::GT) {
                    p.bump_any();
                }
            }
            SyntaxKind::QUESTION => {
                p.bump_any();
            }
            SyntaxKind::SAFE_DOT => {
                // `?.` — nullable receiver type boundary: next must be property name
                if p.nth(1) == SyntaxKind::IDENT
                    && p.nth(2) != SyntaxKind::DOT
                    && p.nth(2) != SyntaxKind::LT
                {
                    return true;
                }
                p.bump_any();
            }
            _ => return false,
        }
    }
}

/// Parse property delegate: `by expr`
pub(crate) fn parse_property_delegate(p: &mut Parser) {
    let m = p.start();
    p.bump(); // by (IDENT)
    if p.is_diet() {
        // Wrap the delegate expression in EXPRESSION_BODY_STUB — the delegate type
        // is a semantic concern resolved from the delegate's getValue return type.
        let stub_m = p.start();
        p.diet_skip_expression(stub_m, PROPERTY_ACCESSORS);
    } else {
        expressions::parse_required_expr(p);
    }
    m.complete(p, SyntaxKind::KT_PROPERTY_DELEGATE);
}

/// Try to parse a property accessor (get/set). Returns true if one was parsed.
/// Accessors may be preceded by annotations and modifiers.
///
/// Disambiguation: `get`/`set` is an accessor only when followed by `(`, `=`, `:`,
/// `{`, or at end/newline. If followed by `.`, `[`, etc. it's an expression.
pub(crate) fn try_parse_property_accessor(p: &mut Parser) -> bool {
    // Check if current position starts an accessor:
    // [annotations/modifiers]* (get | set | field)
    if p.at(SyntaxKind::IDENT) && (p.current_text() == "get" || p.current_text() == "set") {
        if !is_accessor_context(p) {
            return false;
        }
        if p.current_text() == "get" {
            parse_getter(p);
        } else {
            parse_setter(p);
        }
        return true;
    }
    // Explicit backing field: `field: Type = expr` or `field = expr`
    // May be preceded by modifiers: `abstract field = 1`
    if p.at(SyntaxKind::IDENT) && p.current_text() == "field" {
        // field must be followed by : or = to be a backing field declaration
        if p.nth(1) == SyntaxKind::COLON || p.nth(1) == SyntaxKind::EQ {
            let m = p.start();
            p.bump(); // field
            if p.eat(SyntaxKind::COLON) {
                types::parse_type(p);
            }
            if p.eat(SyntaxKind::EQ) {
                expressions::parse_required_expr(p);
            }
            m.complete(p, SyntaxKind::KT_BACKING_FIELD);
            return true;
        }
        return false;
    }
    // Modifiers before `field`: `abstract field = 1`
    if p.at(SyntaxKind::IDENT) && is_modifier_keyword(p.current_text()) {
        // Look ahead past modifiers to see if `field` follows
        let mut offset = 0;
        loop {
            let kind = p.nth(offset);
            if kind == SyntaxKind::IDENT && is_modifier_keyword(p.nth_text(offset)) {
                offset += 1;
            } else {
                break;
            }
        }
        if p.nth(offset) == SyntaxKind::IDENT && p.nth_text(offset) == "field" {
            let after_field = p.nth(offset + 1);
            if after_field == SyntaxKind::COLON || after_field == SyntaxKind::EQ {
                let m = p.start();
                // Parse modifiers
                parse_modifiers(p);
                p.bump(); // field
                if p.eat(SyntaxKind::COLON) {
                    types::parse_type(p);
                }
                if p.eat(SyntaxKind::EQ) {
                    expressions::parse_required_expr(p);
                }
                m.complete(p, SyntaxKind::KT_BACKING_FIELD);
                return true;
            }
        }
    }
    // Annotations or modifiers before get/set/field
    if p.at(SyntaxKind::AT) || is_modifier_start(p) {
        let cp = p.checkpoint();
        // Speculatively consume annotations/modifiers
        while p.at(SyntaxKind::AT) || is_modifier_start(p) {
            if p.at(SyntaxKind::AT) {
                parse_annotation(p);
            } else {
                p.bump(); // modifier
            }
        }
        // Now check for get/set
        if p.at(SyntaxKind::IDENT)
            && (p.current_text() == "get" || p.current_text() == "set")
            && is_accessor_context(p)
        {
            // Commit: rollback and re-parse properly inside the getter/setter.
            p.rollback(cp);
            parse_accessor_with_modifiers(p);
            return true;
        }
        // Check for backing field: annotations/modifiers followed by `field :` or `field =`
        if p.at(SyntaxKind::IDENT)
            && p.current_text() == "field"
            && (p.nth(1) == SyntaxKind::COLON || p.nth(1) == SyntaxKind::EQ)
        {
            // Commit: rollback and re-parse properly with backing field
            p.rollback(cp);
            let m = p.start();
            // Parse annotations and modifiers into KT_MODIFIER_LIST inside KT_BACKING_FIELD
            let mod_m = p.start();
            while p.at(SyntaxKind::AT) || is_modifier_start(p) {
                if p.at(SyntaxKind::AT) {
                    parse_annotation(p);
                } else {
                    p.bump();
                }
            }
            mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
            p.bump(); // field
            if p.eat(SyntaxKind::COLON) {
                types::parse_type(p);
            }
            if p.eat(SyntaxKind::EQ) {
                expressions::parse_required_expr(p);
            }
            m.complete(p, SyntaxKind::KT_BACKING_FIELD);
            return true;
        }
        // Not an accessor or backing field — rollback
        p.rollback(cp);
    }
    false
}

/// Parse an accessor with leading annotations/modifiers.
pub(crate) fn parse_accessor_with_modifiers(p: &mut Parser) {
    let m = p.start();
    let mod_m = p.start();
    while p.at(SyntaxKind::AT) || is_modifier_start(p) {
        if p.at(SyntaxKind::AT) {
            parse_annotation(p);
        } else {
            p.bump();
        }
    }
    mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);

    if p.at_ident("get") {
        parse_getter_body(p, m);
    } else {
        debug_assert!(p.at_ident("set"));
        parse_setter_body(p, m);
    }
}

/// Check if the current SEMICOLON is followed by an accessor declaration.
/// Scans past modifier keywords and @-annotations to find `get`/`set`/`field`.
pub(crate) fn semicolon_before_accessor(p: &Parser) -> bool {
    let mut offset = 1; // skip the SEMICOLON itself
    loop {
        match p.nth(offset) {
            SyntaxKind::IDENT => {
                let text = p.nth_text(offset);
                if text == "get" || text == "set" || text == "field" {
                    return true;
                }
                if is_modifier_keyword(text) {
                    offset += 1;
                    continue;
                }
                return false;
            }
            SyntaxKind::AT => {
                // Skip annotation: @Name(...)
                offset += 1;
                if p.nth(offset) == SyntaxKind::IDENT {
                    offset += 1;
                }
                if p.nth(offset) == SyntaxKind::L_PAREN {
                    let mut depth = 1;
                    offset += 1;
                    while depth > 0 && p.nth(offset) != SyntaxKind::EOF {
                        if p.nth(offset) == SyntaxKind::L_PAREN {
                            depth += 1;
                        } else if p.nth(offset) == SyntaxKind::R_PAREN {
                            depth -= 1;
                        }
                        offset += 1;
                    }
                }
            }
            _ => return false,
        }
    }
}

/// Check if `get`/`set` at current position is in accessor context:
/// followed by `(`, newline boundary, EOF, `}`, or nothing else on this line.
/// NOT an accessor if followed by `.`, `[`, `(` with non-empty args (call), `<`, operators, etc.
pub(crate) fn is_accessor_context(p: &Parser) -> bool {
    match p.nth(1) {
        // get() or set(value) — accessor
        SyntaxKind::L_PAREN => true,
        // get = expr, set = expr — accessor with body
        SyntaxKind::EQ => true,
        // get: Type — accessor with return type
        SyntaxKind::COLON => true,
        // get { ... } — accessor with block body (unusual but valid)
        SyntaxKind::L_BRACE => true,
        // Definitely not an accessor
        SyntaxKind::DOT | SyntaxKind::L_BRACKET | SyntaxKind::LT => false,
        // If followed by another get/set (next accessor) or end of block, this is a
        // field-only accessor (e.g. `private set`)
        SyntaxKind::R_BRACE | SyntaxKind::EOF => true,
        SyntaxKind::IDENT => {
            // `private set` then next thing could be another accessor or declaration.
            // Return true when the following IDENT is another accessor keyword,
            // a modifier keyword (for `public get\n    private set` style),
            // OR a declaration-start keyword (`init`, `constructor`) that can only
            // appear AFTER the property is complete — e.g. `private set\n init { }`.
            let next_text = p.nth_text(1);
            matches!(next_text, "get" | "set" | "field")
                || is_modifier_keyword(next_text)
                || matches!(next_text, "init" | "constructor" | "companion" | "override")
        }
        SyntaxKind::AT => true, // next accessor starts with annotation
        // Hard declaration keywords can only start a new top-level/class declaration, so
        // `set`/`get` immediately before one must be a field-only accessor.
        SyntaxKind::KT_VAR_KW
        | SyntaxKind::KT_VAL_KW
        | SyntaxKind::KT_FUN_KW
        | SyntaxKind::KT_CLASS_KW
        | SyntaxKind::KT_INTERFACE_KW
        | SyntaxKind::KT_OBJECT_KW
        | SyntaxKind::KT_TYPEALIAS_KW => true,
        _ => {
            // On a newline boundary the bare `get`/`set` (no parens) is a field-only accessor
            // e.g. `val x: Int\n    private set`
            // In ambiguous cases, only treat as accessor on a significant newline boundary.
            p.at_newline_boundary()
        }
    }
}

/// Parse getter: `get() = expr` or `get() { ... }`
pub(crate) fn parse_getter(p: &mut Parser) {
    let m = p.start();
    parse_getter_body(p, m);
}

pub(crate) fn parse_getter_body(p: &mut Parser, m: crate::parser::marker::Marker) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
    }
    p.bump(); // get
    if p.at(SyntaxKind::L_PAREN) {
        let pl = p.start();
        p.with_disabled_newlines(|p| {
            p.bump(); // (
            while !p.at(SyntaxKind::R_PAREN) && !p.at_end() {
                if p.at(SyntaxKind::COMMA) {
                    p.bump();
                    continue;
                }
                if p.at(SyntaxKind::IDENT) || p.at(SyntaxKind::AT) {
                    let param_m = p.start();
                    parse_param_modifiers_full(p);
                    if p.at(SyntaxKind::IDENT) {
                        p.bump();
                    }
                    if p.eat(SyntaxKind::COLON) {
                        types::parse_type(p);
                    }
                    param_m.complete(p, SyntaxKind::KT_PARAM);
                    continue;
                }
                // Unexpected token: wrap it in an ERROR node, like every other recovery
                // site (rather than remapping it to a bare ERROR token).
                let em = p.start();
                p.bump_any();
                em.complete(p, SyntaxKind::ERROR);
            }
            p.kt_expect(SyntaxKind::R_PAREN);
        });
        pl.complete(p, SyntaxKind::KT_PARAM_LIST);
    }
    // Optional return type
    if p.eat(SyntaxKind::COLON) {
        types::parse_type(p);
    }
    // Contract clause: `contract [...]`
    if p.at(SyntaxKind::IDENT) && p.current_text() == "contract" {
        let contract_saved = p.context_error_code;
        p.bump(); // contract
        if p.at(SyntaxKind::L_BRACKET) {
            p.with_disabled_newlines(|p| {
                if p.context_error_code.is_none() {
                    p.context_error_code = Some(DiagnosticKind::KExpectedRBracket);
                }
                p.bump(); // [
                while !p.at(SyntaxKind::R_BRACKET) && !p.at_end() {
                    expressions::parse_expr(p);
                    if !p.at(SyntaxKind::R_BRACKET) {
                        p.eat(SyntaxKind::COMMA);
                    }
                }
                p.kt_expect(SyntaxKind::R_BRACKET);
            });
        }
        p.context_error_code = contract_saved;
    }
    // Body
    if p.at(SyntaxKind::L_BRACE) {
        if p.is_diet() {
            p.diet_skip_block();
        } else {
            crate::parser::kotlin::statements::parse_body_block(p);
        }
    } else if p.at(SyntaxKind::EQ) {
        if p.is_diet() {
            p.diet_skip_expression_body(&["set"]);
        } else {
            p.bump(); // =
            expressions::parse_required_expr(p);
        }
    }
    m.complete(p, SyntaxKind::KT_GETTER);
    p.context_error_code = saved_ctx;
}

/// Parse setter: `set(value) { ... }` or `set(value) = expr`
pub(crate) fn parse_setter(p: &mut Parser) {
    let m = p.start();
    parse_setter_body(p, m);
}

pub(crate) fn parse_setter_body(p: &mut Parser, m: crate::parser::marker::Marker) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
    }
    p.bump(); // set
    if p.at(SyntaxKind::L_PAREN) {
        let list_m = p.start();
        p.with_disabled_newlines(|p| {
            if p.context_error_code.is_none() {
                p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
            }
            p.bump(); // (
            // Optional parameter name and type — wrapped in KT_PARAM
            if p.at(SyntaxKind::IDENT) || p.at(SyntaxKind::AT) {
                let param_m = p.start();
                // Optional modifiers/annotations — use full modifier parsing to handle
                // visibility modifiers (private, protected) and annotations in setter params.
                // e.g. `set(@Ann private value)` — both annotation and modifier needed.
                parse_param_modifiers_full(p);
                if p.at(SyntaxKind::IDENT) {
                    kt_parse_name(p); // name
                }
                if p.eat(SyntaxKind::COLON) {
                    types::parse_type(p);
                }
                param_m.complete(p, SyntaxKind::KT_PARAM);
            }
            // Allow trailing comma
            p.eat(SyntaxKind::COMMA);
            p.kt_expect(SyntaxKind::R_PAREN);
        });
        list_m.complete(p, SyntaxKind::KT_PARAM_LIST);
    }
    // Explicit return type: `set(value): Unit { ... }` — syntactically allowed though always wrong.
    if p.eat(SyntaxKind::COLON) {
        types::parse_type(p);
    }
    // Contract clause: `contract [...]`
    if p.at(SyntaxKind::IDENT) && p.current_text() == "contract" {
        let contract_saved = p.context_error_code;
        p.bump(); // contract
        if p.at(SyntaxKind::L_BRACKET) {
            p.with_disabled_newlines(|p| {
                if p.context_error_code.is_none() {
                    p.context_error_code = Some(DiagnosticKind::KExpectedRBracket);
                }
                p.bump(); // [
                while !p.at(SyntaxKind::R_BRACKET) && !p.at_end() {
                    expressions::parse_expr(p);
                    if !p.at(SyntaxKind::R_BRACKET) {
                        p.eat(SyntaxKind::COMMA);
                    }
                }
                p.kt_expect(SyntaxKind::R_BRACKET);
            });
        }
        p.context_error_code = contract_saved;
    }
    // Body
    if p.at(SyntaxKind::L_BRACE) {
        if p.is_diet() {
            p.diet_skip_block();
        } else {
            crate::parser::kotlin::statements::parse_body_block(p);
        }
    } else if p.at(SyntaxKind::EQ) {
        if p.is_diet() {
            p.diet_skip_expression_body(&["get"]);
        } else {
            p.bump(); // =
            expressions::parse_required_expr(p);
        }
    }
    m.complete(p, SyntaxKind::KT_SETTER);
    p.context_error_code = saved_ctx;
}
