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
}
