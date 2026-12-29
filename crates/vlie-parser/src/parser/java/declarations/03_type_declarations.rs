// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Type Declarations ===

/// Parse a type declaration (class, interface, enum, record, annotation type).
pub(crate) fn parse_type_declaration(p: &mut Parser) {
    crate::parser::java::driver::run_type_declaration(p);
}

pub(crate) fn only_annotations_remain_pub(p: &mut Parser) -> bool {
    only_annotations_remain(p)
}

/// Whether everything from the current token to the end of input is a run of
/// annotations, `@Name`, `@a.b.Name` or `@Name(...)` with balanced
/// parentheses, and at least one.
fn only_annotations_remain(p: &mut Parser) -> bool {
    let mut idx = 0;
    let mut seen = false;
    loop {
        match p.nth(idx) {
            SyntaxKind::EOF => return seen,
            SyntaxKind::AT if p.nth(idx + 1) == SyntaxKind::IDENT => {
                idx += 2;
                while p.nth(idx) == SyntaxKind::DOT && p.nth(idx + 1) == SyntaxKind::IDENT {
                    idx += 2;
                }
                if p.nth(idx) == SyntaxKind::L_PAREN {
                    let mut depth = 0usize;
                    loop {
                        match p.nth(idx) {
                            SyntaxKind::EOF => return false,
                            SyntaxKind::L_PAREN => depth += 1,
                            SyntaxKind::R_PAREN => {
                                depth -= 1;
                                if depth == 0 {
                                    idx += 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        idx += 1;
                    }
                }
                seen = true;
            }
            _ => return false,
        }
    }
}

/// Whether the remainder of the compilation unit contains at least one
/// top-level method or field declaration outside any explicit class (JLS 7.3),
/// making the whole unit a compact compilation unit.
pub(super) fn unit_has_implicit_class_member(p: &Parser) -> bool {
    let mut idx = 0usize;
    loop {
        match p.nth(idx) {
            SyntaxKind::EOF => return false,
            SyntaxKind::SEMICOLON => {
                idx += 1;
                continue;
            }
            _ => {}
        }
        if looks_like_implicit_class_member_at(p, idx) {
            return true;
        }
        let next = skip_top_level_declaration_at(p, idx);
        // Guarantee forward progress on any malformed input.
        idx = if next > idx { next } else { idx + 1 };
    }
}

/// Skip past one non-implicit top-level declaration starting at `start`.
fn skip_top_level_declaration_at(p: &Parser, start: usize) -> usize {
    let mut i = skip_modifiers_at(p, start).unwrap_or(start);
    let starts_type_or_module = matches!(
        p.nth(i),
        SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW
    ) || (p.nth(i) == SyntaxKind::AT
        && p.nth(i + 1) == SyntaxKind::INTERFACE_KW)
        || (p.nth_is_ident(i, "record")
            && matches!(p.nth(i + 1), SyntaxKind::IDENT | SyntaxKind::LT))
        || module_info::module_keyword_at(p, i);
    if !starts_type_or_module {
        return skip_malformed_top_level_at(p, start);
    }
    // Step past the declaration keyword (`@interface` is two tokens).
    i += if p.nth(i) == SyntaxKind::AT { 2 } else { 1 };
    let mut paren_depth = 0usize;
    loop {
        match p.nth(i) {
            SyntaxKind::EOF => return i,
            SyntaxKind::L_PAREN => {
                paren_depth += 1;
                i += 1;
            }
            SyntaxKind::R_PAREN => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            SyntaxKind::L_BRACE if paren_depth == 0 => return skip_balanced_braces(p, i),
            SyntaxKind::SEMICOLON if paren_depth == 0 => return i + 1,
            SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW
                if paren_depth == 0 =>
            {
                return i;
            }
            _ => i += 1,
        }
    }
}

/// Skip an orphan statement keyword or malformed token sequence at top level.
fn skip_malformed_top_level_at(p: &Parser, start: usize) -> usize {
    let mut i = start;
    if matches!(
        p.nth(i),
        SyntaxKind::CATCH_KW | SyntaxKind::FINALLY_KW | SyntaxKind::ELSE_KW
    ) {
        i += 1;
        if p.nth(i) == SyntaxKind::L_PAREN {
            i = skip_balanced_parens(p, i).unwrap_or(i + 1);
        }
        if p.nth(i) == SyntaxKind::L_BRACE {
            i = skip_balanced_braces(p, i);
        }
        return i;
    }
    match p.nth(i) {
        SyntaxKind::L_BRACE => skip_balanced_braces(p, i),
        SyntaxKind::L_PAREN => skip_balanced_parens(p, i).unwrap_or(i + 1),
        SyntaxKind::EOF => i,
        _ => i + 1,
    }
}

/// Token index immediately after a balanced `{ ... }` block starting at `start`.
fn skip_balanced_braces(p: &Parser, start: usize) -> usize {
    let mut i = start;
    let mut depth = 0usize;
    loop {
        match p.nth(i) {
            SyntaxKind::EOF => return i,
            SyntaxKind::L_BRACE => depth += 1,
            SyntaxKind::R_BRACE => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Token index immediately after a balanced `( ... )` group starting at `start`,
/// or `None` on EOF before closing.
fn skip_balanced_parens(p: &Parser, start: usize) -> Option<usize> {
    let mut i = start;
    let mut depth = 0usize;
    loop {
        match p.nth(i) {
            SyntaxKind::EOF => return None,
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Token index after a qualified annotation name, starting at its `@`.
pub(crate) fn annotation_name_end(p: &Parser, start: usize) -> Option<usize> {
    if p.nth(start) != SyntaxKind::AT || p.nth(start + 1) != SyntaxKind::IDENT {
        return None;
    }
    let mut i = start + 2;
    while p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
        i += 2;
    }
    Some(i)
}

/// Token index immediately after an annotation `@Name(.Name)*[(...)]` at `start`,
/// or `None` if malformed.
fn skip_annotation_at(p: &Parser, start: usize) -> Option<usize> {
    let mut i = annotation_name_end(p, start)?;
    if p.nth(i) == SyntaxKind::L_PAREN {
        i = skip_balanced_parens(p, i)?;
    }
    Some(i)
}

/// Token index after leading modifiers (annotations, keyword modifiers, and
/// contextual `sealed` / `non-sealed`) starting at `start`, or `None` on a
/// malformed annotation.
pub(crate) fn skip_modifiers_at(p: &Parser, start: usize) -> Option<usize> {
    let mut idx = start;
    loop {
        let tok = p.nth(idx);
        if tok == SyntaxKind::AT && p.nth(idx + 1) != SyntaxKind::INTERFACE_KW {
            idx = skip_annotation_at(p, idx)?;
            continue;
        }
        if is_modifier_keyword(tok) {
            idx += 1;
            continue;
        }
        if tok == SyntaxKind::IDENT {
            let text = p.nth_text(idx);
            if text == "non"
                && p.nth(idx + 1) == SyntaxKind::MINUS
                && p.nth_is_ident(idx + 2, "sealed")
            {
                idx += 3;
                continue;
            }
            if text == "sealed"
                && !matches!(
                    p.nth(idx + 1),
                    SyntaxKind::L_PAREN
                        | SyntaxKind::SEMICOLON
                        | SyntaxKind::EQ
                        | SyntaxKind::COMMA
                        | SyntaxKind::L_BRACKET
                        | SyntaxKind::DOT
                        | SyntaxKind::EOF
                )
            {
                idx += 1;
                continue;
            }
        }
        break;
    }
    Some(idx)
}

/// Whether the tokens starting at `start` look like a top-level method or field
/// of a compact compilation unit (JLS 7.3). Peeks past annotations, keyword
/// modifiers, contextual `sealed`/`non-sealed`, and optional method type
/// parameters to match `<type> <name> ( | = | ; | , | [`.
fn looks_like_implicit_class_member_at(p: &Parser, start: usize) -> bool {
    let Some(mut idx) = skip_modifiers_at(p, start) else {
        return false;
    };

    // A generic method opens with its type parameters, `<T> T first(...)`,
    // optionally followed by annotations before the return type.
    if p.nth(idx) == SyntaxKind::LT {
        match skip_angle_brackets(p, idx) {
            Some(after) => idx = after,
            None => return false,
        }
        while p.nth(idx) == SyntaxKind::AT && p.nth(idx + 1) != SyntaxKind::INTERFACE_KW {
            match skip_annotation_at(p, idx) {
                Some(after) => idx = after,
                None => return false,
            }
        }
    }

    let curr = p.nth(idx);
    if !is_type_token(curr) {
        return false;
    }

    // Exclude declaration keywords lexed as IDENT (class, interface, enum, record, module, open).
    if curr == SyntaxKind::IDENT {
        let text = p.nth_text(idx);
        if matches!(
            text,
            "class" | "interface" | "enum" | "record" | "module" | "open"
        ) {
            return false;
        }
    }

    // Skip the rest of the type: qualifier segments (with optional type
    // arguments and type-use annotations), type arguments, and array
    // dimensions, so `Map.Entry<K, V> e` and `int[] a` are seen whole.
    let mut i = idx + 1;
    loop {
        if p.nth(i) == SyntaxKind::LT {
            match skip_angle_brackets(p, i) {
                Some(after) => i = after,
                None => return false,
            }
        }
        if p.nth(i) == SyntaxKind::DOT {
            i += 1;
            while p.nth(i) == SyntaxKind::AT && p.nth(i + 1) == SyntaxKind::IDENT {
                match skip_annotation_at(p, i) {
                    Some(after) => i = after,
                    None => return false,
                }
            }
            if p.nth(i) == SyntaxKind::IDENT {
                i += 1;
                continue;
            }
            return false;
        }
        break;
    }
    loop {
        let mut j = i;
        while p.nth(j) == SyntaxKind::AT && p.nth(j + 1) == SyntaxKind::IDENT {
            match skip_annotation_at(p, j) {
                Some(after) => j = after,
                None => return false,
            }
        }
        if p.nth(j) == SyntaxKind::L_BRACKET && p.nth(j + 1) == SyntaxKind::R_BRACKET {
            i = j + 2;
        } else {
            break;
        }
    }

    // Then the member's name, and what follows a name decides the member:
    // a parameter list for a method, JLS 7.3's fields for anything else.
    if p.nth(i) != SyntaxKind::IDENT {
        return false;
    }
    matches!(
        p.nth(i + 1),
        SyntaxKind::L_PAREN
            | SyntaxKind::EQ
            | SyntaxKind::SEMICOLON
            | SyntaxKind::COMMA
            | SyntaxKind::L_BRACKET
    )
}

/// The token index after the balanced `<...>` that opens at `start`, or
/// `None` when a `;`, a brace or the end comes first.
fn skip_angle_brackets(p: &Parser, start: usize) -> Option<usize> {
    let mut i = start;
    let mut depth = 0usize;
    loop {
        match p.nth(i) {
            SyntaxKind::LT => depth += 1,
            SyntaxKind::GT => depth = depth.saturating_sub(1),
            SyntaxKind::GT_GT => depth = depth.saturating_sub(2),
            SyntaxKind::GT_GT_GT => depth = depth.saturating_sub(3),
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE | SyntaxKind::EOF => {
                return None;
            }
            _ => {}
        }
        i += 1;
        if depth == 0 {
            return Some(i);
        }
    }
}

/// Whether a token is a reserved Java modifier keyword.
pub(crate) fn is_modifier_keyword(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PUBLIC_KW
            | SyntaxKind::PRIVATE_KW
            | SyntaxKind::PROTECTED_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::NATIVE_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::TRANSIENT_KW
            | SyntaxKind::VOLATILE_KW
            | SyntaxKind::STRICTFP_KW
            | SyntaxKind::DEFAULT_KW
    )
}

/// Check if a SyntaxKind could be the start of a type (keyword or identifier)
fn is_type_token(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::VOID_KW
            | SyntaxKind::BOOLEAN_KW
            | SyntaxKind::BYTE_KW
            | SyntaxKind::CHAR_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::IDENT // type name like String, MyClass
    )
}
