// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::core::SkipEnd;

// === Function Declaration ===

/// Parse function declaration: `fun <T> Type.name(params): RetType { body }`
/// When there is no function name, emits `KT_ANONYMOUS_FUN_EXPR` instead of `KT_FUN_DECL`
/// to match the Kotlin compiler's PSI tree for nameless functions.
/// `is_inline` — true when the `inline` modifier precedes this `fun`; inline bodies are kept
/// in diet mode because they are needed for inlining at call sites.
pub(crate) fn parse_fun_decl(p: &mut Parser, m: crate::parser::marker::Marker, is_inline: bool) {
    p.bump(); // fun

    // Optional type parameters
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Function name, possibly with receiver type (spec D12)
    let has_name = parse_fun_name_and_receiver(p);

    // Optional type parameters in deprecated postfix position: `fun foo<T>()`.
    // The canonical Kotlin syntax places type params before the name (`fun <T> foo()`),
    // but the compiler also accepts and parses (with a warning) the postfix form.
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Parameter list
    if p.at(SyntaxKind::L_PAREN) {
        parse_fun_param_list(p);
    } else {
        p.kt_expect_in(SyntaxKind::L_PAREN, DiagnosticKind::KExpectedLParen);
    }

    // Optional return type
    if p.eat(SyntaxKind::COLON) {
        types::expect_type(p);
    }

    // Optional contract clause and type constraint list, in either order
    let has_contract = parse_contract_clause(p);
    if p.at(SyntaxKind::IDENT) && p.current_text() == "where" {
        types::parse_type_constraint_list(p);
    }
    if !has_contract {
        parse_contract_clause(p);
    }

    // Optional body (block or `= expr`). An `inline` function's body stays in full, with
    // every declaration inside it, even in a diet parse.
    if p.at(SyntaxKind::L_BRACE) || p.at(SyntaxKind::EQ) {
        if is_inline {
            p.with_full_bodies(parse_fun_body);
        } else {
            parse_fun_body(p);
        }
    } else if p.method_body_required && has_name {
        // Named concrete function without body: emit ERROR node + diagnostic.
        // Anonymous functions like `fun T.()` used as type values are valid without a body.
        // HIR lowering sees ERROR → Some(Expr::Missing).
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::KConcreteFunctionWithoutBody);
        em.complete(p, SyntaxKind::ERROR);
    }
    // abstract / external / expect / anonymous: no body is valid — no ERROR node, no diagnostic.

    let kind = if has_name {
        SyntaxKind::KT_FUN_DECL
    } else {
        SyntaxKind::KT_ANONYMOUS_FUN_EXPR
    };
    m.complete(p, kind);
}

/// Parse the `contract [effect, ...]` clause of a function or an accessor.
/// Returns `false`, consuming nothing, when there is none.
pub(super) fn parse_contract_clause(p: &mut Parser) -> bool {
    if !p.at(SyntaxKind::IDENT)
        || p.current_text() != "contract"
        || p.nth(1) != SyntaxKind::L_BRACKET
    {
        return false;
    }
    p.bump(); // contract
    p.with_disabled_newlines(|p| {
        p.bump(); // [
        while !p.at(SyntaxKind::R_BRACKET) && !p.at_end() {
            expressions::parse_required_expr(p);
            if !p.eat(SyntaxKind::COMMA) {
                break;
            }
        }
        if p.kt_expect_in(SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket) {
            return;
        }
        // Skip what isn't an effect, up to the clause's end or the body. A skip
        // that stops at its token budget goes on in the next `ERROR` node, so
        // the function keeps its body.
        let at_clause_end = |p: &Parser| {
            matches!(
                p.current(),
                SyntaxKind::R_BRACKET
                    | SyntaxKind::L_BRACE
                    | SyntaxKind::R_BRACE
                    | SyntaxKind::EQ
                    | SyntaxKind::SEMICOLON
            )
        };
        while p.skip_to_recovery_point(at_clause_end) == SkipEnd::Budget {}
        p.eat(SyntaxKind::R_BRACKET);
    });
    true
}

/// Parse a function's block body or `= expr` body, skipping it in diet mode.
fn parse_fun_body(p: &mut Parser) {
    if p.at(SyntaxKind::L_BRACE) {
        if p.is_diet() {
            p.diet_skip_block();
        } else {
            crate::parser::kotlin::statements::parse_body_block(p);
        }
    } else if p.is_diet() {
        p.diet_skip_expression_body();
    } else {
        p.bump(); // =
        // After `=`, check if this is an annotated declaration (e.g. `= @Anno class Foo {}`)
        // which PSI includes as a local declaration in the function body. Kotlin requires
        // an expression here (EXPRESSION_EXPECTED) — a declaration isn't valid, so flag it.
        if is_expression_body_declaration(p) {
            p.error_diagnostic(DiagnosticKind::KExpressionBodyIsDeclaration);
            parse_declaration(p);
        } else {
            expressions::parse_required_expr(p);
        }
    }
}

