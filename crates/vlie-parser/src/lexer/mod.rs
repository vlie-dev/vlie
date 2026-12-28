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

pub use vlie_common::Token;

pub(crate) use kotlin_helpers::kotlin_keyword;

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
    /// The byte start offset of each token in `tokens`.
    pub(crate) offsets: Arc<[u32]>,
    /// The diagnostics the lexer reported.
    pub(crate) diagnostics: Arc<[vlie_common::Diagnostic]>,
}

impl Lexed {
    /// The result for a text no lexer reads.
    pub(crate) fn empty() -> Self {
        Self {
            tokens: Arc::from([]),
            offsets: Arc::from([]),
            diagnostics: Arc::from([]),
        }
    }

    /// Share the token stream, offsets, and diagnostics of a [`crate::token_cache::TokenSnapshot`]
    /// without copying any element.
    pub(crate) fn from_snapshot(snapshot: &crate::token_cache::TokenSnapshot) -> Self {
        Self {
            tokens: Arc::clone(snapshot.tokens_arc()),
            offsets: Arc::clone(snapshot.offsets_arc()),
            diagnostics: Arc::clone(snapshot.diagnostics_arc()),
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

/// The byte start offset of each token in `tokens`.
pub(crate) fn token_offsets(tokens: &[Token]) -> Vec<u32> {
    let mut offsets = Vec::with_capacity(tokens.len());
    let mut offset = 0u32;
    for token in tokens {
        offsets.push(offset);
        offset += token.len;
    }
    offsets
}

/// Read one little-endian `u32` from the front of `bytes`, advancing the slice.
pub(crate) fn read_u32(bytes: &mut &[u8]) -> Option<u32> {
    let (head, rest) = bytes.split_at_checked(4)?;
    *bytes = rest;
    Some(u32::from_le_bytes([head[0], head[1], head[2], head[3]]))
}
