// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Disambiguation Helpers ===

/// Heuristic: does this look like a local type declaration with modifiers?
///
/// Handles: `final class X {}`, `abstract class Y {}`, `static class Z {}`, etc.
/// The bare `class`/`interface`/`enum`/`record` cases are already handled by the match arms.
pub(crate) fn looks_like_local_type_decl(p: &mut Parser) -> bool {
    // Must start with a modifier that can precede a local type declaration;
    // `sealed` and `non-sealed` can't, but a local class written with one
    // parses as one so the syntax analysis reports it (J14029).
    let contextual_modifier = p.at(SyntaxKind::IDENT)
        && (p.current_text() == "sealed"
            || (p.current_text() == "non" && p.nth(1) == SyntaxKind::MINUS));
    if !contextual_modifier
        && !matches!(
            p.current(),
            SyntaxKind::FINAL_KW
                | SyntaxKind::ABSTRACT_KW
                | SyntaxKind::STATIC_KW
                | SyntaxKind::STRICTFP_KW
                | SyntaxKind::AT
        )
    {
        return false;
    }
    // Speculatively skip modifiers to see if we reach a type declaration keyword
    let cp = p.checkpoint();
    loop {
        match p.current() {
            SyntaxKind::FINAL_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::STRICTFP_KW => {
                p.bump();
            }
            SyntaxKind::AT => {
                if p.nth(1) == SyntaxKind::INTERFACE_KW {
                    // @interface — this is a type decl
                    p.rollback(cp);
                    return true;
                }
                // Skip annotation
                p.bump(); // @
                if p.at(SyntaxKind::IDENT) {
                    p.bump(); // annotation name
                    // Skip qualified name
                    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                        p.bump();
                        p.bump();
                    }
                    // Skip optional parens (simplified)
                    if p.at(SyntaxKind::L_PAREN) {
                        let mut depth = 1;
                        p.bump();
                        while !p.at_end() && depth > 0 {
                            match p.current() {
                                SyntaxKind::L_PAREN => {
                                    depth += 1;
                                    p.bump();
                                }
                                SyntaxKind::R_PAREN => {
                                    depth -= 1;
                                    p.bump();
                                }
                                _ => {
                                    p.bump();
                                }
                            }
                        }
                    }
                }
            }
            SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW => {
                p.rollback(cp);
                return true;
            }
            SyntaxKind::IDENT if p.current_text() == "record" => {
                p.rollback(cp);
                return true;
            }
            SyntaxKind::IDENT if p.current_text() == "sealed" || p.current_text() == "non" => {
                // sealed/non-sealed are modifiers
                p.bump();
                if p.at(SyntaxKind::MINUS) {
                    p.bump(); // -
                    if p.at(SyntaxKind::IDENT) {
                        p.bump(); // sealed
                    }
                }
            }
            _ => {
                p.rollback(cp);
                return false;
            }
        }
    }
}

/// Skips `[]` pairs.
fn skip_empty_dimensions(p: &mut Parser) {
    while p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
        p.bump();
        p.bump();
    }
}