/// Check if position after `=` in a function looks like an annotated declaration
/// (class/interface) rather than an expression. Only triggers when annotations precede the keyword.
pub(crate) fn is_expression_body_declaration(p: &Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false;
    }
    let mut offset = 0;
    // Skip annotations and modifier keywords
    loop {
        let kind = p.nth(offset);
        if kind == SyntaxKind::AT {
            offset += 1; // @
            if p.nth(offset) == SyntaxKind::IDENT {
                offset += 1; // name
            }
            if p.nth(offset) == SyntaxKind::L_PAREN {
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
        } else if kind == SyntaxKind::IDENT && is_modifier_keyword(p.nth_text(offset)) {
            offset += 1;
        } else {
            break;
        }
    }
    // Only class/interface — object literals are expressions
    matches!(
        p.nth(offset),
        SyntaxKind::KT_CLASS_KW | SyntaxKind::KT_INTERFACE_KW
    )
}

/// Parse function name with optional receiver type (spec D12 backtracking).
///
/// Pattern: `ReceiverType.functionName(...)` vs just `functionName(...)`
/// We detect this by looking for IDENT followed by `(` after the last DOT.
/// Also handles anonymous functions with receiver but no name: `fun T.()`.
///
/// Returns `true` if a function name was parsed.
pub(crate) fn parse_fun_name_and_receiver(p: &mut Parser) -> bool {
    // Parse annotations that precede the receiver type (e.g., `@receiver:Ann`)
    while p.at(SyntaxKind::AT) {
        parse_annotation(p);
    }

    skip_missing_receiver(p);

    if !p.at(SyntaxKind::IDENT) && !p.at(SyntaxKind::L_PAREN) {
        return false;
    }

    // Simple case: just a function name (IDENT followed by `(`)
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::L_PAREN {
        kt_parse_name(p); // function name
        return true;
    }

    // Could be receiver type: IDENT DOT ... or IDENT<T> DOT ... or (FnType) DOT ...
    if p.at(SyntaxKind::IDENT)
        && (p.nth(1) == SyntaxKind::DOT
            || p.nth(1) == SyntaxKind::LT
            || p.nth(1) == SyntaxKind::QUESTION
            || p.nth(1) == SyntaxKind::SAFE_DOT)
        || p.at(SyntaxKind::L_PAREN)
    {
        // A parenthesized receiver type ends at its own `)`: `(FnType).name(...)`.
        if p.at(SyntaxKind::L_PAREN) && looks_like_paren_receiver(p) {
            parse_extension_receiver(p);
            if p.at(SyntaxKind::IDENT) {
                kt_parse_name(p); // function name
                return true;
            }
            return false;
        } else {
            // Speculate: try to find receiver boundary
            let cp = p.checkpoint();
            if speculate_receiver_boundary(p) {
                // Found receiver + DOT + name pattern
                // Now re-parse properly
                p.rollback(cp);
                parse_extension_receiver(p);
                // For anonymous functions the name may be absent (e.g. `fun T.()`)
                if p.at(SyntaxKind::IDENT) {
                    kt_parse_name(p); // function name
                    return true;
                }
                return false;
            } else {
                p.rollback(cp);
                if p.at(SyntaxKind::IDENT) {
                    kt_parse_name(p); // just function name
                    return true;
                }
            }
        } // end else (non-paren receiver branch)
    } else if p.at(SyntaxKind::IDENT) {
        kt_parse_name(p); // simple function name
        return true;
    }
    false
}

