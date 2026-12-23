// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Probe for type arguments where the surrounding grammar already admits them.
///
/// Extra closing angles belong to enclosing lists. An adjacent identifier also
/// admits recovery for a missing closer, as in `List<Integer value`. The caller
/// parses and diagnoses the continuation. This probe consumes no tokens.
pub(crate) fn try_type_arguments(p: &mut Parser) -> bool {
    let checkpoint = p.checkpoint();
    let matched = scan_type_arguments(p, TypeArgumentContext::TypeOrInvocation);
    p.rollback(checkpoint);
    matched
}

/// Probe for a parameterized type operand (JLS 15.13) after a name followed by
/// `<` at `offset`. The name and its type arguments remain unconsumed.
pub(crate) fn parameterized_type_operand_at(p: &mut Parser, offset: usize) -> bool {
    let checkpoint = p.checkpoint();
    for _ in 0..offset {
        p.bump_any();
    }
    let matched = scan_type_arguments(p, TypeArgumentContext::ExpressionName);
    p.rollback(checkpoint);
    matched
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum TypeArgumentContext {
    TypeOrInvocation,
    ExpressionName,
}

fn scan_type_arguments(p: &mut Parser, context: TypeArgumentContext) -> bool {
    debug_assert!(p.at(SyntaxKind::LT));
    p.bump_any();

    let mut depth = 1u32;
    while !p.at_end() {
        let kind = p.current();
        let width = match kind {
            SyntaxKind::GT => 1,
            SyntaxKind::GT_GT => 2,
            SyntaxKind::GT_GT_GT => 3,
            SyntaxKind::LT => {
                depth += 1;
                p.bump_any();
                continue;
            }
            SyntaxKind::AT => {
                skip_annotation_in_type_arguments(p);
                continue;
            }
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => return false,
            SyntaxKind::IDENT
                if context == TypeArgumentContext::TypeOrInvocation
                    && p.nth(1) == SyntaxKind::IDENT =>
            {
                return true;
            }
            _ => {
                if context == TypeArgumentContext::ExpressionName && !is_type_argument_token(kind) {
                    return false;
                }
                p.bump_any();
                continue;
            }
        };
        if width >= depth {
            if context == TypeArgumentContext::TypeOrInvocation {
                return true;
            }
            // Extra angles keep a shift possible. With an exact close, check
            // the first token after the whole closer, including a fused one.
            return width == depth
                && matches!(
                    p.nth(1),
                    SyntaxKind::DOT | SyntaxKind::L_BRACKET | SyntaxKind::COLON_COLON
                );
        }
        depth -= width;
        p.bump_any();
    }
    false
}

fn is_type_argument_token(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::IDENT
            | SyntaxKind::QUESTION
            | SyntaxKind::EXTENDS_KW
            | SyntaxKind::SUPER_KW
            | SyntaxKind::DOT
            | SyntaxKind::L_BRACKET
            | SyntaxKind::R_BRACKET
            | SyntaxKind::COMMA
    ) || (is_primitive_type(kind) && kind != SyntaxKind::VOID_KW)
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
