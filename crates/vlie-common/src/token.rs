// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compact token representation shared across the lexer, token cache, and Salsa
//! reparse inputs.

use crate::SyntaxKind;

/// A single token produced by a lexer.
///
/// Tokens are compact (8 bytes): a [`SyntaxKind`] discriminant plus a byte
/// length. Text is recovered from cumulative offsets — no string allocation.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    /// The kind of this token.
    pub kind: SyntaxKind,
    /// Byte length of this token in source text.
    pub len: u32,
}

// `REQ-8995`: a token is a 16-bit kind plus a 32-bit length, padded to 8 bytes.
const _: () = assert!(std::mem::size_of::<Token>() == 8);

impl Token {
    /// Create a new token with the given kind and byte length.
    #[inline]
    pub fn new(kind: SyntaxKind, len: u32) -> Self {
        Self { kind, len }
    }

    /// Create a zero-length synthetic token (`INDENT`, `OUTDENT`,
    /// `SIGNIFICANT_NEWLINE`).
    #[inline]
    pub fn synthetic(kind: SyntaxKind) -> Self {
        Self { kind, len: 0 }
    }

    /// Returns `true` if this token is an `ERROR` token (unknown/invalid
    /// character).
    ///
    /// The parser uses this to decide whether to consume the token or skip it
    /// during error recovery. Note: tokens with error diagnostics (unterminated
    /// strings, malformed numbers) are not marked as erroneous via this method
    /// — their kind is unchanged (`STRING_LITERAL`, `INT_LITERAL`, etc.) and
    /// the diagnostic must be consulted separately to determine if recovery is
    /// needed.
    pub fn is_erroneous(self) -> bool {
        self.kind == SyntaxKind::ERROR
    }
}