/// Speculatively find receiver boundary: consume tokens until we find
/// the DOT that's followed by IDENT + `(`. Returns true if found.
/// Also accepts DOT followed directly by `(` — anonymous function with receiver, no name.
pub(crate) fn speculate_receiver_boundary(p: &mut Parser) -> bool {
    // We need to find a DOT where the IDENT after it is followed by `(`
    // This is the receiver.functionName boundary.
    // Anonymous function with receiver (e.g. `fun T.()`) has DOT followed by `(` directly.
    let mut found_dot = false;

    loop {
        if p.at_end() {
            return false;
        }
        match p.current() {
            SyntaxKind::DOT => {
                // Check if next is IDENT followed by `(`
                if p.nth(1) == SyntaxKind::IDENT && p.nth(2) == SyntaxKind::L_PAREN {
                    return true; // found boundary
                }
                // Anonymous function with receiver, no name: DOT followed by `(`
                if p.nth(1) == SyntaxKind::L_PAREN {
                    return true;
                }
                // Anonymous function with receiver + type params, no name: `fun T.<T>()`
                // DOT followed by `<type args>` then `(`
                if p.nth(1) == SyntaxKind::LT {
                    let mut depth = 1u32;
                    let mut offset = 2usize;
                    loop {
                        match p.nth(offset) {
                            SyntaxKind::LT => depth += 1,
                            SyntaxKind::GT => depth -= 1,
                            SyntaxKind::EOF
                            | SyntaxKind::SEMICOLON
                            | SyntaxKind::L_BRACE
                            | SyntaxKind::R_BRACE => break,
                            _ => {}
                        }
                        if depth == 0 {
                            break;
                        }
                        offset += 1;
                    }
                    // offset points at the `>` that closed the type args.
                    // Check the token AFTER that `>`.
                    if depth == 0 && p.nth(offset + 1) == SyntaxKind::L_PAREN {
                        return true;
                    }
                }
                // Otherwise, might be part of qualified type — continue
                p.bump_any();
                found_dot = true;
            }
            SyntaxKind::IDENT => {
                p.bump_any();
            }
            SyntaxKind::LT => {
                // Skip type arguments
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
                p.bump_any(); // nullable
            }
            SyntaxKind::SAFE_DOT => {
                // `?.` fused token: T?.functionName() — nullable receiver type
                // Check if next is IDENT followed by `(`
                if p.nth(1) == SyntaxKind::IDENT && p.nth(2) == SyntaxKind::L_PAREN {
                    return true; // found boundary (SAFE_DOT acts as ? + DOT)
                }
                // Anonymous function with receiver, no name
                if p.nth(1) == SyntaxKind::L_PAREN {
                    return true;
                }
                p.bump_any();
                found_dot = true;
            }
            SyntaxKind::L_PAREN => {
                if found_dot {
                    return false; // hit `(` without finding boundary
                }
                // Could be function type: (A, B) -> C.ext()
                let mut depth = 1u32;
                p.bump_any();
                while depth > 0 && !p.at_end() {
                    match p.current() {
                        SyntaxKind::L_PAREN => depth += 1,
                        SyntaxKind::R_PAREN => depth -= 1,
                        _ => {}
                    }
                    if depth > 0 {
                        p.bump_any();
                    }
                }
                if p.at(SyntaxKind::R_PAREN) {
                    p.bump_any();
                }
                // After `)`, might be `-> ReturnType`
                if p.at(SyntaxKind::ARROW) {
                    p.bump_any();
                    // Skip return type...simplified
                    if p.at(SyntaxKind::IDENT) {
                        p.bump_any();
                    }
                }
            }
            _ => return false,
        }
    }
}

/// Parse an extension receiver and its separator after locating the name boundary.
///
/// Each `?` wraps the receiver in its own `KT_NULLABLE_TYPE`; every `?` past
/// the first reports `K12012`. Both `T? .name` and `T?.name` put the question
/// mark inside the receiver, so a fused `?.` is split and only the dot belongs
/// to the enclosing declaration.
pub(super) fn parse_extension_receiver(p: &mut Parser) {
    let receiver = p.start();
    if let Some(ty) = parse_receiver_type(p) {
        types::split_safe_dot_nullable(p, ty);
    }
    receiver.complete(p, SyntaxKind::KT_RECEIVER_TYPE);
    p.kt_expect_in(SyntaxKind::DOT, DiagnosticKind::KExpectedDot);
}

/// Report the receiver type missing before a `.` that opens a declaration's
/// name (`fun .f()`) and take the `.`, so the name after it is still read.
pub(crate) fn skip_missing_receiver(p: &mut Parser) {
    if p.at(SyntaxKind::DOT) {
        types::expect_type(p);
        p.bump();
    }
}

