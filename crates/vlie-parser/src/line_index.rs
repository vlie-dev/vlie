// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The line starts of a text.

/// Maps between byte offsets and line/column positions of one text, with one
/// binary search for each offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    /// Byte offset of the start of each line. `line_starts[0] == 0` always.
    line_starts: Vec<u32>,
}

impl LineIndex {
    /// Build a line index by scanning source for newlines.
    pub fn new(source: &str) -> Self {
        let mut line_starts = vec![0u32];
        for (i, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push((i + 1) as u32);
            } else if byte == b'\r' {
                // \r\n counts as one newline; \r alone also counts
                let next_offset = i + 1;
                if source.as_bytes().get(next_offset) == Some(&b'\n') {
                    // \r\n — the \n will push the line start
                } else {
                    line_starts.push(next_offset as u32);
                }
            }
        }
        Self { line_starts }
    }

    /// Convert byte offset → (line, column). Both 0-indexed. Column is in bytes.
    pub fn line_col(&self, offset: u32) -> (u32, u32) {
        let line = self.line_starts.partition_point(|&start| start <= offset) - 1;
        let col = offset - self.line_starts[line];
        (line as u32, col)
    }

    /// Convert a character boundary to a zero-based line and Unicode scalar column.
    /// `source` must be the text used to construct this index.
    pub fn scalar_line_col(&self, source: &str, offset: u32) -> Option<(u32, u32)> {
        let (line, _) = self.line_col(offset);
        let start = self.line_start(line) as usize;
        let prefix = source.get(start..offset as usize)?;
        Some((line, u32::try_from(prefix.chars().count()).ok()?))
    }

    /// Convert a zero-based line and Unicode scalar column to a byte offset.
    /// The position immediately after the last character of a line is valid.
    /// `source` must be the text used to construct this index.
    pub fn scalar_offset(&self, source: &str, line: u32, column: u32) -> Option<u32> {
        let start = *self.line_starts.get(line as usize)? as usize;
        let end = self
            .line_starts
            .get(line as usize + 1)
            .map_or(source.len(), |&end| end as usize);
        let content = source.get(start..end)?.trim_end_matches(['\r', '\n']);
        let offset = content
            .char_indices()
            .map(|(offset, _)| offset)
            .chain(std::iter::once(content.len()))
            .nth(column as usize)?;
        u32::try_from(start + offset).ok()
    }

    /// Number of lines in the file.
    pub fn line_count(&self) -> u32 {
        self.line_starts.len() as u32
    }

    /// Byte offset of a line's start.
    ///
    /// # Panics
    ///
    /// Panics if `line >= self.line_count()`.
    pub fn line_start(&self, line: u32) -> u32 {
        self.line_starts[line as usize]
    }

    /// Convert byte column to UTF-16 column for LSP responses. A column that
    /// ends no character of `source` comes back as it is.
    ///
    /// # Panics
    ///
    /// Panics if `line >= self.line_count()`.
    pub fn to_utf16_col(&self, source: &str, line: u32, byte_col: u32) -> u32 {
        let start = self.line_start(line) as usize;
        source
            .get(start..start + byte_col as usize)
            .map_or(byte_col, |before| before.encode_utf16().count() as u32)
    }

    /// Convert UTF-16 column (from LSP request) to byte column.
    ///
    /// # Panics
    ///
    /// Panics if `line >= self.line_count()`.
    pub fn from_utf16_col(&self, source: &str, line: u32, utf16_col: u32) -> u32 {
        let line_start = self.line_starts[line as usize] as usize;
        let line_text = &source[line_start..];
        let mut byte_offset = 0u32;
        let mut utf16_offset = 0u32;
        for ch in line_text.chars() {
            if ch == '\n' || ch == '\r' {
                break;
            }
            if utf16_offset >= utf16_col {
                break;
            }
            utf16_offset += ch.len_utf16() as u32;
            byte_offset += ch.len_utf8() as u32;
        }
        byte_offset
    }

    /// Convert a UTF-16 column to a byte column within `line`, returning `None`
    /// when `line` is out of range or `utf16_col` lies past the line's end
    /// (excluding `\r` and `\n`). A column inside a surrogate pair clamps to
    /// the start of that character.
    pub fn from_utf16_col_checked(&self, source: &str, line: u32, utf16_col: u32) -> Option<u32> {
        let line_start = usize::try_from(*self.line_starts.get(line as usize)?).ok()?;
        let line_text = source.get(line_start..)?;
        let mut byte_offset = 0u32;
        let mut utf16_offset = 0u32;
        for ch in line_text.chars() {
            if ch == '\n' || ch == '\r' {
                break;
            }
            if utf16_offset == utf16_col {
                return Some(byte_offset);
            }
            let next_utf16 = utf16_offset.saturating_add(ch.len_utf16() as u32);
            if next_utf16 > utf16_col {
                return Some(byte_offset);
            }
            utf16_offset = next_utf16;
            byte_offset = byte_offset.checked_add(ch.len_utf8() as u32)?;
        }
        (utf16_offset == utf16_col).then_some(byte_offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_source() {
        let idx = LineIndex::new("");
        assert_eq!(idx.line_count(), 1);
        assert_eq!(idx.line_col(0), (0, 0));
    }

    #[test]
    fn single_line() {
        let idx = LineIndex::new("hello");
        assert_eq!(idx.line_count(), 1);
        assert_eq!(idx.line_col(0), (0, 0));
        assert_eq!(idx.line_col(3), (0, 3));
    }

    #[test]
    fn multiple_lines_lf() {
        let idx = LineIndex::new("ab\ncd\nef");
        assert_eq!(idx.line_count(), 3);
        assert_eq!(idx.line_col(0), (0, 0));
        assert_eq!(idx.line_col(2), (0, 2)); // \n
        assert_eq!(idx.line_col(3), (1, 0)); // c
        assert_eq!(idx.line_col(6), (2, 0)); // e
    }

    #[test]
    fn crlf() {
        let idx = LineIndex::new("ab\r\ncd");
        assert_eq!(idx.line_count(), 2);
        assert_eq!(idx.line_col(4), (1, 0)); // c
    }

    #[test]
    fn bare_cr() {
        let idx = LineIndex::new("ab\rcd");
        assert_eq!(idx.line_count(), 2);
        assert_eq!(idx.line_col(3), (1, 0)); // c
    }

    #[test]
    fn utf16_col_ascii() {
        let source = "hello";
        let idx = LineIndex::new(source);
        assert_eq!(idx.to_utf16_col(source, 0, 3), 3);
        assert_eq!(idx.from_utf16_col(source, 0, 3), 3);
    }

    #[test]
    fn utf16_col_multibyte() {
        let source = "a😀b"; // 😀 is 4 bytes UTF-8, 2 code units UTF-16
        let idx = LineIndex::new(source);
        // byte col 5 = after 'a' (1) + '😀' (4) = 'b'
        assert_eq!(idx.to_utf16_col(source, 0, 5), 3); // a=1 + 😀=2 = 3 UTF-16 units
        // UTF-16 col 3 → byte col 5
        assert_eq!(idx.from_utf16_col(source, 0, 3), 5);
        // A column inside the character or past the text has no conversion.
        assert_eq!(idx.to_utf16_col(source, 0, 2), 2);
        assert_eq!(idx.to_utf16_col(source, 0, 9), 9);

        // Checked UTF-16 conversion handles surrogate boundaries, EOL, and CRLF.
        assert_eq!(idx.from_utf16_col_checked(source, 0, 0), Some(0));
        assert_eq!(idx.from_utf16_col_checked(source, 0, 1), Some(1));
        assert_eq!(idx.from_utf16_col_checked(source, 0, 2), Some(1)); // inside 😀
        assert_eq!(idx.from_utf16_col_checked(source, 0, 3), Some(5)); // 'b'
        assert_eq!(idx.from_utf16_col_checked(source, 0, 4), Some(6)); // EOL
        assert_eq!(idx.from_utf16_col_checked(source, 0, 5), None); // past EOL
        assert_eq!(idx.from_utf16_col_checked(source, 1, 0), None); // past EOF

        let crlf = "a😀\r\nb";
        let crlf_idx = LineIndex::new(crlf);
        assert_eq!(crlf_idx.from_utf16_col_checked(crlf, 0, 3), Some(5));
        assert_eq!(crlf_idx.from_utf16_col_checked(crlf, 0, 4), None);
    }
}
