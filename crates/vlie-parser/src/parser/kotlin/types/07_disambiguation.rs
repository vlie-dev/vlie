// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Disambiguation ===

/// Parse an annotation in type position.
/// Unlike declaration annotations, type annotations do NOT consume `()` as arguments
/// when `(` could start a function type (avoiding `@Foo () -> Unit` ambiguity).
pub(crate) fn parse_type_annotation(p: &mut Parser) {
    let m = p.start();
    let saved_ctx = p.context_error_code;
    p.bump();
    // Optional use-site target
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
        p.bump(); // target
        p.bump(); // :
    }
    // Bracket annotation list: `@[A B(args)]`
    if p.at(SyntaxKind::L_BRACKET) {
        p.bump(); // [
        while p.at(SyntaxKind::IDENT) {
            p.bump(); // annotation name (or first segment)
            while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                p.bump();
                p.bump();
            }
            // Arguments: wrap in KT_VALUE_ARG_LIST for consistency with declaration annotations.
            if p.at(SyntaxKind::L_PAREN) {
                crate::parser::kotlin::expressions::parse_value_arg_list_raw(p);
            }
        }
        p.context_error_code = Some(DiagnosticKind::KExpectedRBracket);
        p.kt_expect(SyntaxKind::R_BRACKET);
        p.context_error_code = saved_ctx;
        m.complete(p, SyntaxKind::KT_ANNOTATION);
        return;
    }
    // Annotation name (possibly qualified)
    if p.at(SyntaxKind::IDENT) {
        p.bump();
        while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
            p.bump();
            p.bump();
        }
    }
    // Type arguments
    if p.at(SyntaxKind::LT) {
        parse_type_arg_list(p);
    }
    // Arguments: only consume () if it does NOT look like function type params.
    // Heuristic: @Foo() is annotation args (empty parens can't be meaningful function type),
    // @Foo(expr) is annotation args if content doesn't look like it starts a function type.
    // Key insight: if after `)` we see `->`, it's function type params, not annotation args.
    if p.at(SyntaxKind::L_PAREN) {
        // Check: does this `(...)` followed by `->` form a function type?
        if looks_like_function_type(p) {
            // Don't consume — it's the function type parameters
        } else {
            // Consume as annotation arguments, wrapping in KT_VALUE_ARG_LIST / KT_VALUE_ARG
            // to match the structure produced by declaration annotations.
            crate::parser::kotlin::expressions::parse_value_arg_list_raw(p);
        }
    }
    m.complete(p, SyntaxKind::KT_ANNOTATION);
}

/// Check if the current `(` is followed by `)` and then `?` (nullable paren type).
/// Used to distinguish `@A (T)?` (annotation + nullable paren type) from
/// `@A (T)` (annotation inside a plain non-nullable paren type).
pub(crate) fn paren_is_followed_by_nullable(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    p.bump(); // (
    let mut depth = 1u32;
    let mut tokens = 0u32;
    while depth > 0 && !p.at_end() && tokens < 200 {
        match p.current() {
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN => {
                depth -= 1;
                if depth == 0 {
                    p.bump(); // closing )
                    let result = p.at(SyntaxKind::QUESTION);
                    p.rollback(cp);
                    return result;
                }
            }
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => {
                p.rollback(cp);
                return false;
            }
            _ => {}
        }
        p.bump_any();
        tokens += 1;
    }
    p.rollback(cp);
    false
}