fn parse_receiver_type(p: &mut Parser) -> Option<crate::parser::marker::CompletedMarker> {
    // Parenthesized receiver type: `(T & Any).foo()` or `((A) -> B)?.foo()`
    if p.at(SyntaxKind::L_PAREN) {
        return Some(types::parse_paren_type(p));
    }
    // Simple/qualified receiver type — all segments go into a single KT_USER_TYPE.
    if !p.at(SyntaxKind::IDENT) {
        return None;
    }
    let ut = p.start();
    p.bump(); // first IDENT segment
    // Type arguments for first segment
    if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
        types::parse_type_arg_list(p);
    }
    // Qualified segments — consume DOT+IDENT pairs that are NOT the name boundary.
    while p.at(SyntaxKind::DOT) {
        // Stop at function name boundary: DOT IDENT LPAREN
        if p.nth(1) == SyntaxKind::IDENT && p.nth(2) == SyntaxKind::L_PAREN {
            break;
        }
        // Stop at anonymous-function receiver boundary: DOT LPAREN (no name)
        if p.nth(1) == SyntaxKind::L_PAREN {
            break;
        }
        // Stop at receiver boundary before type params: DOT < ... > LPAREN
        // A qualified type segment always starts with IDENT (or L_PAREN for function type),
        // never with `<`. DOT followed by `<` is always a receiver boundary.
        if p.nth(1) == SyntaxKind::LT {
            break;
        }
        // Stop at property name boundary: DOT IDENT not followed by DOT/LT/QUESTION/SAFE_DOT
        // AND not "get" followed by "=" (property getter with body).
        // Example: `val Ns.Foo<T>.name get() = 1` — "name" is the property name because
        // it's followed by "get" which is followed by "=" (getter with body).
        // SAFE_DOT means `?.` — e.g. `C.Companion?.bar` where Companion is still part
        // of the receiver type (the SAFE_DOT is the nullable receiver boundary).
        if p.nth(1) == SyntaxKind::IDENT
            && p.nth(2) != SyntaxKind::DOT
            && p.nth(2) != SyntaxKind::LT
            && p.nth(2) != SyntaxKind::QUESTION
            && p.nth(2) != SyntaxKind::SAFE_DOT
        {
            // Additional check: if IDENT is followed by KT_GETTER and then "(", check what's
            // after the closing paren. If it's "=" or ";", this is a property getter
            // (property name boundary). Otherwise it's a function modifier (continue).
            // e.g. `val Ns.Foo<T>.name get() = 1` — "name" is the property name because
            // "get" is a getter followed by "=".
            // e.g. `A.B<C>.D get()` — "D" is part of the receiver type because
            // "get" is a function modifier followed by ")".
            let is_property_getter =
                if p.nth(2) == SyntaxKind::KT_GETTER && p.nth(3) == SyntaxKind::L_PAREN {
                    // Look at what follows the "()" after "get"
                    p.nth(4) == SyntaxKind::EQ || p.nth(4) == SyntaxKind::SEMICOLON
                } else {
                    false
                };
            if !is_property_getter {
                break;
            }
        }
        p.bump(); // .
        if p.at(SyntaxKind::IDENT) {
            p.bump();
        }
        if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
            types::parse_type_arg_list(p);
        }
    }
    Some(ut.complete(p, SyntaxKind::KT_USER_TYPE))
}

/// Parse function parameter list: `(name: Type, name: Type = default)`
pub(crate) fn parse_fun_param_list(p: &mut Parser) {
    let m = p.start();
    let saved_ctx = p.context_error_code;
    p.with_disabled_newlines(|p| {
        p.context_error_code = Some(DiagnosticKind::KExpectedLParen);
        p.kt_expect(SyntaxKind::L_PAREN);
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInParameterList);
        while !p.at(SyntaxKind::R_PAREN)
            && !p.at_end()
            && !crate::parser::kotlin::statements::at_unclosed_parameter_list_end(p)
        {
            let before = p.current_pos();
            parse_fun_param(p);
            if !p.at(SyntaxKind::R_PAREN) && !p.eat(SyntaxKind::COMMA) && p.current_pos() == before
            {
                p.error_context_diagnostic(DiagnosticKind::KUnexpectedInParameterList);
                p.bump_any();
            }
        }
        p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
        p.kt_expect(SyntaxKind::R_PAREN);
    });
    p.context_error_code = saved_ctx;
    m.complete(p, SyntaxKind::KT_PARAM_LIST);
}

/// Parse a single function parameter: `vararg name: Type = default`
pub(crate) fn parse_fun_param(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    let m = p.start();
    let before = p.current_pos();
    // Optional parameter modifiers
    parse_param_modifiers(p);
    // Optional val/var (valid in primary constructors, error elsewhere but still parse)
    if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
        p.bump();
    }
    // Name
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
    }
    kt_parse_name(p);
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInParameterList);
    // Type
    if p.eat(SyntaxKind::COLON) {
        types::expect_type(p);
    }
    // Default value
    if p.eat(SyntaxKind::EQ) {
        expressions::parse_required_expr(p);
    }
    m.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);
    p.context_error_code = saved_ctx;
}
