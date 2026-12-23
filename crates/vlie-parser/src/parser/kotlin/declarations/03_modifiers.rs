// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Modifiers ===

/// Parse modifier list: annotations + soft keyword modifiers.
/// Modifiers are collected into a KT_MODIFIER_LIST node (if any are present).
pub(crate) fn parse_modifiers_pub(p: &mut Parser) {
    parse_modifiers(p);
}

pub(crate) fn parse_modifiers(p: &mut Parser) {
    let has_modifiers = is_modifier_start(p);
    if !has_modifiers {
        // Interface members may omit a body even when they have no explicit modifiers.
        p.method_body_required = p.implicit_no_body_depth == 0;
        return;
    }

    // Reset: body is required unless we're in an implicit-no-body context (Kotlin interface)
    // or the modifiers include abstract/external/expect.
    p.method_body_required = p.implicit_no_body_depth == 0;
    let m = p.start();
    while is_modifier_start(p) {
        if p.at(SyntaxKind::AT) {
            parse_annotation(p);
        } else if p.at(SyntaxKind::IDENT) {
            // Soft keyword modifier — check for no-body keywords
            let text = p.current_text();
            if text == "abstract" || text == "external" || text == "expect" {
                p.method_body_required = false;
            }
            p.bump();
        } else if p.at(SyntaxKind::KT_FUN_KW) {
            // `fun` as modifier before `interface` (fun interface)
            p.bump();
        } else {
            break;
        }
    }
    m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
}

/// Check if current token starts a modifier.
pub(crate) fn is_modifier_start(p: &Parser) -> bool {
    if p.at(SyntaxKind::AT) {
        return true;
    }
    if p.at(SyntaxKind::IDENT) {
        return is_modifier_keyword(p.current_text());
    }
    // `fun interface Foo` — `fun` is a modifier keyword before `interface`
    if p.at(SyntaxKind::KT_FUN_KW) && p.nth(1) == SyntaxKind::KT_INTERFACE_KW {
        return true;
    }
    false
}

/// Look ahead through modifier tokens to check if a specific keyword appears before `fun`.
pub(crate) fn has_modifier_before_fun(p: &Parser, keyword: &str) -> bool {
    has_modifier_before(p, keyword, SyntaxKind::KT_FUN_KW)
}

/// Look ahead through the modifiers, annotations and `context(...)` clauses that
/// precede a declaration keyword, and report whether `keyword` is one of the modifiers.
///
/// Used before `parse_modifiers` consumes the prefix, so the declaration parser knows a
/// modifier such as `const` when it reaches `val`.
pub(crate) fn has_modifier_in_declaration_prefix(p: &Parser, keyword: &str) -> bool {
    has_modifier_before(p, keyword, SyntaxKind::KT_VAL_KW)
        || has_modifier_before(p, keyword, SyntaxKind::KT_VAR_KW)
}

/// Whether `keyword` appears among the modifiers that precede a `stop` token.
fn has_modifier_before(p: &Parser, keyword: &str, stop: SyntaxKind) -> bool {
    let mut offset = 0;
    loop {
        let kind = p.nth(offset);
        if kind == stop {
            return false;
        }
        if kind == SyntaxKind::IDENT {
            if p.nth_text(offset) == keyword {
                return true;
            }
            if p.nth_text(offset) == "context" && p.nth(offset + 1) == SyntaxKind::L_PAREN {
                offset = skip_balanced(p, offset + 1, SyntaxKind::L_PAREN, SyntaxKind::R_PAREN);
                continue;
            }
            if !is_modifier_keyword(p.nth_text(offset)) {
                return false;
            }
            offset += 1;
        } else if kind == SyntaxKind::AT {
            offset += 1;
            if p.nth(offset) == SyntaxKind::L_BRACKET {
                // `@[A B(1)]` annotation group.
                offset = skip_balanced(p, offset, SyntaxKind::L_BRACKET, SyntaxKind::R_BRACKET);
                continue;
            }
            if p.nth(offset) == SyntaxKind::IDENT && p.nth(offset + 1) == SyntaxKind::COLON {
                offset += 2;
            }
            if p.nth(offset) == SyntaxKind::IDENT {
                offset += 1;
                while p.nth(offset) == SyntaxKind::DOT && p.nth(offset + 1) == SyntaxKind::IDENT {
                    offset += 2;
                }
            }
            if p.nth(offset) == SyntaxKind::L_PAREN {
                offset = skip_balanced(p, offset, SyntaxKind::L_PAREN, SyntaxKind::R_PAREN);
            }
        } else {
            return false;
        }
    }
}

