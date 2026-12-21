// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/// Low-level char-by-char cursor for lexer traversal.
///
/// Provides peek (first/second/third), advance, and position tracking.
/// EOF is represented as `'\0'` in peek methods.
#[derive(Clone)]
pub(crate) struct Cursor<'a> {
    /// Length of the original input slice.
    initial_len: usize,
    /// Remaining characters to process.
    chars: std::str::Chars<'a>,
}

impl<'a> Cursor<'a> {
    /// Create a new cursor over the given input.
    pub(crate) fn new(input: &'a str) -> Self {
        Self {
            initial_len: input.len(),
            chars: input.chars(),
        }
    }

    /// Peek the next character without consuming. Returns `'\0'` at EOF.
    pub(crate) fn first(&self) -> char {
        self.chars.clone().next().unwrap_or('\0')
    }

    /// Peek the second character without consuming. Returns `'\0'` at EOF.
    pub(crate) fn second(&self) -> char {
        let mut iter = self.chars.clone();
        iter.next();
        iter.next().unwrap_or('\0')
    }

    /// Peek the third character without consuming. Returns `'\0'` at EOF.
    pub(crate) fn third(&self) -> char {
        let mut iter = self.chars.clone();
        iter.next();
        iter.next();
        iter.next().unwrap_or('\0')
    }

    /// Consume and return the next character. Panics if at EOF.
    pub(crate) fn advance(&mut self) -> char {
        self.chars.next().expect("cursor advanced past EOF")
    }

    /// Consume characters while the predicate holds.
    pub(crate) fn eat_while(&mut self, pred: impl Fn(char) -> bool) {
        while !self.is_eof() && pred(self.first()) {
            self.advance();
        }
    }

    /// Returns `true` if the cursor has reached the end of input.
    pub(crate) fn is_eof(&self) -> bool {
        self.chars.as_str().is_empty()
    }

    /// Number of bytes consumed since this cursor was created.
    ///
    /// create a cursor, lex one token, then `pos_within_token()` gives the byte length.
    pub(crate) fn pos_within_token(&self) -> u32 {
        (self.initial_len - self.chars.as_str().len()) as u32
    }

    /// Get the remaining unconsumed source string.
    pub(crate) fn remaining(&self) -> &'a str {
        self.chars.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input() {
        let c = Cursor::new("");
        assert!(c.is_eof());
        assert_eq!(c.first(), '\0');
        assert_eq!(c.second(), '\0');
        assert_eq!(c.third(), '\0');
        assert_eq!(c.pos_within_token(), 0);
    }

    #[test]
    fn advance_ascii() {
        let mut c = Cursor::new("abc");
        assert_eq!(c.first(), 'a');
        assert_eq!(c.second(), 'b');
        assert_eq!(c.third(), 'c');
        assert_eq!(c.advance(), 'a');
        assert_eq!(c.pos_within_token(), 1);
        assert_eq!(c.advance(), 'b');
        assert_eq!(c.pos_within_token(), 2);
        assert_eq!(c.advance(), 'c');
        assert_eq!(c.pos_within_token(), 3);
        assert!(c.is_eof());
    }

    #[test]
    fn advance_unicode() {
        let mut c = Cursor::new("aé中");
        assert_eq!(c.advance(), 'a');
        assert_eq!(c.pos_within_token(), 1);
        assert_eq!(c.advance(), 'é');
        assert_eq!(c.pos_within_token(), 3); // é is 2 bytes
        assert_eq!(c.advance(), '中');
        assert_eq!(c.pos_within_token(), 6); // 中 is 3 bytes
        assert!(c.is_eof());
    }

    #[test]
    fn eat_while_predicate() {
        let mut c = Cursor::new("aaabbb");
        c.eat_while(|ch| ch == 'a');
        assert_eq!(c.pos_within_token(), 3);
        assert_eq!(c.first(), 'b');
    }

    #[test]
    fn peek_at_boundaries() {
        let mut c = Cursor::new("ab");
        assert_eq!(c.first(), 'a');
        assert_eq!(c.second(), 'b');
        assert_eq!(c.third(), '\0');
        c.advance();
        assert_eq!(c.first(), 'b');
        assert_eq!(c.second(), '\0');
        c.advance();
        assert_eq!(c.first(), '\0');
        assert!(c.is_eof());
    }
}
