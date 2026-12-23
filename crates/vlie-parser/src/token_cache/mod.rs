// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental re-lexing infrastructure with TokenCache.
//!
//! Provides fast-path re-lexing for edited file regions using checkpoints
//! and token-level short-circuit for trivia-only edits.

use std::ops::Range;
use std::sync::Arc;

use vlie_common::{Language, SyntaxKind};

use crate::lexer::{LexOutput, Token};

pub const CHECKPOINT_INTERVAL: usize = 128;

#[derive(Debug, Clone)]
struct Checkpoint {
    token_index: usize,
}

pub struct TokenCache {
    tokens: Vec<Token>,
    offsets: Vec<u32>,
    checkpoints: Vec<Checkpoint>,
    language: Language,
    source: Arc<str>,
}

impl TokenCache {
    pub fn new(
        language: Language,
        source: Arc<str>,
        tokens: Vec<Token>,
        offsets: Vec<u32>,
    ) -> Self {
        let mut checkpoints = Vec::new();
        let step = CHECKPOINT_INTERVAL.min(tokens.len().max(1));
        for (i, _) in tokens.iter().enumerate().step_by(step) {
            checkpoints.push(Checkpoint { token_index: i });
        }

        Self {
            tokens,
            offsets,
            checkpoints,
            language,
            source,
        }
    }

    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    pub fn offsets(&self) -> &[u32] {
        &self.offsets
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn token_at_offset(&self, offset: u32) -> Option<(usize, &Token)> {
        if self.tokens.is_empty() {
            return None;
        }
        let total_len = self
            .offsets
            .last()
            .copied()
            .unwrap_or(0)
            .saturating_add(self.tokens.last().map(|t| t.len).unwrap_or(0));
        if offset >= total_len {
            return None;
        }
        let idx = self.offsets.partition_point(|&o| o <= offset);
        if idx == 0 {
            return None;
        }
        let token_idx = idx - 1;
        let token_end = self.offsets[token_idx] + self.tokens[token_idx].len;
        if offset < token_end {
            Some((token_idx, &self.tokens[token_idx]))
        } else {
            None
        }
    }

    pub fn token_offset(&self, idx: usize) -> u32 {
        self.offsets[idx]
    }

    pub fn byte_range(&self) -> Range<u32> {
        let end = self
            .offsets
            .last()
            .copied()
            .unwrap_or(0)
            .saturating_add(self.tokens.last().map(|t| t.len).unwrap_or(0));
        0..end
    }

    /// Apply `edits`, which turn the cached source into `new_source`.
    ///
    /// On every result other than `FallbackFullLex`, the cache holds the new
    /// source and the tokens and offsets of a fresh lex of that source. After
    /// `FallbackFullLex` the cache is unchanged and the caller must rebuild it
    /// with a full lex.
    pub fn edit(&mut self, new_source: Arc<str>, edits: &[Edit]) -> EditResult {
        if edits.is_empty() {
            return EditResult::Unchanged;
        }

        let combined = combine_edits(edits);
        let [edit] = combined.as_slice() else {
            return EditResult::FallbackFullLex;
        };
        if self.tokens.is_empty() {
            return EditResult::FallbackFullLex;
        }
        let dirty_range = compute_dirty_range(&combined, new_source.len());

        if self.edit_crosses_string_boundary(dirty_range.clone()) {
            return EditResult::FallbackFullLex;
        }

        let total_tokens = self.tokens.len();
        let affected_start = self.offsets.partition_point(|&o| o < dirty_range.start);
        let affected_end = self
            .offsets
            .partition_point(|&o| o < dirty_range.end)
            .min(total_tokens);
        let affected = affected_end.saturating_sub(affected_start);
        if affected > 1 && affected > total_tokens / 2 {
            return EditResult::FallbackFullLex;
        }

        match self.relex_window(&new_source, edit) {
            Some(result) => {
                self.source = new_source;
                result
            }
            None => EditResult::FallbackFullLex,
        }
    }

    /// Re-lex a token-aligned window around `edit` and splice it in.
    ///
    /// The window starts at the checkpoint at or before the token preceding
    /// the edited one, so a merge with the left neighbor is lexed together. It
    /// ends a few tokens past the edit, and is spliced only after the re-lexed
    /// tokens resynchronize with two consecutive old tokens at their shifted
    /// offsets (or the window reaches the end of the file). Returns `None`,
    /// leaving the cache untouched, when that cannot be proven: the edit does
    /// not describe `new_source`, the window holds string or template state,
    /// the lexer reports a diagnostic, or the tokens do not resynchronize.
    fn relex_window(&mut self, new_source: &str, edit: &Edit) -> Option<EditResult> {
        const LOOKAHEAD: usize = 4;

        let total = self.tokens.len();
        let old_len = self.byte_range().end;
        let removed = i64::from(edit.old_end.checked_sub(edit.old_start)?);
        let delta = i64::from(edit.new_len) - removed;
        let new_len = u32::try_from(new_source.len()).ok()?;
        if edit.old_end > old_len
            || i64::from(new_len) != i64::from(old_len) + delta
            || u64::from(edit.new_start) + u64::from(edit.new_len) > u64::from(new_len)
        {
            return None;
        }

        let first = self
            .offsets
            .partition_point(|&o| o <= edit.old_start)
            .saturating_sub(1);
        let window_start =
            self.checkpoints[self.find_nearest_checkpoint(first.saturating_sub(1))].token_index;
        let first_unaffected = self.offsets.partition_point(|&o| o < edit.old_end);
        let hi = (first_unaffected + LOOKAHEAD).min(total);
        if window_start >= hi {
            return None;
        }
        if self.tokens[..window_start]
            .iter()
            .map(|t| t.kind)
            .fold(0i32, |depth, kind| match kind {
                SyntaxKind::TEMPLATE_ENTRY_START => depth + 1,
                SyntaxKind::TEMPLATE_ENTRY_END => depth - 1,
                _ => depth,
            })
            != 0
            || self.tokens[window_start..hi]
                .iter()
                .any(|t| is_stateful_token(t.kind))
        {
            return None;
        }

        let start = self.offsets[window_start];
        let old_hi_end = self.offsets[hi - 1] + self.tokens[hi - 1].len;
        let new_hi_end = u32::try_from(i64::from(old_hi_end) + delta).ok()?;
        let relexed = token_stream_in_range(
            self.language,
            new_source,
            start as usize..new_hi_end as usize,
        )?;
        if !relexed.diagnostics.is_empty()
            || relexed.tokens.iter().any(|t| is_stateful_token(t.kind))
        {
            return None;
        }

        let mut new_tokens = relexed.tokens;
        let (splice_end, new_count) = if hi == total {
            (total, new_tokens.len())
        } else {
            // The last token ends at the cut and may be truncated.
            new_tokens.pop();
            self.resync(&new_tokens, start, first_unaffected, hi, delta)?
        };

        let old_nontrivia = self.tokens[window_start..splice_end]
            .iter()
            .filter(|t| !t.kind.is_trivia());
        let new_nontrivia = new_tokens[..new_count]
            .iter()
            .filter(|t| !t.kind.is_trivia());
        let trivial = old_nontrivia.eq(new_nontrivia);

        let old_end = self.offsets.get(splice_end).copied().unwrap_or(old_len);
        let new_end = u32::try_from(i64::from(old_end) + delta).ok()?;
        let mut new_offsets = Vec::with_capacity(new_count);
        let mut offset = start;
        for token in &new_tokens[..new_count] {
            new_offsets.push(offset);
            offset += token.len;
        }
        for later in &mut self.offsets[splice_end..] {
            // Shifted offsets stay below `new_len`, which fits in `u32`.
            *later = (i64::from(*later) + delta) as u32;
        }
        self.tokens
            .splice(window_start..splice_end, new_tokens.drain(..new_count));
        self.offsets.splice(window_start..splice_end, new_offsets);
        self.rebuild_checkpoints();

        Some(if trivial {
            EditResult::Trivial
        } else {
            EditResult::Replaced {
                old_range: start..old_end,
                new_range: start..new_end,
            }
        })
    }

    /// Find the first re-lexed token `p` that, with its successor, equals the
    /// old tokens `j` and `j + 1` (with `first_unaffected <= j`, `j + 1 < hi`)
    /// at their offsets shifted by `delta`. Returns `(j, p)`.
    fn resync(
        &self,
        new_tokens: &[Token],
        start: u32,
        first_unaffected: usize,
        hi: usize,
        delta: i64,
    ) -> Option<(usize, usize)> {
        let mut offset = start;
        for (p, token) in new_tokens.iter().enumerate() {
            for j in first_unaffected..hi.saturating_sub(1) {
                if i64::from(self.offsets[j]) + delta == i64::from(offset)
                    && self.tokens[j] == *token
                    && new_tokens.get(p + 1) == Some(&self.tokens[j + 1])
                {
                    return Some((j, p));
                }
            }
            offset += token.len;
        }
        None
    }

    fn edit_crosses_string_boundary(&self, range: Range<u32>) -> bool {
        for i in 0..self.tokens.len() {
            let tok_start = self.offsets[i];
            let tok_end = tok_start + self.tokens[i].len;
            if tok_end <= range.start || tok_start >= range.end {
                continue;
            }
            if is_stateful_token(self.tokens[i].kind) {
                let crossed_start = range.start >= tok_start && range.start < tok_end;
                let crossed_end = range.end > tok_start && range.end <= tok_end;
                if crossed_start || crossed_end {
                    return true;
                }
            }
        }
        false
    }

    fn find_nearest_checkpoint(&self, token_idx: usize) -> usize {
        self.checkpoints
            .iter()
            .enumerate()
            .rev()
            .find(|(_, cp)| cp.token_index <= token_idx)
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    fn rebuild_checkpoints(&mut self) {
        self.checkpoints.clear();
        let step = CHECKPOINT_INTERVAL.min(self.tokens.len().max(1));
        for (i, _) in self.tokens.iter().enumerate().step_by(step) {
            self.checkpoints.push(Checkpoint { token_index: i });
        }
    }
}

/// Token kinds whose lexing depends on state outside the token itself.
fn is_stateful_token(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::STRING_TEMPLATE_START
            | SyntaxKind::STRING_TEMPLATE_END
            | SyntaxKind::STRING_REF
            | SyntaxKind::TEMPLATE_ENTRY_START
            | SyntaxKind::TEMPLATE_ENTRY_END
    )
}

#[derive(Debug, Clone)]
pub struct Edit {
    pub old_start: u32,
    pub old_end: u32,
    pub new_start: u32,
    pub new_len: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditResult {
    Unchanged,
    Trivial,
    FallbackFullLex,
    Replaced {
        old_range: Range<u32>,
        new_range: Range<u32>,
    },
}

fn combine_edits(edits: &[Edit]) -> Vec<Edit> {
    if edits.is_empty() {
        return Vec::new();
    }
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| e.old_start);
    let mut combined = Vec::new();
    let mut current = sorted[0].clone();