/// Heuristic: does the current position look like a local variable declaration?
/// - `Ident<...> Ident` → generic type + name → local var
/// - `Ident[] Ident` → array type + name → local var
pub(crate) fn looks_like_local_var(p: &mut Parser) -> bool {
    if p.at(SyntaxKind::FINAL_KW) {
        return true;
    }
    if p.at(SyntaxKind::AT) {
        return true;
    }
    // `var` keyword (contextual) — only if followed by IDENT (variable name) or `<` (generic: var<T>)
    if p.at(SyntaxKind::IDENT)
        && p.current_text() == "var"
        && (p.nth(1) == SyntaxKind::IDENT || p.nth(1) == SyntaxKind::LT)
    {
        return true;
    }
    // Primitive type keyword — but not if followed by `.` (e.g. `int.class = null`)
    if is_primitive_type_kw(p.current()) && p.nth(1) != SyntaxKind::DOT {
        // `int[].class.getName();` is an expression: array dimensions that
        // end in `.` name a class literal, not a declared type.
        let cp = p.checkpoint();
        p.bump();
        skip_empty_dimensions(p);
        let class_literal = p.at(SyntaxKind::DOT);
        p.rollback(cp);
        return !class_literal;
    }
    // IDENT followed by another IDENT → type name
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::IDENT {
        return true;
    }
    // IDENT followed by `<` (generics) → speculative check
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::LT {
        // Try to skip type args speculatively
        let cp = p.checkpoint();
        p.bump(); // ident
        if skip_type_args(p) {
            // After type args: could be `.InnerType` (qualified), IDENT (name), `[]` (array)
            // Handle qualified inner type: `Outer<T>.Inner`
            while at_type_segment(p) {
                if !skip_type_segment(p) || (p.at(SyntaxKind::LT) && !skip_type_args(p)) {
                    break;
                }
            }
            // Skip array dimensions
            while at_empty_dimension(p) {
                if !skip_empty_dimension(p) {
                    break;
                }
            }
            if p.at(SyntaxKind::IDENT) {
                p.rollback(cp);
                return true;
            }
        }
        p.rollback(cp);
    }
    // IDENT followed by `[]` → array type, unless the dimensions end in `.`:
    // `Integer[].class.toString();` is an expression.
    if p.at(SyntaxKind::IDENT)
        && p.nth(1) == SyntaxKind::L_BRACKET
        && p.nth(2) == SyntaxKind::R_BRACKET
    {
        let cp = p.checkpoint();
        p.bump();
        skip_empty_dimensions(p);
        let class_literal = p.at(SyntaxKind::DOT);
        p.rollback(cp);
        return !class_literal;
    }
    // IDENT followed by `@` (annotated array dims: `Object @A [] name`)
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::AT {
        return true;
    }
    // IDENT `.` IDENT (qualified type) or IDENT `.` `@` (annotated inner type) — check deeper
    if p.at(SyntaxKind::IDENT)
        && p.nth(1) == SyntaxKind::DOT
        && (p.nth(2) == SyntaxKind::IDENT || p.nth(2) == SyntaxKind::AT)
    {
        let cp = p.checkpoint();
        // Skip the qualified name (with possible annotations between segments)
        p.bump(); // first ident
        while at_type_segment(p) {
            if !skip_type_segment(p) {
                break;
            }
        }
        // After qualified name: if next is IDENT, it's type + name
        let result = if p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
            // `java.lang.String[].class.getName();` is a class literal.
            skip_empty_dimensions(p);
            !p.at(SyntaxKind::DOT)
        } else {
            p.at(SyntaxKind::IDENT) || p.at(SyntaxKind::LT) || p.at(SyntaxKind::AT)
        };
        p.rollback(cp);
        return result;
    }
    false
}

/// Whether another segment of a qualified type follows: `.Inner`, or
/// `.@A Inner` with its own annotations (JLS 9.7.4).
fn at_type_segment(p: &Parser) -> bool {
    p.at(SyntaxKind::DOT) && matches!(p.nth(1), SyntaxKind::IDENT | SyntaxKind::AT)
}

/// Skip the segment [`at_type_segment`] found. False when it names nothing.
fn skip_type_segment(p: &mut Parser) -> bool {
    p.bump(); // .
    expressions::skip_annotations_speculative(p) && p.eat(SyntaxKind::IDENT)
}

/// Whether an array dimension with no size follows: `[]`, or `@A []`.
fn at_empty_dimension(p: &mut Parser) -> bool {
    p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET
        || p.at(SyntaxKind::AT)
            && crate::parser::java::declarations::looks_like_annotated_bracket(p)
}

/// Skip the dimension [`at_empty_dimension`] found.
fn skip_empty_dimension(p: &mut Parser) -> bool {
    expressions::skip_annotations_speculative(p)
        && p.eat(SyntaxKind::L_BRACKET)
        && p.eat(SyntaxKind::R_BRACKET)
}

