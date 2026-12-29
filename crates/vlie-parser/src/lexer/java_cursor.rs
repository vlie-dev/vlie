// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java-specific cursor that transparently decodes `\uXXXX` unicode escapes (JLS §3.3).
//!
//! In Java, unicode escapes are a source-level translation that happens before
//! tokenization. `\u0070ublic` is the keyword `public`. Multiple `u`s are allowed:
//! `\uuuu0041` = `A`.
//!
//! Implementation: the cursor lazily decodes logical characters on demand
//! while keeping three characters of lookahead and a byte-offset map.
//! The lexer operates on decoded chars, but token lengths are computed from the
//! original byte offsets (preserving losslessness in the green tree).

/// Complete Java lexer restart state at a token boundary.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct JavaLexerState {
    /// Whether the preceding raw byte was an unpaired backslash (or a
    /// `\u005c` escape when `was_unicode_escape` is also true).
    pub(crate) was_backslash: bool,
    /// Whether the preceding logical character came from a `\uXXXX` escape.
    pub(crate) was_unicode_escape: bool,
    /// Whether a malformed `\u` escape or lone high surrogate started before
    /// this boundary and extends to or past it (`end >= offset`).
    pub(crate) in_escape_tail: bool,
}

impl JavaLexerState {
    /// Initial state at the start of a Java source file.
    pub(crate) const INITIAL: Self = Self {
        was_backslash: false,
        was_unicode_escape: false,
        in_escape_tail: false,
    };

    /// Whether this boundary can serve as a restart or resync point.
    pub(crate) fn is_restartable(self) -> bool {
        !self.in_escape_tail
    }

    /// Encode this state into a single compact byte for cross-crate storage.
    pub(crate) fn encode(self, out: &mut Vec<u8>) {
        let bits = u8::from(self.was_backslash)
            | (u8::from(self.was_unicode_escape) << 1)
            | (u8::from(self.in_escape_tail) << 2);
        out.push(bits);
    }

    /// Decode a state written by [`Self::encode`], returning `None` on invalid
    /// or truncated input.
    pub(crate) fn decode(bytes: &mut &[u8]) -> Option<Self> {
        let (&bits, rest) = bytes.split_first()?;
        if bits & !0b111 != 0 {
            return None;
        }
        *bytes = rest;
        Some(Self {
            was_backslash: (bits & 1) != 0,
            was_unicode_escape: (bits & 2) != 0,
            in_escape_tail: (bits & 4) != 0,
        })
    }
}

/// A cursor over Java source that lazily decodes `\uXXXX` escapes.
///
/// Each logical character maps back to an absolute byte range in the original
/// source file. Lookahead of three decoded characters is maintained ahead of
/// `pos` so `first`, `second`, and `third` borrow `&self` without decoding the
/// entire tail during incremental re-lexing.
pub(crate) struct JavaCursor<'a> {
    /// Source slice starting at `base_offset`.
    source: &'a str,
    /// Absolute byte offset of `source[0]` in the full file.
    base_offset: u32,
    /// Next undecoded byte index into `source`.
    raw_pos: usize,
    /// Backslash-pairing state at `raw_pos`.
    raw_was_backslash: bool,
    /// Unicode-escape provenance state at `raw_pos`.
    raw_was_unicode_escape: bool,
    /// Decoded characters.
    chars: Vec<char>,
    /// For each decoded char at index `i`, `byte_offsets[i]` is its starting
    /// byte offset in the full file. `byte_offsets[chars.len()]` is the byte
    /// offset of `raw_pos`.
    byte_offsets: Vec<u32>,
    /// Packed `(was_backslash, was_unicode_escape)` state after decoding each
    /// logical character.
    after_states: Vec<u8>,
    /// Initial `(was_backslash, was_unicode_escape)` before `chars[0]`.
    initial_was_backslash: bool,
    initial_was_unicode_escape: bool,
    /// Current position in the decoded char stream.
    pos: usize,
    /// Position at the start of the current token.
    token_start: usize,
    /// Each malformed `\u` escape, as its absolute byte range and code, found
    /// wherever it appears, comments included (JLS 3.3).
    malformed: Vec<MalformedEscape>,
    /// Each lone high surrogate `\uD800..=\uDBFF`, as its absolute byte range.
    lone_high_surrogates: Vec<(u32, u32)>,
    /// Whether a text block opened before `pos` was read to the end of the
    /// source without finding a closing delimiter.
    unclosed_text_block: bool,
}