    for edit in sorted.iter().skip(1) {
        if edit.old_start <= current.old_end {
            let new_end = (current.new_start + current.new_len).max(edit.new_start + edit.new_len);
            current.new_start = current.new_start.min(edit.new_start);
            current.new_len = new_end - current.new_start;
            current.old_end = current.old_end.max(edit.old_end);
            continue;
        }
        combined.push(current);
        current = edit.clone();
    }
    combined.push(current);
    combined
}

fn compute_dirty_range(edits: &[Edit], _new_len: usize) -> Range<u32> {
    if edits.is_empty() {
        return 0..0;
    }
    let first = &edits[0];
    let last = &edits[edits.len() - 1];
    first.old_start..last.old_end
}

/// Lex the `range` slice of `source` as `language`, or return `None` when Vlie
/// has no lexer for `language`.
pub fn token_stream_in_range(
    language: Language,
    source: &str,
    range: Range<usize>,
) -> Option<LexOutput> {
    let input = &source[range];
    match language {
        Language::Java => Some(crate::lexer::java::token_stream(input)),
        Language::Kotlin | Language::KotlinScript => {
            Some(crate::lexer::kotlin::token_stream(input))
        }
        Language::Unknown | Language::Groovy | Language::Scala | Language::Clojure => None,
    }
}

#[cfg(test)]
mod tests;
