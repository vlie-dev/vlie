// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexer infrastructure: public API, types, and per-language entry points.

pub(crate) mod cursor;
pub mod float_literal;
pub mod java;
pub(crate) mod java_cursor;
pub mod java_literal;
pub mod kotlin;
mod kotlin_helpers;
pub mod kotlin_literal;
pub(crate) mod shared;
pub mod test_utils;

use std::sync::Arc;

use vlie_common::SyntaxKind;

pub(crate) use kotlin_helpers::kotlin_keyword;

/// A single token produced by the lexer.
///
/// Tokens are compact (8 bytes): a `SyntaxKind` discriminant plus a byte length.
/// Text is recovered from cumulative offsets — no string allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

    /// Create a zero-length synthetic token (INDENT, OUTDENT, SIGNIFICANT_NEWLINE).
    #[inline]
    pub fn synthetic(kind: SyntaxKind) -> Self {
        Self { kind, len: 0 }
    }

    /// Returns `true` if this token is an ERROR token (unknown/invalid character).
    ///
    /// The parser uses this to decide whether to consume the token or skip it
    /// during error recovery. Note: tokens with error diagnostics (unterminated
    /// strings, malformed numbers) are NOT marked as erroneous via this method —
    /// their kind is unchanged (STRING_LITERAL, INT_LITERAL, etc.) and the
    /// diagnostic must be consulted separately to determine if recovery is needed.
    pub fn is_erroneous(self) -> bool {
        self.kind == SyntaxKind::ERROR
    }
}

/// Complete output from lexing a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexOutput {
    /// The token stream (lossless: sum of lengths == input byte length).
    pub tokens: Vec<Token>,
    /// Line index for byte offset ↔ line/column conversion.
    pub line_index: crate::LineIndex,
    /// Diagnostics emitted during lexing.
    pub diagnostics: Vec<vlie_common::Diagnostic>,
}

/// One lex of a text, in the form every consumer of it shares: cloning it
/// copies no token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lexed {
    /// The token stream, trivia included.
    pub(crate) tokens: Arc<[Token]>,
    /// The byte offset each token starts at, then the offset the last ends at.
    pub(crate) offsets: Arc<[u32]>,
    /// The diagnostics the lexer reported.
    pub(crate) diagnostics: Arc<[vlie_common::Diagnostic]>,
}

impl Lexed {
    /// The result for a text no lexer reads.
    pub(crate) fn empty() -> Self {
        Self {
            tokens: Arc::from([]),
            offsets: Arc::from([0]),
            diagnostics: Arc::from([]),
        }
    }
}

impl From<LexOutput> for Lexed {
    fn from(output: LexOutput) -> Self {
        Self {
            offsets: token_offsets(&output.tokens).into(),
            tokens: output.tokens.into(),
            diagnostics: output.diagnostics.into(),
        }
    }
}

/// The byte offset each of `tokens` starts at, then the offset the last ends
/// at.
pub(crate) fn token_offsets(tokens: &[Token]) -> Vec<u32> {
    let mut offsets = Vec::with_capacity(tokens.len() + 1);
    let mut offset = 0u32;
    offsets.push(offset);
    for token in tokens {
        offset += token.len;
        offsets.push(offset);
    }
    offsets
}