/// A malformed `\u` escape: its start and end byte offsets and its code.
pub(crate) type MalformedEscape = (u32, u32, vlie_common::DiagnosticKind);

fn pack_escape_state(was_backslash: bool, was_unicode_escape: bool) -> u8 {
    u8::from(was_backslash) | (u8::from(was_unicode_escape) << 1)
}

fn unpack_escape_state(bits: u8) -> (bool, bool) {
    ((bits & 1) != 0, (bits & 2) != 0)
}

impl<'a> JavaCursor<'a> {
    /// Create a new JavaCursor over a full source file from offset 0.
    pub(crate) fn new(input: &'a str) -> Self {
        Self::with_capacity(input, 0, JavaLexerState::INITIAL, input.len())
    }

    /// Create an incremental JavaCursor starting at `base_offset` with a saved
    /// restart state.
    pub(crate) fn new_incremental(
        source_tail: &'a str,
        base_offset: u32,
        start_state: JavaLexerState,
    ) -> Self {
        let cap = source_tail.len().min(256);
        Self::with_capacity(source_tail, base_offset, start_state, cap)
    }

    fn with_capacity(
        source: &'a str,
        base_offset: u32,
        start_state: JavaLexerState,
        capacity: usize,
    ) -> Self {
        let mut byte_offsets = Vec::with_capacity(capacity.saturating_add(1));
        byte_offsets.push(base_offset);
        let mut cursor = Self {
            source,
            base_offset,
            raw_pos: 0,
            raw_was_backslash: start_state.was_backslash,
            raw_was_unicode_escape: start_state.was_unicode_escape,
            chars: Vec::with_capacity(capacity),
            byte_offsets,
            after_states: Vec::with_capacity(capacity),
            initial_was_backslash: start_state.was_backslash,
            initial_was_unicode_escape: start_state.was_unicode_escape,
            pos: 0,
            token_start: 0,
            malformed: Vec::new(),
            lone_high_surrogates: Vec::new(),
            unclosed_text_block: false,
        };
        cursor.ensure_lookahead();
        cursor
    }

    /// Decode characters lazily until at least 3 chars of lookahead are
    /// available past `self.pos` or the end of `self.source` is reached.
    fn ensure_lookahead(&mut self) {
        let needed = self.pos.saturating_add(3);
        while self.chars.len() < needed && self.decode_one() {}
    }

    /// Decode one logical character from `self.source[self.raw_pos..]`.
    ///
    /// Implements JLS §3.3 unicode escape processing with the backslash-pairing rule:
    /// - A normal `\` followed by another normal `\` forms a pair — the second `\` is NOT
    ///   eligible to begin a unicode escape.
    /// - A `\` that arose from a unicode escape (`\u005c`) does NOT participate in pairing
    ///   (per JDK-8269150): the next `\u...` is still eligible for escape processing.
    ///
    /// An eligible `\u` that names no UTF-16 code unit is malformed and is
    /// recorded; its characters stay in the stream as written. A lone surrogate
    /// escape is well formed but has no Rust `char`, so it stays as written too,
    /// and the literal lexers read it as the one code unit it names.
    fn decode_one(&mut self) -> bool {
        let bytes = self.source.as_bytes();
        let i = self.raw_pos;
        if i >= bytes.len() {
            return false;
        }

        let (ch, next_i, was_backslash, was_unicode_escape) = if bytes[i] == b'\\' {
            if self.raw_was_backslash && !self.raw_was_unicode_escape {
                // Second normal backslash in a pair — not escape-eligible
                ('\\', i + 1, false, false)
            } else if i + 1 < bytes.len() && bytes[i + 1] == b'u' {
                if let Some((ch, len)) = try_decode_surrogate_pair(bytes, i) {
                    (ch, i + len, ch == '\\', true)
                } else if let Some((ch, len)) = try_decode_at(bytes, i) {
                    (ch, i + len, ch == '\\', true)
                } else {
                    match try_decode_raw_u16(bytes, i) {
                        Some((val, len)) => {
                            if (0xD800..=0xDBFF).contains(&val) {
                                self.lone_high_surrogates.push((
                                    self.base_offset + i as u32,
                                    self.base_offset + (i + len) as u32,
                                ));
                            }
                        }
                        None => {
                            let mut j = i + 1;
                            while j < bytes.len() && bytes[j] == b'u' {
                                j += 1;
                            }
                            let digits = bytes[j..]
                                .iter()
                                .take(3)
                                .take_while(|b| b.is_ascii_hexdigit())
                                .count();
                            let kind = if digits == 0 {
                                vlie_common::DiagnosticKind::JInvalidUnicodeEscape
                            } else {
                                vlie_common::DiagnosticKind::JLexerInvalidHexDigits
                            };
                            self.malformed.push((
                                self.base_offset + i as u32,
                                self.base_offset + (j + digits) as u32,
                                kind,
                            ));
                        }
                    }
                    ('\\', i + 1, !self.raw_was_backslash, false)
                }
            } else {
                // Normal backslash (not followed by 'u')
                ('\\', i + 1, !self.raw_was_backslash, false)
            }
        } else {
            let ch = self.source[i..].chars().next().expect(
                "invariant: `i < self.source.len()` and `raw_pos` advances by whole \
                 characters, so `self.source[i..]` is non-empty",
            );
            (ch, i + ch.len_utf8(), false, false)
        };

        self.chars.push(ch);
        self.raw_pos = next_i;
        self.raw_was_backslash = was_backslash;
        self.raw_was_unicode_escape = was_unicode_escape;
        self.byte_offsets.push(self.base_offset + next_i as u32);
        self.after_states
            .push(pack_escape_state(was_backslash, was_unicode_escape));
        true
    }

