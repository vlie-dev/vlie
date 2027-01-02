// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Header annotation values shared by the Java and Kotlin collectors.

use smol_str::SmolStr;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

/// The number literal `value` is, with its sign, as it is written. `None` for
/// any other expression.
pub(super) fn number(value: &SyntaxNode) -> Option<SmolStr> {
    let mut tokens = value
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let first = tokens.next()?;
    let (sign, token) = if matches!(first.text(), "-" | "+") {
        (first.text(), tokens.next()?)
    } else {
        ("", first)
    };
    if tokens.next().is_some()
        || !matches!(
            token.kind(),
            SyntaxKind::INT_LITERAL
                | SyntaxKind::LONG_LITERAL
                | SyntaxKind::UINT_LITERAL
                | SyntaxKind::ULONG_LITERAL
                | SyntaxKind::FLOAT_LITERAL
                | SyntaxKind::DOUBLE_LITERAL
                | SyntaxKind::BIG_INT_LITERAL
        )
    {
        return None;
    }
    Some(smol_str::format_smolstr!("{sign}{}", token.text()))
}