/// Whether the parenthesized type at the current `(` is the receiver of a
/// function type: `(T).(A) -> B` or `(T)?.(A) -> B`.
pub(crate) fn paren_is_function_type_receiver(p: &Parser) -> bool {
    let mut offset = 0;
    let mut depth = 0u32;
    loop {
        match p.nth(offset) {
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            SyntaxKind::EOF | SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => {
                return false;
            }
            _ => {}
        }
        offset += 1;
    }
    offset += 1;
    while p.nth(offset) == SyntaxKind::QUESTION {
        offset += 1;
    }
    matches!(p.nth(offset), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
        && p.nth(offset + 1) == SyntaxKind::L_PAREN
}

/// Check if `(` starts a function type (not parenthesized type).
/// Function type: `(params) ->` (arrow after closing paren) or named params `(x: Type)`.
pub(crate) fn looks_like_function_type(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    p.bump(); // (
    let mut depth = 1u32;
    let mut tokens = 0u32;
    let mut seen_colon = false;
    while depth > 0 && !p.at_end() && tokens < 200 {
        match p.current() {
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN => {
                depth -= 1;
                if depth == 0 {
                    p.bump(); // closing )
                    let result = p.at(SyntaxKind::ARROW) || seen_colon;
                    p.rollback(cp);
                    return result;
                }
            }
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => {
                p.rollback(cp);
                return false;
            }
            _ => {}
        }
        if depth == 1 && p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
            seen_colon = true;
        }
        p.bump_any();
        tokens += 1;
    }
    p.rollback(cp);
    seen_colon
}

/// Check if, after skipping all leading annotations at the current position,
/// the next token is `(` that starts a plain (non-function, non-nullable) paren type.
///
/// Returns true when annotations are followed by `(...)` where:
///   - the `(...)` is NOT a function type (no `->` after the closing `)`)
///   - the `)` is NOT followed by `?` (not a nullable paren type)
///
/// Used by `parse_type_projection` to decide whether to let `parse_type` handle
/// the annotation + paren as a unit (placing annotation inside `KT_PAREN_TYPE`).
pub(crate) fn annotations_followed_by_plain_paren_type(p: &Parser) -> bool {
    let mut i = 0;
    loop {
        match p.nth(i) {
            SyntaxKind::AT => {
                i += 1;
                // Bracket annotation: @[...]
                if p.nth(i) == SyntaxKind::L_BRACKET {
                    i += 1;
                    let mut depth = 1usize;
                    loop {
                        match p.nth(i) {
                            SyntaxKind::L_BRACKET => depth += 1,
                            SyntaxKind::R_BRACKET => {
                                depth -= 1;
                                if depth == 0 {
                                    i += 1;
                                    break;
                                }
                            }
                            SyntaxKind::EOF => return false,
                            _ => {}
                        }
                        i += 1;
                    }
                    continue;
                }
                // Use-site target: `@target:`
                if p.nth(i) == SyntaxKind::IDENT && p.nth(i + 1) == SyntaxKind::COLON {
                    i += 2;
                }
                // Annotation name (possibly qualified: A.B.C)
                while p.nth(i) == SyntaxKind::IDENT {
                    i += 1;
                    if p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
                        i += 2;
                    } else {
                        break;
                    }
                }
                // Annotation argument list: balanced `(...)`
                if p.nth(i) == SyntaxKind::L_PAREN {
                    i += 1;
                    let mut depth = 1usize;
                    loop {
                        match p.nth(i) {
                            SyntaxKind::L_PAREN => depth += 1,
                            SyntaxKind::R_PAREN => {
                                depth -= 1;
                                if depth == 0 {
                                    i += 1;
                                    break;
                                }
                            }
                            SyntaxKind::EOF => return false,
                            _ => {}
                        }
                        i += 1;
                    }
                }
            }
            SyntaxKind::L_PAREN => {
                // Scan to the matching `)` and check what follows.
                let mut j = i + 1;
                let mut depth = 1usize;
                let mut count = 0usize;
                while depth > 0 && count < 200 {
                    match p.nth(j) {
                        SyntaxKind::L_PAREN => depth += 1,
                        SyntaxKind::R_PAREN => {
                            depth -= 1;
                            if depth == 0 {
                                let after = p.nth(j + 1);
                                return after != SyntaxKind::ARROW && after != SyntaxKind::QUESTION;
                            }
                        }
                        SyntaxKind::SEMICOLON
                        | SyntaxKind::L_BRACE
                        | SyntaxKind::R_BRACE
                        | SyntaxKind::EOF => return false,
                        _ => {}
                    }
                    j += 1;
                    count += 1;
                }
                return false;
            }
            _ => return false,
        }
    }
}
