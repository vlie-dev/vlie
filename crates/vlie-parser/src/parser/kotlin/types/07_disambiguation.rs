// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::kotlin::lists::ListEnd;

// === Disambiguation ===

/// Whether the `(` at `offset` starts a function type and not a parenthesized
/// type: an `->` follows its `)`, or it has a named parameter, `(x: Type)`.
pub(crate) fn looks_like_function_type(p: &Parser, offset: usize) -> bool {
    if p.nth(offset) != SyntaxKind::L_PAREN {
        return false;
    }
    match p.group_end(offset) {
        Some(end) => p.nth(end) == SyntaxKind::ARROW || has_named_parameter(p, offset, end),
        None => p.nth(offset + 1) == SyntaxKind::IDENT && p.nth(offset + 2) == SyntaxKind::COLON,
    }
}

/// Whether the list from the `(` at `start` to `end` has a named parameter,
/// `name: Type`, and so no value arguments. A brace is never part of a type:
/// the names in `Base({ x: Int -> x })` are those of a lambda.
pub(crate) fn has_named_parameter(p: &Parser, start: usize, end: usize) -> bool {
    let mut at = start;
    let mut has_name = false;
    while at + 1 < end && p.nth(at) != SyntaxKind::L_BRACE {
        if at == start || p.nth(at) == SyntaxKind::COMMA {
            at = crate::parser::kotlin::declarations::skip_modifiers_while(
                p,
                at + 1,
                crate::parser::kotlin::declarations::is_typed_param_modifier_at,
            );
            has_name |= p.nth(at) == SyntaxKind::IDENT && p.nth(at + 1) == SyntaxKind::COLON;
        } else {
            at = p.group_end(at).unwrap_or(at + 1);
        }
    }
    has_name && at + 1 >= end
}

/// Whether the parenthesized type at `offset` is nullable: `(T)?`.
pub(crate) fn paren_is_followed_by_nullable(p: &Parser, offset: usize) -> bool {
    p.group_end(offset)
        .is_some_and(|end| p.nth(end) == SyntaxKind::QUESTION)
}

/// Whether the parenthesized type at `offset` is the receiver of a function
/// type: `(T).(A) -> B` or `(T)?.(A) -> B`.
pub(crate) fn paren_is_function_type_receiver(p: &Parser, offset: usize) -> bool {
    crate::parser::kotlin::declarations::parenthesized_receiver_end(p, offset).is_some_and(|end| {
        matches!(p.nth(end), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
            && p.nth(end + 1) == SyntaxKind::L_PAREN
    })
}

/// Whether a list of types or type parameters goes on with another element
/// after the one before the current token; see
/// [`declarations::list_goes_on`](crate::parser::kotlin::declarations::list_goes_on).
pub(crate) fn type_list_goes_on(p: &mut Parser, close: SyntaxKind, kind: DiagnosticKind) -> bool {
    crate::parser::kotlin::declarations::list_goes_on(
        p,
        close,
        kind,
        |p| p.at(SyntaxKind::EQ) || crate::parser::kotlin::statements::at_unclosed_bracket_end(p),
        |p| at_type_list_element(p, close),
    )
}

/// Whether an element of a list of types or type parameters starts at the
/// current token. Where a line break ends a statement, a name on the next line
/// is an element only if the list goes on after it.
fn at_type_list_element(p: &Parser, close: SyntaxKind) -> bool {
    let starts = matches!(
        p.current(),
        SyntaxKind::IDENT
            | SyntaxKind::AT
            | SyntaxKind::STAR
            | SyntaxKind::L_PAREN
            | SyntaxKind::KT_IN_KW
    );
    starts
        && (!p.at_newline_boundary()
            || p.nth(1) == close
            || matches!(
                p.nth(1),
                SyntaxKind::COMMA | SyntaxKind::COLON | SyntaxKind::QUESTION
            ))
}

/// Advance a type argument, type parameter or function type parameter list
/// after an entry. A missing closer is reported and a recognizable next
/// entry is retained for recovery.
pub(in crate::parser::kotlin) fn bracketed_type_list_goes_on(
    p: &mut Parser,
    entry_start: usize,
    end: &ListEnd,
) -> bool {
    end.goes_on(
        p,
        entry_start,
        |p| p.at(SyntaxKind::EQ) || crate::parser::kotlin::statements::at_unclosed_bracket_end(p),
        |p| at_type_list_element(p, end.token),
    )
}