    /// The malformed `\u` escapes discovered so far, each an absolute byte
    /// range and its code: `J00007` when no hex digit follows the `u`s,
    /// `J00027` when one to three do.
    pub(crate) fn malformed_escapes(&self) -> &[MalformedEscape] {
        &self.malformed
    }

    /// Whether the `len` bytes at `offset` lie wholly inside one malformed `\u`
    /// escape. The escapes are recorded in text order and don't overlap, so
    /// only the last one that starts at or before `offset` can hold them.
    pub(crate) fn in_malformed_escape(&self, offset: u32, len: u32) -> bool {
        let next = self
            .malformed
            .partition_point(|&(start, _, _)| start <= offset);
        next.checked_sub(1)
            .is_some_and(|last| offset + len <= self.malformed[last].1)
    }

    /// Record that a text block's content reached the end of the source with
    /// no closing delimiter. The content of every later text block starts at a
    /// line start inside that same content, so none of them closes either, and
    /// none needs to be read to the end again.
    pub(crate) fn mark_unclosed_text_block(&mut self) {
        self.unclosed_text_block = true;
    }

    /// Whether [`Self::mark_unclosed_text_block`] was called.
    pub(crate) fn has_unclosed_text_block(&self) -> bool {
        self.unclosed_text_block
    }

    /// Absolute byte offset in the full file of the current cursor position.
    pub(crate) fn current_byte_offset(&self) -> u32 {
        self.byte_offsets[self.pos]
    }

    /// Complete Java lexer restart state at the current cursor position.
    pub(crate) fn current_state(&self) -> JavaLexerState {
        let (was_backslash, was_unicode_escape) = if self.pos == 0 {
            (self.initial_was_backslash, self.initial_was_unicode_escape)
        } else {
            unpack_escape_state(self.after_states[self.pos - 1])
        };
        let cur_offset = self.byte_offsets[self.pos];
        let in_malformed = self
            .malformed
            .iter()
            .rev()
            .find(|&&(start, _, _)| start < cur_offset)
            .is_some_and(|&(_, end, _)| cur_offset <= end);
        let in_high_surrogate = self
            .lone_high_surrogates
            .iter()
            .rev()
            .find(|&&(start, _)| start < cur_offset)
            .is_some_and(|&(_, end)| cur_offset <= end);
        JavaLexerState {
            was_backslash,
            was_unicode_escape,
            in_escape_tail: in_malformed || in_high_surrogate,
        }
    }

    /// Mark the start of a new token at the current position.
    pub(crate) fn start_token(&mut self) {
        self.token_start = self.pos;
    }

    /// Peek the next logical character. Returns `'\0'` at EOF.
    pub(crate) fn first(&self) -> char {
        self.chars.get(self.pos).copied().unwrap_or('\0')
    }

    /// Peek the second logical character.
    pub(crate) fn second(&self) -> char {
        self.chars.get(self.pos + 1).copied().unwrap_or('\0')
    }