/// Heuristic: is this a for-each loop?
/// Pattern: `for ( [final] Type name : expr )`
pub(crate) fn looks_like_foreach(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    // Skip optional annotations and final
    while p.at(SyntaxKind::AT) || p.at(SyntaxKind::FINAL_KW) {
        if p.at(SyntaxKind::AT) {
            if !expressions::skip_annotation_speculative(p) {
                p.rollback(cp);
                return false;
            }
        } else {
            p.bump(); // final
        }
    }
    // Skip type
    if is_primitive_type_kw(p.current()) || p.at(SyntaxKind::IDENT) {
        p.bump();
        // Skip generics/array dims/dots
        loop {
            let skipped = if at_type_segment(p) {
                skip_type_segment(p)
            } else if p.at(SyntaxKind::LT) {
                skip_type_args(p)
            } else if at_empty_dimension(p) {
                skip_empty_dimension(p)
            } else {
                break;
            };
            if !skipped {
                p.rollback(cp);
                return false;
            }
        }
        // Now at variable name (IDENT) or at COLON if no variable name (case like `for (Object[] : list)`)
        // Check for COLON followed by expression - indicates foreach
        if p.at(SyntaxKind::COLON) && p.nth(1) == SyntaxKind::IDENT {
            p.rollback(cp);
            return true;
        }
        // Normal case: IDENT name followed by COLON
        if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
            p.rollback(cp);
            return true;
        }
        // Array variable case: IDENT name followed by [] then COLON (e.g., `for (Type name[] : expr)`)
        // Use nth to peek forward
        // A dimension may carry type annotations: `name @A []` (JLS 8.3).
        if p.at(SyntaxKind::IDENT) {
            let mut idx = 1;
            loop {
                if p.nth(idx) == SyntaxKind::L_BRACKET && p.nth(idx + 1) == SyntaxKind::R_BRACKET {
                    idx += 2;
                } else if p.nth(idx) == SyntaxKind::AT && p.nth(idx + 1) == SyntaxKind::IDENT {
                    idx += 2;
                    while p.nth(idx) == SyntaxKind::DOT && p.nth(idx + 1) == SyntaxKind::IDENT {
                        idx += 2;
                    }
                } else {
                    break;
                }
            }
            if p.nth(idx) == SyntaxKind::COLON && p.nth(idx + 1) == SyntaxKind::IDENT {
                p.rollback(cp);
                return true;
            }
        }
        // Missing colon: IDENT IDENT pattern (type name variable) with no colon between them
        // Treat as for-each so ExpectedIn (J01012) fires instead of misclassifying as for-init.
        if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::IDENT {
            p.rollback(cp);
            return true;
        }
    }
    p.rollback(cp);
    false
}

pub(crate) fn skip_type_args(p: &mut Parser) -> bool {
    if !p.at(SyntaxKind::LT) {
        return false;
    }
    p.bump();
    let mut depth = 1u32;
    let mut tokens = 0u32;
    while depth > 0 && !p.at_end() && tokens < 200 {
        match p.current() {
            SyntaxKind::LT => depth += 1,
            SyntaxKind::GT => {
                depth -= 1;
                if depth == 0 {
                    p.bump();
                    return true;
                }
            }
            SyntaxKind::GT_GT => {
                if depth <= 2 {
                    p.bump();
                    return true;
                }
                depth -= 2;
            }
            SyntaxKind::GT_GT_GT => {
                if depth <= 3 {
                    p.bump();
                    return true;
                }
                depth -= 3;
            }
            SyntaxKind::AT => {
                types::skip_annotation_in_type_arguments(p);
                tokens += 1;
                continue;
            }
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => return false,
            _ => {}
        }
        p.bump_any();
        tokens += 1;
    }
    false
}

pub(crate) fn is_primitive_type_kw(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BYTE_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::CHAR_KW
            | SyntaxKind::BOOLEAN_KW
    )
}

/// Whether `yield` at the current position starts a `yield` statement rather
/// than an expression statement naming a variable or method `yield`.
pub(crate) fn looks_like_yield_stmt(p: &Parser) -> bool {
    if p.nth(1) == SyntaxKind::SEMICOLON {
        return true;
    }
    if p.nth(1) == SyntaxKind::L_PAREN {
        return parenthesized_yield_value(p);
    }

    // `yield ++x;` yields a pre-increment, while `yield++;` increments a
    // variable named `yield`: only a `;` after the operator decides.
    if matches!(p.nth(1), SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS) {
        return p.nth(2) != SyntaxKind::SEMICOLON;
    }

    !matches!(
        p.nth(1),
        SyntaxKind::DOT
            | SyntaxKind::L_BRACKET
            | SyntaxKind::EQ
            | SyntaxKind::PLUS_EQ
            | SyntaxKind::MINUS_EQ
            | SyntaxKind::STAR_EQ
            | SyntaxKind::SLASH_EQ
            | SyntaxKind::PERCENT_EQ
            | SyntaxKind::AMP_EQ
            | SyntaxKind::PIPE_EQ
            | SyntaxKind::CARET_EQ
            | SyntaxKind::LT_LT_EQ
            | SyntaxKind::GT_GT_EQ
            | SyntaxKind::GT_GT_GT_EQ
    )
}

fn parenthesized_yield_value(p: &Parser) -> bool {
    let mut n = 2;
    let mut depth = 1u32;
    let mut in_type_args = false;
    let mut has_comma = false;
    while depth > 0 {
        match p.nth(n) {
            SyntaxKind::EOF => return true,
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN => depth -= 1,
            SyntaxKind::COMMA if depth == 1 && !in_type_args => has_comma = true,
            SyntaxKind::LT => in_type_args = true,
            SyntaxKind::GT => in_type_args = false,
            _ => {}
        }
        n += 1;
    }
    let empty = n == 3;
    (!has_comma && !empty) || p.nth(n) == SyntaxKind::ARROW
}
