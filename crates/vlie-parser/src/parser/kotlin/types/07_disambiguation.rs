// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Disambiguation ===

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
