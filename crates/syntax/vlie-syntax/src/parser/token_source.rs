// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filtered view of lexer output for the parser.

use std::borrow::Cow;
use std::cell::OnceCell;

use rustc_hash::FxHashMap;
use vlie_syntax_kind::SyntaxKind;

use vlie_lexing::lexer::{Lexed, Token, token_offsets};

thread_local! {
    static KIND_READS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Count actual token-kind reads performed by parsing on this thread while
/// `parse` runs. Nested measurements contribute to the enclosing one.
pub fn measure_kind_reads<T>(parse: impl FnOnce() -> T) -> (T, usize) {
    struct Measurement(Option<usize>);
    impl Drop for Measurement {
        fn drop(&mut self) {
            KIND_READS.with(|reads| {
                let inner = reads.get().unwrap_or_default();
                reads.set(self.0.map(|outer| outer.saturating_add(inner)));
            });
        }
    }
    let measurement = Measurement(KIND_READS.replace(Some(0)));
    let result = parse();
    let reads = KIND_READS.get().unwrap_or_default();
    drop(measurement);
    (result, reads)
}

/// The position of the closing bracket of each opening one, by its position.
#[derive(Default)]
struct Closers {
    parens: FxHashMap<u32, u32>,
    braces: FxHashMap<u32, u32>,
}

/// Provides a filtered view of lexer tokens, exposing only meaningful
/// (non-trivia) tokens to the parser while tracking raw positions.
pub struct TokenSource<'t> {
    /// All tokens from the lexer (including trivia).
    raw: &'t [Token],
    /// Source text.
    source: &'t str,
    /// Indices into `raw` for meaningful (non-trivia) tokens.
    meaningful: Vec<u32>,
    /// Effective end of the meaningful stream, including any recovery boundary.
    end: usize,
    /// Cumulative byte offsets for each raw token start.
    offsets: Cow<'t, [u32]>,
    /// What closes each `(` and each `{`, found in one pass on first use.
    closers: OnceCell<Closers>,
}

impl<'t> TokenSource<'t> {
    /// Create a new token source from raw lexer tokens and source text.
    pub fn new(raw: &'t [Token], source: &'t str) -> Self {
        Self::with_offsets(raw, Cow::Owned(token_offsets(raw)), source)
    }

    /// Create a token source over the lex of `source`, borrowing its offsets.
    pub fn from_lexed(lexed: &'t Lexed, source: &'t str) -> Self {
        Self::with_offsets(&lexed.tokens, Cow::Borrowed(&lexed.offsets), source)
    }

    fn with_offsets(raw: &'t [Token], offsets: Cow<'t, [u32]>, source: &'t str) -> Self {
        let mut meaningful = Vec::new();
        for (i, tok) in raw.iter().enumerate() {
            if !tok.kind.is_trivia() {
                meaningful.push(i as u32);
            }
        }
        TokenSource {
            raw,
            source,
            end: meaningful.len(),
            meaningful,
            offsets,
            closers: OnceCell::new(),
        }
    }

    /// Position of the meaningful `)` that closes the `(` at `pos`, `None`
    /// when none does before the end. Brackets of other kinds don't take part.
    ///
    /// Lookahead asks this for each annotation it passes, and annotations
    /// nest, so the answers come from one pass over the file.
    pub(crate) fn closing_paren(&self, pos: usize) -> Option<usize> {
        self.closer(&self.closers().parens, pos)
    }

    /// Like [`Self::closing_paren`], for the `}` of a `{`.
    pub(crate) fn closing_brace(&self, pos: usize) -> Option<usize> {
        self.closer(&self.closers().braces, pos)
    }

    fn closer(&self, closers: &FxHashMap<u32, u32>, pos: usize) -> Option<usize> {
        let close = *closers.get(&u32::try_from(pos).ok()?)? as usize;
        (close < self.end).then_some(close)
    }

    fn closers(&self) -> &Closers {
        self.closers.get_or_init(|| {
            let mut closers = Closers::default();
            let mut parens = Vec::new();
            let mut braces = Vec::new();
            for (position, &raw) in (0u32..).zip(&self.meaningful) {
                let (open, closed) = match self.raw[raw as usize].kind {
                    SyntaxKind::L_PAREN => {
                        parens.push(position);
                        continue;
                    }
                    SyntaxKind::L_BRACE => {
                        braces.push(position);
                        continue;
                    }
                    SyntaxKind::R_PAREN => (parens.pop(), &mut closers.parens),
                    SyntaxKind::R_BRACE => (braces.pop(), &mut closers.braces),
                    _ => continue,
                };
                if let Some(open) = open {
                    closed.insert(open, position);
                }
            }
            closers
        })
    }

    /// Position after the last token the parser sees.
    pub(crate) fn end(&self) -> usize {
        self.end
    }

