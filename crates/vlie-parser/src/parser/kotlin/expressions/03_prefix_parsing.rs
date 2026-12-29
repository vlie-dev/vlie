// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Prefix Parsing Helpers ===

/// Representative (not exhaustive) set of tokens that can start a Kotlin
/// expression — attached only to give `vlie check`'s AI-agent output mode
/// (issue #318) a non-trivial `expected_tokens` hint at the "missing operand
/// after a prefix operator" recovery points. Never consulted for actual
/// parsing decisions.
pub(crate) const EXPR_START_TOKENS: &[SyntaxKind] = &[
    SyntaxKind::IDENT,
    SyntaxKind::INT_LITERAL,
    SyntaxKind::STRING_LITERAL,
    SyntaxKind::L_PAREN,
    SyntaxKind::KT_THIS_KW,
    SyntaxKind::KT_SUPER_KW,
    SyntaxKind::MINUS,
    SyntaxKind::PLUS,
    SyntaxKind::BANG,
];