/// Offset just past the delimiter pair that opens at `offset` (or of `EOF`).
fn skip_balanced(p: &Parser, mut offset: usize, open: SyntaxKind, close: SyntaxKind) -> usize {
    debug_assert_eq!(p.nth(offset), open);
    let mut depth = 0u32;
    loop {
        let kind = p.nth(offset);
        if kind == SyntaxKind::EOF {
            return offset;
        }
        offset += 1;
        if kind == open {
            depth += 1;
        } else if kind == close {
            depth -= 1;
            if depth == 0 {
                return offset;
            }
        }
    }
}

/// Look ahead through modifier tokens to check if a specific keyword appears before a class/interface keyword.
pub(crate) fn has_modifier_before_class(p: &Parser, keyword: &str) -> bool {
    let mut offset = 0;
    loop {
        let kind = p.nth(offset);
        if kind == SyntaxKind::KT_CLASS_KW || kind == SyntaxKind::KT_INTERFACE_KW {
            return false;
        }
        if kind == SyntaxKind::IDENT {
            if p.nth_text(offset) == keyword {
                return true;
            }
            if !is_modifier_keyword(p.nth_text(offset)) {
                return false;
            }
            offset += 1;
        } else if kind == SyntaxKind::AT {
            offset += 1; // skip @
            // Skip optional use-site target: `@file:Ann` — target is IDENT before COLON
            if p.nth(offset) == SyntaxKind::IDENT && p.nth(offset + 1) == SyntaxKind::COLON {
                offset += 2; // skip target IDENT and COLON
            }
            // Skip annotation name, which may be a qualified path (`kotlin.experimental.Ann`)
            if p.nth(offset) == SyntaxKind::IDENT {
                offset += 1;
                while p.nth(offset) == SyntaxKind::DOT && p.nth(offset + 1) == SyntaxKind::IDENT {
                    offset += 2;
                }
            }
            // Skip balanced parenthesized args
            if p.nth(offset) == SyntaxKind::L_PAREN {
                offset += 1;
                let mut depth = 1u32;
                while p.nth(offset) != SyntaxKind::EOF && depth > 0 {
                    match p.nth(offset) {
                        SyntaxKind::L_PAREN => depth += 1,
                        SyntaxKind::R_PAREN => depth -= 1,
                        _ => {}
                    }
                    offset += 1;
                }
            }
        } else {
            return false;
        }
    }
}

