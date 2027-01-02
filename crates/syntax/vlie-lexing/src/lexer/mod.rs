// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexer infrastructure: public API, types, and per-language entry points.

pub mod cursor;
pub mod float_literal;
pub mod java;
pub mod java_cursor;
pub mod java_literal;
pub mod kotlin;
mod kotlin_helpers;
pub mod kotlin_literal;

use std::sync::Arc;

pub use vlie_syntax_kind::Token;

pub use java::java_keyword;
pub use kotlin_helpers::kotlin_keyword;
pub use kotlin_helpers::{is_kotlin_identifier_part, is_kotlin_identifier_start};

/// A fault the lexer reported in a token, as the error frontier reads it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LexerFault {
    /// Where the fault is.
    pub offset: u32,
    /// Whether the fault leaves no usable token, as an unclosed literal does.
    /// javac reads such a token as an error and never as an operand, so a
    /// token found missing after it is found before it.
    pub token_lost: bool,
}

/// Complete output from lexing a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexOutput {
    /// The token stream (lossless: sum of lengths == input byte length).
    pub tokens: Vec<Token>,
    /// Diagnostics emitted during lexing.
    pub diagnostics: Vec<vlie_diagnostics::Diagnostic>,
}

/// One lex of a text, in the form every consumer of it shares: cloning it
/// copies no token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lexed {
    /// The token stream, trivia included.
    pub tokens: Arc<[Token]>,
    /// The byte start offset of each token in `tokens`.
    pub offsets: Arc<[u32]>,
    /// The diagnostics the lexer reported.
    pub diagnostics: Arc<[vlie_diagnostics::Diagnostic]>,
}

impl Lexed {
    /// The result for a text no lexer reads.
    pub fn empty() -> Self {
        Self {
            tokens: Arc::from([]),
            offsets: Arc::from([]),
            diagnostics: Arc::from([]),
        }
    }

    /// Share the token stream, offsets, and diagnostics of a [`crate::token_cache::TokenSnapshot`]
    /// without copying any element.
    pub fn from_snapshot(snapshot: &crate::token_cache::TokenSnapshot) -> Self {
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
pub fn token_offsets(tokens: &[Token]) -> Vec<u32> {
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
