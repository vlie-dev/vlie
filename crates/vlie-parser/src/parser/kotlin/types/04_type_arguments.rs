// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Type Arguments ===

/// Parse a type argument list: `<in T, out U, *>`
pub(crate) fn parse_type_arg_list(p: &mut Parser) -> CompletedMarker {
    driver::run_parse_type_arg_list(p)
}

/// Skip stuck tokens in a type argument list up to the next `,` or `>`, or
/// to the declaration that shows the `>` is missing.
pub(super) fn skip_to_type_arg_recovery(p: &mut Parser) {
    p.skip_unexpected(DiagnosticKind::KUnexpectedInTypeArgumentList, |p| {
        matches!(
            p.current(),
            SyntaxKind::GT
                | SyntaxKind::COMMA
                | SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::SEMICOLON
        ) || crate::parser::kotlin::statements::declaration_on_new_line(p).is_some()
    });
}

/// Parse a single type projection: `in T`, `out T`, `*`, or plain `T`
/// Returns true if, scanning past any `@Ann` prefixes in the current position,
/// we find a variance keyword (`in` or `out`). Used to decide whether to
/// wrap annotations + variance in `KT_MODIFIER_LIST` for type projections.
/// Simplified: does not scan past annotation argument lists.
/// Returns true if the annotations starting at the current position are immediately followed
/// by a function type (`(` or `suspend`). Used in TYPE_PROJECTION to decide whether to wrap
/// annotation-only projections in KT_MODIFIER_LIST.
pub(crate) fn annotations_followed_by_function_type(p: &Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false;
    }
    let mut i = 0;
    // Skip all leading annotations
    loop {
        match p.nth(i) {
            SyntaxKind::AT => {
                i += 1;
                // Bracket annotation: @[...]
                if p.nth(i) == SyntaxKind::L_BRACKET {
                    i += 1;
                    let mut depth = 1usize;
                    while depth > 0 && !matches!(p.nth(i), SyntaxKind::EOF) {
                        match p.nth(i) {
                            SyntaxKind::L_BRACKET => depth += 1,
                            SyntaxKind::R_BRACKET => depth -= 1,
                            _ => {}
                        }
                        i += 1;
                    }
                    continue;
                }
                // Skip use-site target: `@target:`
                if p.nth(i) == SyntaxKind::IDENT && p.nth(i + 1) == SyntaxKind::COLON {
                    i += 2;
                }
                // Skip annotation name (possibly qualified: A.B.C)
                while p.nth(i) == SyntaxKind::IDENT {
                    i += 1;
                    if p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
                        i += 2;
                    } else {
                        break;
                    }
                }
                // Skip annotation args: balanced parentheses
                if p.nth(i) == SyntaxKind::L_PAREN {
                    i += 1;
                    let mut depth = 1usize;
                    while depth > 0 && !matches!(p.nth(i), SyntaxKind::EOF) {
                        match p.nth(i) {
                            SyntaxKind::L_PAREN => depth += 1,
                            SyntaxKind::R_PAREN => depth -= 1,
                            _ => {}
                        }
                        i += 1;
                    }
                }
            }
            // After all annotations: check for function type start
            SyntaxKind::L_PAREN => return true,
            SyntaxKind::IDENT => return p.nth_text(i) == "suspend",
            _ => return false,
        }
    }
}

/// Whether the current token is the `out` modifier of a type projection.
/// Before a `>`, a `,` or a `:` it is the name of a type.
pub(crate) fn at_out_modifier(p: &Parser) -> bool {
    p.at(SyntaxKind::IDENT)
        && p.current_text() == "out"
        && !matches!(
            p.nth(1),
            SyntaxKind::GT | SyntaxKind::COMMA | SyntaxKind::COLON
        )
}

pub(crate) fn variance_follows(p: &Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false;
    }
    let mut i = 0;
    loop {
        match p.nth(i) {
            SyntaxKind::AT => {
                i += 1;
                // Skip annotation name (IDENT)
                if p.nth(i) == SyntaxKind::IDENT {
                    i += 1;
                }
                // If annotation has args, we can't scan past them — bail out
                if p.nth(i) == SyntaxKind::L_PAREN {
                    return false;
                }
            }
            SyntaxKind::KT_IN_KW => return true,
            SyntaxKind::IDENT => return p.nth_text(i) == "out",
            _ => return false,
        }
    }
}
