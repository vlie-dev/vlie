// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Speculation ===

/// Speculatively check if `<` starts a type argument list (not comparison).
/// Kotlin doesn't have `>>` token issues (each `>` is separate), but still
/// needs to distinguish `f<T>()` from `a < b`.
pub(crate) fn try_parse_type_arguments(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    if !p.eat(SyntaxKind::LT) {
        return false;
    }

    let mut depth = 1u32;
    let mut paren_depth = 0i32;
    let mut bracket_depth = 0i32;
    let mut tokens = 0u32;
    let mut prev_was_comma = false;
    while depth > 0 && !p.at_end() && tokens < 200 {
        // At depth 1 (not nested), outside explicit parens/brackets, a newline signals a
        // statement terminator in Kotlin — the `<` was comparison. Three exceptions allow
        // newlines inside a genuine type argument list:
        //   1. Initial newline right after `<`  (tokens == 0):  `g<\n  T>(body)`
        //   2. Newline after a comma separator  (prev_was_comma): multi-line arg lists
        //   3. Newline before the closing `>`   (current == GT): trailing whitespace
        if depth == 1
            && paren_depth == 0
            && bracket_depth == 0
            && p.at_newline_boundary()
            && tokens > 0
            && !prev_was_comma
            && p.current() != SyntaxKind::GT
        {
            p.rollback(cp);
            return false;
        }
        match p.current() {
            SyntaxKind::LT => depth += 1,
            SyntaxKind::GT => {
                depth -= 1;
                if depth == 0 {
                    p.bump(); // consume closing >
                    // Check valid continuation: anything that isn't a binary
                    // operator (which would indicate `<` was less-than).
                    let valid = !matches!(
                        p.current(),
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
                    );
                    p.rollback(cp);
                    return valid;
                }
            }
            SyntaxKind::L_PAREN => paren_depth += 1,
            SyntaxKind::R_PAREN => {
                paren_depth -= 1;
                if paren_depth < 0 {
                    // Unmatched `)` — `<` was comparison, not type args
                    p.rollback(cp);
                    return false;
                }
            }
            SyntaxKind::L_BRACKET => bracket_depth += 1,
            SyntaxKind::R_BRACKET => {
                bracket_depth -= 1;
                if bracket_depth < 0 {
                    p.rollback(cp);
                    return false;
                }
            }
            SyntaxKind::SEMICOLON
            | SyntaxKind::L_BRACE
            | SyntaxKind::R_BRACE
            // Declaration starters: can't appear inside type arguments.
            | SyntaxKind::KT_FUN_KW
            | SyntaxKind::KT_VAL_KW
            | SyntaxKind::KT_VAR_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_INTERFACE_KW
            | SyntaxKind::KT_OBJECT_KW
            // Assignment context marker: can't appear in type args.
            | SyntaxKind::EQ => {
                p.rollback(cp);
                return false;
            }
            // Binary operators that can't appear in type arguments at top level → not type args.
            // Only abort when NOT inside annotation argument parens: e.g. `@Ann("a"+"b")` has
            // `+` at paren_depth 1, which is fine — the `+` is inside the annotation's `(...)`.
            SyntaxKind::PIPE_PIPE
            | SyntaxKind::AMP_AMP
            | SyntaxKind::PLUS
            | SyntaxKind::MINUS
            | SyntaxKind::SLASH
            | SyntaxKind::PERCENT
            | SyntaxKind::BANG_EQ
            | SyntaxKind::EQ_EQ
            | SyntaxKind::LT_EQ
            | SyntaxKind::GT_EQ
                if depth == 1 && paren_depth == 0 && bracket_depth == 0 =>
            {
                p.rollback(cp);
                return false;
            }
            // Literals directly inside type argument position (not nested in annotation
            // argument parens) mean `<` is a comparison, not a type argument list.
            // String/bool/numeric literals can appear inside `@Ann(...)` at paren_depth > 0.
            k if k.is_literal() && paren_depth == 0 => {
                p.rollback(cp);
                return false;
            }
            _ => {}
        }
        prev_was_comma = p.current() == SyntaxKind::COMMA;
        p.bump_any();
        tokens += 1;
    }
    p.rollback(cp);
    false
}
