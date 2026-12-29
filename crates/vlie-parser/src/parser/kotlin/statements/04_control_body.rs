// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

pub(crate) fn brace_control_body_is_lambda(p: &Parser) -> bool {
    let mut offset = 1usize;
    let mut depth = 1i32;
    loop {
        match p.nth(offset) {
            SyntaxKind::EOF => return false,
            SyntaxKind::L_BRACE | SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => depth += 1,
            SyntaxKind::R_BRACE => {
                depth -= 1;
                if depth == 0 {
                    return false;
                }
            }
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET => depth -= 1,
            // `a as () -> Unit` inside `{ ... }` is a block statement, not lambda params.
            // The `->` belongs to a function type in a cast expression.
            SyntaxKind::KT_AS_KW | SyntaxKind::KT_AS_SAFE_KW if depth == 1 => return false,
            // Declaration/control starters at depth 1 cannot be lambda params.
            SyntaxKind::KT_VAL_KW
            | SyntaxKind::KT_VAR_KW
            | SyntaxKind::KT_FUN_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_INTERFACE_KW
            | SyntaxKind::KT_OBJECT_KW
            | SyntaxKind::KT_TYPEALIAS_KW
            | SyntaxKind::KT_FOR_KW
            | SyntaxKind::KT_WHILE_KW
            | SyntaxKind::KT_DO_KW
            | SyntaxKind::KT_IF_KW
            | SyntaxKind::KT_WHEN_KW
            | SyntaxKind::KT_RETURN_KW
            | SyntaxKind::KT_THROW_KW
            | SyntaxKind::KT_TRY_KW
                if depth == 1 =>
            {
                return false;
            }
            SyntaxKind::ARROW if depth == 1 => return true,
            _ => {}
        }
        offset += 1;
    }
}

// === Tests ===
