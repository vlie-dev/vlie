// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Speculation ===

/// How many tokens a type argument list can have, outside the parentheses in
/// it, before its `<` is read as a comparison. It bounds what a chain of
/// comparisons, `a < b < c ...`, reads again for each `<`.
const MAX_TYPE_ARGUMENT_TOKENS: usize = 512;

/// Whether the `<` at the current token opens a type argument list, as in
/// `f<T>()`, and is no comparison, as in `a < b`: a list of types and its `>`
/// follow, and no operator that would take the `>` for one.
pub(crate) fn try_parse_type_arguments(p: &Parser) -> bool {
    p.at(SyntaxKind::LT) && type_arguments_at(p, 0)
}

/// Like [`try_parse_type_arguments`], for the `<` at the lookahead `offset`.
pub(crate) fn type_arguments_at(p: &Parser, offset: usize) -> bool {
    let mut depth = 1u32;
    let mut at = offset + 1;
    for _ in 0..MAX_TYPE_ARGUMENT_TOKENS {
        if depth == 1 && at > offset + 1 && p.has_newline_before_nth(at) && !type_goes_on_at(p, at)
        {
            return false;
        }
        match p.nth(at) {
            SyntaxKind::LT => depth += 1,
            SyntaxKind::GT => {
                depth -= 1;
                if depth == 0 {
                    return !is_operator_after_comparison(p.nth(at + 1));
                }
            }
            // Function types, and the arguments of annotations.
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => {
                let Some(end) = p.group_end(at) else {
                    return false;
                };
                at = end;
                continue;
            }
            SyntaxKind::IDENT
            | SyntaxKind::KT_IN_KW
            | SyntaxKind::STAR
            | SyntaxKind::COMMA
            | SyntaxKind::DOT
            | SyntaxKind::SAFE_DOT
            | SyntaxKind::QUESTION
            | SyntaxKind::ARROW
            | SyntaxKind::AMP
            | SyntaxKind::COLON
            | SyntaxKind::AT => {}
            _ => return false,
        }
        at += 1;
    }
    false
}

/// Whether a type goes on over the line break before `at`: the token on one
/// side of it needs one on the other, or ends the list.
fn type_goes_on_at(p: &Parser, at: usize) -> bool {
    let joins = |kind| {
        matches!(
            kind,
            SyntaxKind::COMMA
                | SyntaxKind::DOT
                | SyntaxKind::SAFE_DOT
                | SyntaxKind::QUESTION
                | SyntaxKind::ARROW
                | SyntaxKind::AMP
                | SyntaxKind::COLON
        )
    };
    joins(p.nth(at)) || joins(p.nth(at - 1)) || p.nth(at) == SyntaxKind::GT
}

/// Whether `kind`, after a `>`, shows that the `>` was a comparison's.
fn is_operator_after_comparison(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PLUS
            | SyntaxKind::MINUS
            | SyntaxKind::STAR
            | SyntaxKind::SLASH
            | SyntaxKind::PERCENT
            | SyntaxKind::PIPE_PIPE
            | SyntaxKind::AMP_AMP
            | SyntaxKind::BANG_EQ
            | SyntaxKind::EQ_EQ
            | SyntaxKind::LT_EQ
            | SyntaxKind::GT_EQ
            | SyntaxKind::LT
    )
}
