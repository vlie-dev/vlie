// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Speculatively check if `<` starts type arguments (vs a comparison operator).
///
/// Returns `true` if the tokens after `<` look like valid type arguments.
/// Does NOT consume any tokens — uses checkpoint + rollback.
///
/// Handles `>>` and `>>>` which can close multiple levels of nested generics.
/// When depth would go negative from these tokens, it means the extra `>`s
/// belong to an outer type argument list — this is still valid.
pub(crate) fn try_type_arguments(p: &mut Parser) -> bool {
    debug_assert!(p.at(SyntaxKind::LT));
    let cp = p.checkpoint();
    p.bump(); // '<'

    let mut depth = 1u32;
    while depth > 0 && !p.at_end() {
        match p.current() {
            SyntaxKind::LT => {
                depth += 1;
                p.bump_any();
            }
            SyntaxKind::GT => {
                depth -= 1;
                if depth == 0 {
                    // Matched all angle brackets — this is valid type args.
                    p.rollback(cp);
                    return true;
                }
                p.bump_any();
            }
            SyntaxKind::GT_GT => {
                // '>>' closes 2 levels. If depth < 2, remaining '>'s are for outer.
                if depth <= 2 {
                    // Don't bump — GT_GT will be split by the real parser later.
                    // We know this is valid type args.
                    p.rollback(cp);
                    return true;
                }
                depth -= 2;
                p.bump_any();
            }
            SyntaxKind::GT_GT_GT => {
                // '>>>' closes 3 levels.
                if depth <= 3 {
                    p.rollback(cp);
                    return true;
                }
                depth -= 3;
                p.bump_any();
            }
            SyntaxKind::AT => skip_annotation_in_type_arguments(p),
            // Tokens that can't appear in type arguments — bail
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => {
                p.rollback(cp);
                return false;
            }
            // A name right after a type argument's name, as in
            // `List<Integer x`, follows no operand of a comparison, so the
            // `<` opens type arguments whose `>` is missing; parsing them
            // reports it there, as javac does.
            SyntaxKind::IDENT if p.nth(1) == SyntaxKind::IDENT => {
                p.rollback(cp);
                return true;
            }
            _ => {
                p.bump_any();
            }
        }
    }

    if depth != 0 {
        p.rollback(cp);
        return false;
    }

    // Closed by a single GT — check valid continuation
    let valid = matches!(
        p.current(),
        SyntaxKind::DOT
            | SyntaxKind::IDENT
            | SyntaxKind::L_PAREN
            | SyntaxKind::R_PAREN
            | SyntaxKind::COMMA
            | SyntaxKind::LT
            | SyntaxKind::GT
            | SyntaxKind::GT_GT
            | SyntaxKind::GT_GT_GT
            | SyntaxKind::SEMICOLON
            | SyntaxKind::L_BRACKET
            | SyntaxKind::L_BRACE
            | SyntaxKind::SUPER_KW
            | SyntaxKind::THIS_KW
            | SyntaxKind::NEW_KW
            | SyntaxKind::COLON_COLON
            | SyntaxKind::EOF
    );

    p.rollback(cp);
    valid
}

/// Skip the annotation at the current `@`, its name and its balanced
/// argument list, whose element values may hold `{...}` and `;`-free
/// tokens no type argument has, as `List<@A(xs = {1}) T>` does.
pub(crate) fn skip_annotation_in_type_arguments(p: &mut Parser) {
    p.bump_any(); // @
    if p.at(SyntaxKind::IDENT) {
        p.bump_any();
    }
    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
        p.bump_any();
        p.bump_any();
    }
    if p.at(SyntaxKind::L_PAREN) {
        let mut parens = 0u32;
        while !p.at_end() {
            match p.current() {
                SyntaxKind::L_PAREN => parens += 1,
                SyntaxKind::R_PAREN => {
                    parens -= 1;
                    if parens == 0 {
                        p.bump_any();
                        return;
                    }
                }
                _ => {}
            }
            p.bump_any();
        }
    }
}

/// Like `try_type_arguments`, but additionally checks that the token after the
/// closing angle bracket is `expected`.
/// Returns true only if `<...>` looks like type args AND is followed by `expected`.
pub(crate) fn try_type_arguments_followed_by(p: &mut Parser, expected: SyntaxKind) -> bool {
    debug_assert!(p.at(SyntaxKind::LT));
    let cp = p.checkpoint();
    p.bump(); // '<'

    let mut depth = 1u32;
    let mut matched = false;
    while depth > 0 && !p.at_end() {
        match p.current() {
            SyntaxKind::LT => {
                depth += 1;
                p.bump_any();
            }
            SyntaxKind::GT | SyntaxKind::GT_GT | SyntaxKind::GT_GT_GT => {
                let width = match p.current() {
                    SyntaxKind::GT => 1,
                    SyntaxKind::GT_GT => 2,
                    SyntaxKind::GT_GT_GT => 3,
                    _ => unreachable!(),
                };
                if depth > width {
                    depth -= width;
                    p.bump_any();
                } else if depth == width {
                    // Exact close: the real parser splits `>>`/`>>>` into `>` tokens,
                    // leaving `p.nth(1)` as the next token after the type-argument list.
                    matched = p.nth(1) == expected;
                    break;
                } else {
                    // Leftover `>` tokens remain for an outer generic list, so the next
                    // logical token is `>`, never `::` or `[`.
                    matched = expected == SyntaxKind::GT;
                    break;
                }
            }
            SyntaxKind::AT => skip_annotation_in_type_arguments(p),
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => {
                break;
            }
            _ => {
                p.bump_any();
            }
        }
    }

    p.rollback(cp);
    matched
}
