// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure token classification checks.

use vlie_common::{SyntaxKind, Token};

#[test]
fn token_is_erroneous_only_for_error_kind() {
    assert!(Token::new(SyntaxKind::ERROR, 1).is_erroneous());
    for kind in [
        SyntaxKind::IDENT,
        SyntaxKind::CLASS_KW,
        SyntaxKind::KT_FUN_KW,
        SyntaxKind::STRING_LITERAL,
        SyntaxKind::STRING_TEMPLATE_START,
        SyntaxKind::INT_LITERAL,
    ] {
        assert!(!Token::new(kind, 1).is_erroneous(), "{kind:?}");
    }
}
