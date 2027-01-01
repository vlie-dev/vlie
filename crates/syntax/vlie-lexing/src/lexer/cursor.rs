// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/// Low-level char-by-char cursor for lexer traversal.
///
/// Provides peek (first/second/third), advance, and position tracking.
/// EOF is represented as `'\0'` in peek methods.
#[derive(Clone)]
pub struct Cursor<'a> {
    /// Length of the original input slice.
    initial_len: usize,
    /// Remaining characters to process.
    chars: std::str::Chars<'a>,
}

impl<'a> Cursor<'a> {
    /// Create a new cursor over the given input.
    pub fn new(input: &'a str) -> Self {
        Self {
            initial_len: input.len(),
            chars: input.chars(),
        }
    }

    /// Peek the next character without consuming. Returns `'\0'` at EOF.
    pub fn first(&self) -> char {
        self.chars.clone().next().unwrap_or('\0')
    }

    /// Peek the second character without consuming. Returns `'\0'` at EOF.
    pub fn second(&self) -> char {
        let mut iter = self.chars.clone();
        iter.next();
        iter.next().unwrap_or('\0')
    }

    /// Peek the third character without consuming. Returns `'\0'` at EOF.
    pub fn third(&self) -> char {
        let mut iter = self.chars.clone();
        iter.next();
        iter.next();
        iter.next().unwrap_or('\0')
    }

    /// Consume and return the next character. Panics if at EOF.
    pub fn advance(&mut self) -> char {
        self.chars.next().expect("cursor advanced past EOF")
    }

    /// Consume characters while the predicate holds.
    pub fn eat_while(&mut self, pred: impl Fn(char) -> bool) {
        while !self.is_eof() && pred(self.first()) {
            self.advance();
        }
    }

    /// Returns `true` if the cursor has reached the end of input.
    pub fn is_eof(&self) -> bool {
        self.chars.as_str().is_empty()
    }

    /// Number of bytes consumed since this cursor was created.
    ///
    /// create a cursor, lex one token, then `pos_within_token()` gives the byte length.
    pub fn pos_within_token(&self) -> u32 {
        (self.initial_len - self.chars.as_str().len()) as u32
    }

    /// Get the remaining unconsumed source string.
    pub fn remaining(&self) -> &'a str {
        self.chars.as_str()
    }
}

