// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Patterns and constants in a `case` label, and what a `_` is.

use vlie_syntax_kind::SyntaxKind;

use super::{TypeArgs, annotations_end, is_name_like, is_primitive_or_void, type_end};
use vlie_syntax::parser::core::Parser;

/// Whether the `case` label at the cursor is a pattern rather than a constant
/// expression, as javac's `JavacParser.analyzePattern` decides it: `R(int x)`
/// and `T t` declare a variable, `R(x)`, `(A)` and `a.b` don't.
pub(crate) fn pattern_label_ahead(p: &Parser) -> bool {
    let mut type_depth = 0i32;
    let mut paren_depth = 0i32;
    // A variable declared inside parentheses, which a pattern's own `->`, `:`
    // or `when` after them confirms.
    let mut declares = false;
    let mut at = 0;
    loop {
        let kind = p.nth(at);
        let next = p.nth(at + 1);
        match kind {
            kind if is_name_like(kind) || is_primitive_or_void(kind) => {
                if type_depth == 0 {
                    if is_name_like(next) && !(paren_depth == 0 && guard_at(p, at + 1)) {
                        if paren_depth == 0 {
                            return true;
                        }
                        declares = true;
                    } else if p.nth_is_ident(at, "_")
                        && matches!(next, SyntaxKind::R_PAREN | SyntaxKind::COMMA)
                    {
                        return true;
                    } else if paren_depth == 0
                        && matches!(next, SyntaxKind::ARROW | SyntaxKind::COMMA)
                    {
                        return false;
                    }
                }
            }
            SyntaxKind::DOT
            | SyntaxKind::QUESTION
            | SyntaxKind::EXTENDS_KW
            | SyntaxKind::SUPER_KW
            | SyntaxKind::COMMA => {}
            SyntaxKind::LT => type_depth += 1,
            SyntaxKind::GT | SyntaxKind::GT_GT | SyntaxKind::GT_GT_GT => {
                type_depth -= match kind {
                    SyntaxKind::GT => 1,
                    SyntaxKind::GT_GT => 2,
                    _ => 3,
                };
                if type_depth < 0 {
                    return false;
                }
                if type_depth == 0 && next != SyntaxKind::DOT {
                    if is_name_like(next) || next == SyntaxKind::L_PAREN {
                        return true;
                    }
                    if !matches!(next, SyntaxKind::L_BRACKET | SyntaxKind::AT) {
                        return false;
                    }
                }
            }
            SyntaxKind::AT => {
                at = annotations_end(p, at)
                    .filter(|&end| end > at)
                    .unwrap_or(at + 1);
                continue;
            }
            SyntaxKind::L_BRACKET => {
                if next != SyntaxKind::R_BRACKET {
                    return declares;
                }
                if is_name_like(p.nth(at + 2)) {
                    return true;
                }
                at += 1;
            }
            SyntaxKind::L_PAREN => {
                if next == SyntaxKind::R_PAREN {
                    return paren_depth == 0 || p.nth(at + 2) != SyntaxKind::ARROW;
                }
                // `R(@A` can only begin a record pattern, as no argument of a
                // call starts with an annotation. javac reports the component
                // that lacks its type at the same place either way.
                if next == SyntaxKind::AT && at > 0 && is_name_like(p.nth(at - 1)) {
                    return true;
                }
                paren_depth += 1;
            }
            SyntaxKind::R_PAREN => {
                paren_depth -= 1;
                if paren_depth == 0 && type_depth == 0 && p.nth_is_ident(at + 1, "when") {
                    return true;
                }
            }
            SyntaxKind::ARROW => return paren_depth <= 0 && declares,
            SyntaxKind::FINAL_KW if paren_depth > 0 => return true,
            _ => return declares,
        }
        at += 1;
    }
}

/// Whether the word at `at`, after a name, is the `when` of a guard. Before
/// what ends a label, or another `when`, it's the variable of a pattern, as in
/// `case A when ->`.
fn guard_at(p: &Parser, at: usize) -> bool {
    p.nth_is_ident(at, "when")
        && !p.nth_is_ident(at + 1, "when")
        && !matches!(
            p.nth(at + 1),
            SyntaxKind::ARROW | SyntaxKind::COLON | SyntaxKind::COMMA
        )
}

/// Whether annotations and then a type that declares nothing are ahead, as in
/// `o instanceof @A String`. They annotate the type rather than a variable, so
/// they stay inside the type node.
pub(crate) fn annotated_bare_type_ahead(p: &Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false;
    }
    let alone = |at: usize| !matches!(p.nth(at), SyntaxKind::L_PAREN | SyntaxKind::IDENT);
    let unnamed = annotations_end(p, 0)
        .is_some_and(|end| p.nth_is_ident(end, "_") && !continues_type_name_at(p, end));
    !unnamed && type_end(p, 0, TypeArgs::Tolerant).is_some_and(alone)
}

/// Whether the `_` at the cursor goes on as a type's name, as in `_ x` or
/// `_.T y`, rather than standing alone as an unnamed pattern.
pub(crate) fn continues_type_name(p: &Parser) -> bool {
    continues_type_name_at(p, 0)
}

/// [`continues_type_name`] for the `_` at `at`.
fn continues_type_name_at(p: &Parser, at: usize) -> bool {
    match p.nth(at + 1) {
        SyntaxKind::IDENT => !p.nth_is_ident(at + 1, "when"),
        SyntaxKind::L_PAREN
        | SyntaxKind::DOT
        | SyntaxKind::LT
        | SyntaxKind::L_BRACKET
        | SyntaxKind::AT => true,
        _ => false,
    }
}