    /// Kind of the meaningful token at `pos`. Returns EOF if past end.
    #[inline]
    pub(crate) fn kind_at(&self, pos: usize) -> SyntaxKind {
        KIND_READS.with(|reads| {
            if let Some(count) = reads.get() {
                reads.set(Some(count.saturating_add(1)));
            }
        });
        if pos >= self.end {
            return SyntaxKind::EOF;
        }
        self.raw[self.meaningful[pos] as usize].kind
    }

    /// Text of the meaningful token at `pos`.
    pub(crate) fn text_at(&self, pos: usize) -> &'t str {
        if pos >= self.end {
            return "";
        }
        let raw_idx = self.meaningful[pos] as usize;
        let start = self.offsets[raw_idx] as usize;
        let end = start + self.raw[raw_idx].len as usize;
        &self.source[start..end]
    }

    /// Replace the end of the parser's view and return the previous end.
    /// Raw token ranges stay available for diagnostics.
    pub(super) fn set_end(&mut self, end: usize) -> usize {
        std::mem::replace(&mut self.end, end)
    }

    /// Whether this position is hidden by a temporary recovery boundary.
    pub fn is_at_recovery_end(&self, pos: usize) -> bool {
        pos >= self.end && self.end < self.meaningful.len()
    }

    /// Number of meaningful tokens in the full stream, including tokens
    /// beyond a temporary recovery boundary.
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.meaningful.len()
    }

    /// Raw index for meaningful token at `pos`.
    #[inline]
    pub(crate) fn raw_index(&self, pos: usize) -> usize {
        if pos >= self.meaningful.len() {
            return self.raw.len();
        }
        self.meaningful[pos] as usize
    }

    /// Byte range of the meaningful token at `pos`, or `None` past the end.
    pub(crate) fn range_at(&self, pos: usize) -> Option<(u32, u32)> {
        let raw_idx = *self.meaningful.get(pos)? as usize;
        let start = self.offsets[raw_idx];
        Some((start, start + self.raw[raw_idx].len))
    }

    /// Check if there is any trivia (whitespace, comments, newlines) between
    /// meaningful tokens at `pos` and `pos+1`. Returns `true` when they are
    /// adjacent in the raw stream with no trivia in between.
    pub(crate) fn adjacent(&self, pos: usize) -> bool {
        if pos + 1 >= self.meaningful.len() {
            return false;
        }
        let curr_raw = self.meaningful[pos] as usize;
        let next_raw = self.meaningful[pos + 1] as usize;
        next_raw == curr_raw + 1
    }

    /// Whether a line ends between the meaningful tokens at `pos-1` and `pos`.
    /// Used by the Kotlin parser. The line end is a `NEWLINE` token, or the
    /// `STRING_TEMPLATE_END` of a string that its line leaves unclosed.
    pub(crate) fn has_newline_before(&self, pos: usize) -> bool {
        if pos == 0 || pos >= self.meaningful.len() {
            return false;
        }
        let prev_raw = self.meaningful[pos - 1] as usize;
        let curr_raw = self.meaningful[pos] as usize;
        let unclosed_string = self.raw[prev_raw].kind == SyntaxKind::STRING_TEMPLATE_END
            && self.source[..self.offsets[prev_raw + 1] as usize].ends_with(['\n', '\r']);
        unclosed_string
            || self.raw[prev_raw + 1..curr_raw]
                .iter()
                .any(|token| token.kind == SyntaxKind::NEWLINE)
    }

    /// Total number of raw tokens.
    #[inline]
    pub(crate) fn raw_len(&self) -> usize {
        self.raw.len()
    }

    /// Kind of a raw token at the given raw index.
    #[inline]
    pub(crate) fn raw_kind(&self, raw_idx: usize) -> SyntaxKind {
        if raw_idx >= self.raw.len() {
            SyntaxKind::EOF
        } else {
            self.raw[raw_idx].kind
        }
    }

    /// Text of a raw token at the given raw index.
    pub(crate) fn raw_text(&self, raw_idx: usize) -> &'t str {
        if raw_idx >= self.raw.len() {
            return "";
        }
        let start = self.offsets[raw_idx] as usize;
        let end = start + self.raw[raw_idx].len as usize;
        &self.source[start..end]
    }

    /// Byte offset of a raw token at the given raw index, or the end of the
    /// token stream when `raw_idx >= self.raw.len()`.
    #[inline]
    pub(crate) fn raw_offset(&self, raw_idx: usize) -> u32 {
        if let Some(&offset) = self.offsets.get(raw_idx) {
            offset
        } else {
            self.raw.last().map_or(0, |last| {
                self.offsets[self.raw.len() - 1].saturating_add(last.len)
            })
        }
    }
}
