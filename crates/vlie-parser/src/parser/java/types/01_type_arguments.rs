// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use vlie_common::DiagnosticKind;

/// Parse a type argument list: `<Type, Type, ...>`.
///
/// Handles `>>` splitting for nested generics (`List<Map<K,V>>`).
pub(crate) fn parse_type_arg_list(p: &mut Parser) {
    crate::parser::java::driver::run_parse_type_arg_list(p);
}

/// Expect a closing `>`. Handles `>>` → split into `>` + `>`, and `>>>` → `>` + `>>`.
pub(crate) fn expect_closing_angle(p: &mut Parser) {
    match p.current() {
        SyntaxKind::GT => {
            p.bump();
        }
        SyntaxKind::GT_GT => {
            // Split '>>' into '>' (consumed) + '>' (becomes next token)
            p.bump_split(SyntaxKind::GT, SyntaxKind::GT);
        }
        SyntaxKind::GT_GT_GT => {
            // Split '>>>' into '>' (consumed) + '>>' (becomes next token)
            p.bump_split(SyntaxKind::GT, SyntaxKind::GT_GT);
        }
        _ => {
            p.error_diagnostic(DiagnosticKind::JExpectedGt);
        }
    }
}