/// Parse modifiers for function parameters. Handles the ambiguity where soft keywords
/// can also be parameter names (e.g., `fun foo(data: String)`).
/// Uses lookahead: a modifier keyword is consumed only if followed by another modifier/annotation
/// or by `name:` pattern (IDENT COLON), indicating it's a modifier not a param name.
pub(crate) fn parse_param_modifiers_full(p: &mut Parser) {
    let has_mods = p.at(SyntaxKind::AT)
        || (p.at(SyntaxKind::IDENT)
            && is_modifier_keyword(p.current_text())
            && is_param_modifier_context(p));
    if !has_mods {
        return;
    }
    let m = p.start();
    let mut consumed = false;
    loop {
        if p.at(SyntaxKind::AT) {
            parse_annotation(p);
            consumed = true;
        } else if p.at(SyntaxKind::IDENT)
            && is_modifier_keyword(p.current_text())
            && is_param_modifier_context(p)
        {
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

/// Check if the current modifier keyword is actually used as a modifier (not a param name).
/// It's a modifier if:
/// - It's followed by another modifier keyword, OR
/// - It's followed by an annotation (@), OR  
/// - It's followed by val/var, OR
/// - The token two ahead is `:` (meaning next is param name, current is modifier)
pub(crate) fn is_param_modifier_context(p: &Parser) -> bool {
    let next = p.nth(1);
    // If next is another modifier keyword or annotation
    if next == SyntaxKind::AT {
        return true;
    }
    if next == SyntaxKind::KT_VAL_KW || next == SyntaxKind::KT_VAR_KW {
        return true;
    }
    if next == SyntaxKind::IDENT {
        let next_text = p.nth_text(1);
        if is_modifier_keyword(next_text) {
            // Next is also a modifier keyword — check if it's a modifier or param name
            // If two ahead is `:`, the next is a param name and current is modifier
            return p.nth(2) == SyntaxKind::COLON || is_modifier_keyword(p.nth_text(1));
        }
        // Next is a non-modifier IDENT — it's the param name. Current is a modifier.
        return true;
    }
    false
}

/// Is this identifier a Kotlin soft keyword modifier?
pub(crate) fn is_modifier_keyword_pub(text: &str) -> bool {
    is_modifier_keyword(text)
}

pub(crate) fn is_modifier_keyword(text: &str) -> bool {
    matches!(
        text,
        "public"
            | "private"
            | "protected"
            | "internal"
            | "open"
            | "abstract"
            | "final"
            | "override"
            | "lateinit"
            | "tailrec"
            | "inline"
            | "noinline"
            | "crossinline"
            | "reified"
            | "suspend"
            | "external"
            | "actual"
            | "expect"
            | "inner"
            | "const"
            | "vararg"
            | "operator"
            | "infix"
            | "data"
            | "sealed"
            | "value"
            | "annotation"
            | "enum"
            | "companion"
            | "out"
    )
}

/// Parse a single annotation: `@Target(...)` or `@file:JvmName("...")`
pub(crate) fn parse_annotation(p: &mut Parser) {
    let m = p.start();
    let saved_ctx = p.context_error_code;
    p.bump();
    // Optional use-site target: `file:`, `get:`, `set:`, etc.
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
        p.bump(); // target
        p.bump(); // :
    }
    // Bracket annotation list: `@[A B C]` or `@target:[A B C]` — each annotation is a
    // separate KT_ANNOTATION_ENTRY.
    if p.at(SyntaxKind::L_BRACKET) {
        p.bump(); // [
        while p.at(SyntaxKind::IDENT) {
            let em = p.start();
            kt_parse_name_ref(p); // annotation name
            while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                p.bump(); // .
                kt_parse_name_ref(p); // name
            }
            if p.at(SyntaxKind::L_PAREN) {
                expressions::parse_value_arg_list_raw(p);
            }
            em.complete(p, SyntaxKind::KT_ANNOTATION_ENTRY);
        }
        p.context_error_code = Some(DiagnosticKind::KExpectedRBracket);
        p.kt_expect(SyntaxKind::R_BRACKET);
        p.context_error_code = saved_ctx;
        m.complete(p, SyntaxKind::KT_ANNOTATION);
        return;
    }
    // Single annotation: name (possibly qualified, with optional per-segment type args)
    // plus optional value arguments, all wrapped in one KT_ANNOTATION_ENTRY. Each name
    // segment is a KT_NAME_REF node.
    if p.at(SyntaxKind::IDENT) {
        let em = p.start();
        kt_parse_name_ref(p);
        // Optional type arguments on first segment
        if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
            types::parse_type_arg_list(p);
        }
        while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
            p.bump(); // .
            kt_parse_name_ref(p); // name
            // Optional type arguments on this segment
            if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
                types::parse_type_arg_list(p);
            }
        }
        // Optional arguments (inside the entry)
        if p.at(SyntaxKind::L_PAREN) {
            if p.context_error_code.is_none() {
                p.context_error_code = Some(DiagnosticKind::KUnexpectedInAnnotationArgument);
            }
            expressions::parse_value_arg_list_raw(p);
        }
        em.complete(p, SyntaxKind::KT_ANNOTATION_ENTRY);
    } else {
        p.error_diagnostic(DiagnosticKind::KAnnotationWithoutName);
    }
    p.context_error_code = saved_ctx;
    m.complete(p, SyntaxKind::KT_ANNOTATION);
}