    /// Peek the third logical character.
    pub(crate) fn third(&self) -> char {
        self.chars.get(self.pos + 2).copied().unwrap_or('\0')
    }

    /// Consume and return the next logical character.
    pub(crate) fn advance(&mut self) -> char {
        let ch = self.chars[self.pos];
        self.pos += 1;
        self.ensure_lookahead();
        ch
    }

    /// Consume characters while the predicate holds.
    pub(crate) fn eat_while(&mut self, pred: impl Fn(char) -> bool) {
        while !self.is_eof() && pred(self.first()) {
            self.advance();
        }
    }

    /// Returns true if at end of input.
    pub(crate) fn is_eof(&self) -> bool {
        self.pos >= self.chars.len()
    }

    /// Byte length of the current token (from `start_token()` to current position).
    pub(crate) fn pos_within_token(&self) -> u32 {
        self.byte_offsets[self.pos] - self.byte_offsets[self.token_start]
    }

    /// Get the decoded text for the current token (for keyword lookup).
    pub(crate) fn token_decoded_text(&self) -> String {
        self.chars[self.token_start..self.pos].iter().collect()
    }

    /// The cursor's position, to come back to with [`Self::reset`].
    pub(crate) fn position(&self) -> usize {
        self.pos
    }

    /// Move the cursor back to `position`, taken in the current token.
    pub(crate) fn reset(&mut self, position: usize) {
        debug_assert!(self.token_start <= position && position <= self.pos);
        self.pos = position;
    }

    /// Check if there are remaining characters.
    pub(crate) fn has_remaining(&self) -> bool {
        self.pos < self.chars.len()
    }
}

/// The characters of a token's text once its `\uXXXX` escapes are
/// translated, as javac reads the token (JLS 3.3), each with the byte offset
/// in `text` it starts at, followed by the text's length.
pub(crate) fn translate_unicode_escapes(text: &str) -> (Vec<char>, Vec<u32>) {
    let mut cursor = JavaCursor::new(text);
    while cursor.decode_one() {}
    (cursor.chars, cursor.byte_offsets)
}

/// Try to decode a `\uXXXX` escape at position `i` in the byte slice.
/// Returns (decoded char, number of bytes consumed) on success.
fn try_decode_at(bytes: &[u8], i: usize) -> Option<(char, usize)> {
    debug_assert!(bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'u'));

    // Skip \ and one or more 'u' characters
    let mut j = i + 1;
    while j < bytes.len() && bytes[j] == b'u' {
        j += 1;
    }

    // Need exactly 4 hex digits
    if j + 4 > bytes.len() {
        return None;
    }

    if !bytes[j..j + 4].iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let hex_str = std::str::from_utf8(&bytes[j..j + 4]).ok()?;
    let code_point = u32::from_str_radix(hex_str, 16).ok()?;
    let ch = char::from_u32(code_point)?;

    Some((ch, j + 4 - i))
}

/// Try to decode a surrogate pair `\uD800-\uDBFF` `\uDC00-\uDFFF` at position `i`.
/// Returns (decoded supplementary char, total bytes consumed for both escapes).
fn try_decode_surrogate_pair(bytes: &[u8], i: usize) -> Option<(char, usize)> {
    // Decode the high surrogate raw value
    let (high_val, high_len) = try_decode_raw_u16(bytes, i)?;
    if !(0xD800..=0xDBFF).contains(&high_val) {
        return None;
    }

    // Check for the low surrogate immediately after
    let j = i + high_len;
    if j >= bytes.len() || bytes[j] != b'\\' {
        return None;
    }
    if j + 1 >= bytes.len() || bytes[j + 1] != b'u' {
        return None;
    }

    let (low_val, low_len) = try_decode_raw_u16(bytes, j)?;
    if !(0xDC00..=0xDFFF).contains(&low_val) {
        return None;
    }

    // Decode surrogate pair to scalar value
    let code_point = 0x10000 + ((high_val as u32 - 0xD800) << 10) + (low_val as u32 - 0xDC00);
    let ch = char::from_u32(code_point)?;

    Some((ch, high_len + low_len))
}

