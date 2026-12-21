// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java-specific cursor that transparently decodes `\uXXXX` unicode escapes (JLS §3.3).
//!
//! In Java, unicode escapes are a source-level translation that happens before
//! tokenization. `\u0070ublic` is the keyword `public`. Multiple `u`s are allowed:
//! `\uuuu0041` = `A`.
//!
//! Implementation: we precompute a decoded char stream with a byte-offset map.
//! The lexer operates on decoded chars, but token lengths are computed from the
//! original byte offsets (preserving losslessness in the green tree).

/// A cursor over Java source that has been decoded from `\uXXXX` escapes.
///
/// Each logical character maps back to a byte range in the original source.
pub(crate) struct JavaCursor {
    /// Decoded characters.
    chars: Vec<char>,
    /// For each decoded char at index `i`, `byte_offsets[i]` is the starting byte
    /// offset in the original source. `byte_offsets[chars.len()]` is the total byte length.
    byte_offsets: Vec<u32>,
    /// Current position in the decoded char stream.
    pos: usize,
    /// Position at the start of the current token.
    token_start: usize,
    /// Each malformed `\u` escape, as its byte range and code, found by the
    /// one decoding pass wherever it appears, comments included (JLS 3.3).
    malformed: Vec<MalformedEscape>,
}

/// A malformed `\u` escape: its start and end byte offsets and its code.
type MalformedEscape = (u32, u32, vlie_common::DiagnosticKind);

impl JavaCursor {
    /// Create a new JavaCursor by decoding unicode escapes in the input.
    pub(crate) fn new(input: &str) -> Self {
        let (chars, byte_offsets, malformed) = decode_unicode_escapes(input);
        Self {
            chars,
            byte_offsets,
            pos: 0,
            token_start: 0,
            malformed,
        }
    }

    /// The malformed `\u` escapes of the input, each a byte range and its
    /// code: `J00007` when no hex digit follows the `u`s, `J00027` when one
    /// to three do.
    pub(crate) fn malformed_escapes(&self) -> &[MalformedEscape] {
        &self.malformed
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
    let (chars, byte_offsets, _) = decode_unicode_escapes(text);
    (chars, byte_offsets)
}

/// Decode all `\uXXXX` sequences in the input, building the char stream and offset map.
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
fn decode_unicode_escapes(input: &str) -> (Vec<char>, Vec<u32>, Vec<MalformedEscape>) {
    let bytes = input.as_bytes();
    let mut chars = Vec::with_capacity(bytes.len());
    let mut byte_offsets = Vec::with_capacity(bytes.len() + 1);
    let mut malformed = Vec::new();
    let mut i = 0;
    let mut was_backslash = false;
    let mut was_unicode_escape = false;

    while i < bytes.len() {
        byte_offsets.push(i as u32);

        if bytes[i] == b'\\' {
            if was_backslash && !was_unicode_escape {
                // Second normal backslash in a pair — not escape-eligible
                chars.push('\\');
                i += 1;
                was_backslash = false;
                was_unicode_escape = false;
                continue;
            }

            // Check if this backslash starts a unicode escape
            if i + 1 < bytes.len() && bytes[i + 1] == b'u' {
                // Try surrogate pair first
                if let Some((ch, len)) = try_decode_surrogate_pair(bytes, i) {
                    chars.push(ch);
                    i += len;
                    was_unicode_escape = true;
                    was_backslash = ch == '\\';
                    continue;
                }
                // Try single escape
                if let Some((ch, len)) = try_decode_at(bytes, i) {
                    chars.push(ch);
                    i += len;
                    was_unicode_escape = true;
                    was_backslash = ch == '\\';
                    continue;
                }
                if try_decode_raw_u16(bytes, i).is_none() {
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
                    malformed.push((i as u32, (j + digits) as u32, kind));
                }
            }

            // Normal backslash (not followed by 'u' or invalid escape)
            chars.push('\\');
            i += 1;
            was_backslash = !was_backslash;
            was_unicode_escape = false;
            continue;
        }

        // Non-backslash character
        was_backslash = false;
        was_unicode_escape = false;
        let ch = input[i..].chars().next().expect(
            "invariant: the loop runs while `i < input.len()` and advances `i` by whole \
             characters, so `input[i..]` is a non-empty string",
        );
        chars.push(ch);
        i += ch.len_utf8();
    }

    byte_offsets.push(input.len() as u32);
    (chars, byte_offsets, malformed)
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
