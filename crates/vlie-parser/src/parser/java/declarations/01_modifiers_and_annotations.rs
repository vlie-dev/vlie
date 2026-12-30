// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Modifiers and Annotations ===

/// Parse a modifier list (annotations + keywords). Always emits `MODIFIER_LIST`.
pub(crate) fn parse_modifiers(p: &mut Parser) -> CompletedMarker {
    crate::parser::java::driver::run_modifiers(p)
}

/// Read one modifier or annotation without wrapping it in a modifier list.
pub(super) fn parse_modifier(p: &mut Parser) -> Option<SyntaxKind> {
    use crate::parser::java::lookahead::{self, Scope};

    let kind = p.current();
    if kind == SyntaxKind::AT && p.nth(1) != SyntaxKind::INTERFACE_KW {
        parse_annotation(p);
        return Some(kind);
    }
    let tokens = if lookahead::is_modifier_keyword(kind) {
        1
    } else {
        lookahead::contextual_modifier_at(p, 0, Scope::Member)?
    };
    for _ in 0..tokens {
        p.bump();
    }
    Some(kind)
}

/// Parse a single annotation: `@Name` or `@Name(value)` or `@Name(key = val, ...)`.
pub(crate) fn parse_annotation(p: &mut Parser) {
    crate::parser::java::driver::run_annotation(p);
}