/// Decode \uXXXX at position `i` and return the raw u16 value (even surrogates).
fn try_decode_raw_u16(bytes: &[u8], i: usize) -> Option<(u16, usize)> {
    if bytes.get(i) != Some(&b'\\') || bytes.get(i + 1) != Some(&b'u') {
        return None;
    }

    let mut j = i + 1;
    while j < bytes.len() && bytes[j] == b'u' {
        j += 1;
    }

    if j + 4 > bytes.len() {
        return None;
    }

    // `from_str_radix` takes a leading `+`, which no escape allows.
    if !bytes[j..j + 4].iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let hex_str = std::str::from_utf8(&bytes[j..j + 4]).ok()?;
    let val = u16::from_str_radix(hex_str, 16).ok()?;

    Some((val, j + 4 - i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_chars_advance_single_byte() {
        let mut c = JavaCursor::new("abc");
        c.start_token();
        assert_eq!(c.first(), 'a');
        assert_eq!(c.second(), 'b');
        assert_eq!(c.third(), 'c');
        assert_eq!(c.advance(), 'a');
        assert_eq!(c.advance(), 'b');
        assert_eq!(c.advance(), 'c');
        assert!(c.is_eof());
        assert_eq!(c.pos_within_token(), 3);
    }

    #[test]
    fn unicode_escape_simple() {
        // \u0041 = 'A'
        let mut c = JavaCursor::new("\\u0041bc");
        c.start_token();
        assert_eq!(c.first(), 'A');
        assert_eq!(c.second(), 'b');
        assert_eq!(c.advance(), 'A');
        assert_eq!(c.pos_within_token(), 6); // consumed 6 bytes: \u0041
        assert_eq!(c.advance(), 'b');
        assert_eq!(c.advance(), 'c');
        assert!(c.is_eof());
        assert_eq!(c.pos_within_token(), 8);
    }

    #[test]
    fn unicode_escape_multiple_u() {
        // \uuuu0042 = 'B'
        let mut c = JavaCursor::new("\\uuuu0042");
        c.start_token();
        assert_eq!(c.first(), 'B');
        assert_eq!(c.advance(), 'B');
        assert_eq!(c.pos_within_token(), 9); // \ + uuuu + 0042
        assert!(c.is_eof());
    }

    #[test]
    fn unicode_escape_keyword() {
        // \u0070ublic = "public"
        let mut c = JavaCursor::new("\\u0070ublic");
        c.start_token();
        assert_eq!(c.first(), 'p');
        assert_eq!(c.advance(), 'p');
        assert_eq!(c.pos_within_token(), 6);
        assert_eq!(c.advance(), 'u');
        assert_eq!(c.advance(), 'b');
        assert_eq!(c.advance(), 'l');
        assert_eq!(c.advance(), 'i');
        assert_eq!(c.advance(), 'c');
        assert!(c.is_eof());
        assert_eq!(c.pos_within_token(), 11); // 6 + 5
        assert_eq!(c.token_decoded_text(), "public");
    }

    #[test]
    fn backslash_not_followed_by_u() {
        // \n is not a unicode escape
        let mut c = JavaCursor::new("\\n");
        c.start_token();
        assert_eq!(c.first(), '\\');
        assert_eq!(c.second(), 'n');
        assert_eq!(c.advance(), '\\');
        assert_eq!(c.advance(), 'n');
        assert_eq!(c.pos_within_token(), 2);
    }

    #[test]
    fn incomplete_unicode_escape() {
        // \u00 — not enough hex digits, treat as literal characters
        let mut c = JavaCursor::new("\\u00");
        c.start_token();
        assert_eq!(c.first(), '\\');
        assert_eq!(c.advance(), '\\');
        assert_eq!(c.advance(), 'u');
        assert_eq!(c.advance(), '0');
        assert_eq!(c.advance(), '0');
        assert!(c.is_eof());
    }

    #[test]
    fn unicode_escape_surrogate() {
        // \uD83D is a surrogate — not a valid Rust char, so decode fails
        // and we treat it as literal backslash + u + D + 8 + 3 + D
        let mut c = JavaCursor::new("\\uD83D");
        c.start_token();
        assert_eq!(c.first(), '\\');
        assert_eq!(c.advance(), '\\');
        assert_eq!(c.advance(), 'u');
        assert_eq!(c.advance(), 'D');
        assert_eq!(c.advance(), '8');
        assert_eq!(c.advance(), '3');
        assert_eq!(c.advance(), 'D');
        assert!(c.is_eof());
    }

    #[test]
    fn eat_while_with_escapes() {
        // \u0061\u0062\u0063 = "abc"
        let mut c = JavaCursor::new("\\u0061\\u0062\\u0063!");
        c.start_token();
        c.eat_while(|ch| ch.is_ascii_alphabetic());
        assert_eq!(c.pos_within_token(), 18); // 3 * 6 bytes
        assert_eq!(c.first(), '!');
    }

    #[test]
    fn comment_delimiter_escape() {
        // \u002f\u002f = "//"
        let mut c = JavaCursor::new("\\u002f\\u002f hello");
        c.start_token();
        assert_eq!(c.first(), '/');
        assert_eq!(c.second(), '/');
    }

    #[test]
    fn string_delimiter_escape() {
        // \u0022 = '"'
        let mut c = JavaCursor::new("\\u0022hello\\u0022");
        c.start_token();
        assert_eq!(c.first(), '"');
        assert_eq!(c.advance(), '"');
        assert_eq!(c.pos_within_token(), 6);
    }

    #[test]
    fn newline_escape() {
        // \u000A = LF
        let mut c = JavaCursor::new("a\\u000Ab");
        c.start_token();
        assert_eq!(c.advance(), 'a');
        assert_eq!(c.first(), '\n');
        assert_eq!(c.advance(), '\n');
        assert_eq!(c.pos_within_token(), 7); // 'a' + \u000A = 1 + 6
        assert_eq!(c.first(), 'b');
    }

    #[test]
    fn token_boundary_tracking() {
        // Two tokens: "ab" then "\u0063d"
        let mut c = JavaCursor::new("ab\\u0063d");
        c.start_token();
        c.advance(); // a
        c.advance(); // b
        assert_eq!(c.pos_within_token(), 2);

        c.start_token();
        c.advance(); // c (from \u0063)
        c.advance(); // d
        assert_eq!(c.pos_within_token(), 7); // \u0063 (6) + d (1)
    }

    #[test]
    fn backslash_pairing_suppresses_escape() {
        // \\u0041 — two backslashes, second one is paired, NOT a unicode escape
        let mut c = JavaCursor::new("\\\\u0041");
        c.start_token();
        assert_eq!(c.first(), '\\');
        assert_eq!(c.second(), '\\');
        assert_eq!(c.third(), 'u');
        assert_eq!(c.advance(), '\\');
        assert_eq!(c.advance(), '\\');
        assert_eq!(c.advance(), 'u');
        assert_eq!(c.advance(), '0');
        assert_eq!(c.advance(), '0');
        assert_eq!(c.advance(), '4');
        assert_eq!(c.advance(), '1');
        assert!(c.is_eof());
        assert_eq!(c.pos_within_token(), 7);
    }

    #[test]
    fn triple_backslash_escape() {
        // \\\u0041 — three backslashes: first two pair, third starts escape
        let mut c = JavaCursor::new("\\\\\\u0041");
        c.start_token();
        assert_eq!(c.advance(), '\\'); // first (paired with second)
        assert_eq!(c.advance(), '\\'); // second (consumed as pair)
        assert_eq!(c.advance(), 'A'); // \u0041 decoded
        assert!(c.is_eof());
        assert_eq!(c.pos_within_token(), 8); // 1 + 1 + 6
    }

    #[test]
    fn unicode_escape_producing_backslash() {
        // \u005c\u0041 — first escape produces \, which pairs with... nothing.
        // Actually \u005c produces \, then wasBackslash=true for next.
        // Next is \u0041 — but wasBackslash is true from a unicode escape,
        // Per JLS: if the backslash arose from a unicode escape, it IS eligible.
        // So \u005c\u0041 should decode as \ then A? No —
        // \u005c produces \. Per the JDK rule, wasBackslash = (ch == '\\').
        // Next char is \ (start of \u0041). wasBackslash is true from \u005c.
        // The JDK code says: `if (character == '\\' && (!wasBackslash || wasUnicodeEscape))`
        // wasUnicodeEscape = true (from \u005c), so the condition is met.
        // So \u0041 IS decoded. Result: '\' 'A'.
        let mut c = JavaCursor::new("\\u005c\\u0041");
        c.start_token();
        assert_eq!(c.advance(), '\\'); // \u005c → '\'
        assert_eq!(c.advance(), 'A'); // \u0041 → 'A'
        assert!(c.is_eof());
    }
}
