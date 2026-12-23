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

    pub fn edit(&mut self, new_source: Arc<str>, edits: &[Edit]) -> EditResult {
        if edits.is_empty() {
            return EditResult::Unchanged;
        }

        let combined = combine_edits(edits);
        let dirty_range = compute_dirty_range(&combined, new_source.len());

        if self.edit_crosses_string_boundary(dirty_range.clone()) {
            return EditResult::FallbackFullLex;
        }

        if let Some(result) = self.try_single_token_fast_path(&new_source, &combined) {
            self.source = new_source;
            return result;
        }

        let total_tokens = self.tokens.len();
        let affected_start = self.offsets.partition_point(|&o| o < dirty_range.start);
        let affected_end = self
            .offsets
            .partition_point(|&o| o < dirty_range.end)
            .min(total_tokens);
        if affected_end.saturating_sub(affected_start) > total_tokens / 2 {
            return EditResult::FallbackFullLex;
        }

        let result = self.incremental_relex(&new_source, &combined, dirty_range);
        if let EditResult::Replaced { .. } = result {
            self.source = new_source;
        }
        result
    }

    /// Re-lex the one cached token that contains a single edit, using the
    /// token's span in `new_source`. When that span still lexes to one token
    /// of the same kind, the token is updated in place and later offsets are
    /// shifted; the result is `Trivial` for a trivia token and `Replaced`
    /// otherwise. Returns `None` when the edit needs a wider re-lex.
    fn try_single_token_fast_path(
        &mut self,
        new_source: &str,
        combined: &[Edit],
    ) -> Option<EditResult> {
        let [edit] = combined else {
            return None;
        };
        let idx = self
            .offsets
            .partition_point(|&o| o <= edit.old_start)
            .checked_sub(1)?;
        let token = self.tokens[idx];
        let token_start = self.offsets[idx];
        let token_end = token_start + token.len;
        if edit.old_end > token_end {
            return None;
        }

        let new_end = i64::from(token_end) + i64::from(edit.new_len)
            - i64::from(edit.old_end - edit.old_start);
        let new_start =
            i64::from(token_start) + i64::from(edit.new_start) - i64::from(edit.old_start);
        let new_end = usize::try_from(new_end).ok()?;
        let new_start = usize::try_from(new_start).ok()?;
        if new_start > new_end || new_end > new_source.len() {
            return None;
        }
        let lexed = token_stream_in_range(self.language, new_source, new_start..new_end)?;
        let [new_token] = lexed.tokens.as_slice() else {
            return None;
        };
        if new_token.kind != token.kind || new_token.len as usize != new_end - new_start {
            return None;
        }

        let delta = i64::from(new_token.len) - i64::from(token.len);
        for offset in &mut self.offsets[idx + 1..] {
            *offset = (i64::from(*offset) + delta) as u32;
        }
        self.tokens[idx] = *new_token;
        Some(if token.kind.is_trivia() {
            EditResult::Trivial
        } else {
            EditResult::Replaced {
                old_range: token_start..token_end,
                new_range: new_start as u32..new_end as u32,
            }
        })
    }

    /// Re-lex a token-aligned window that starts at the nearest checkpoint
    /// before the edit and ends one token past it, then splice the window's
    /// tokens into the cache and shift later offsets by the edit's length
    /// change. The window reaches one token to each side of the edit so a
    /// merge or split with a neighbor is lexed together. Falls back to a full
    /// re-lex when the window is not safe to lex in isolation.
    fn incremental_relex(
        &mut self,
        new_source: &str,
        combined: &[Edit],
        dirty_range: Range<u32>,
    ) -> EditResult {
        let Some(last) = combined.last() else {
            return EditResult::Unchanged;
        };
        let new_end_of_edits = last.new_start + last.new_len;
        let delta = i64::from(new_end_of_edits) - i64::from(last.old_end);

        let edit_idx = self.offsets.partition_point(|&o| o <= dirty_range.start);
        let window_start =
            self.checkpoints[self.find_nearest_checkpoint(edit_idx.saturating_sub(1))].token_index;
        let window_end =
            (self.offsets.partition_point(|&o| o < dirty_range.end) + 1).min(self.tokens.len());
        if window_start >= window_end {
            return EditResult::FallbackFullLex;
        }
        if self.tokens[window_start..window_end]
            .iter()
            .any(|t| is_stateful_token(t.kind))
        {
            return EditResult::FallbackFullLex;
        }

        let old_window_start = self.offsets[window_start];
        let old_window_end = self.offsets[window_end - 1] + self.tokens[window_end - 1].len;
        // The window starts at or before the first edit, so its start is unchanged.
        let new_window_start = i64::from(old_window_start);
        let new_window_end = i64::from(old_window_end) + delta;
        let (Ok(new_start), Ok(new_end)) = (
            usize::try_from(new_window_start),
            usize::try_from(new_window_end),
        ) else {
            return EditResult::FallbackFullLex;
        };
        if new_start > new_end || new_end > new_source.len() {
            return EditResult::FallbackFullLex;
        }

        let Some(relexed) = token_stream_in_range(self.language, new_source, new_start..new_end)
        else {
            return EditResult::FallbackFullLex;
        };
        if !relexed.diagnostics.is_empty()
            || relexed.tokens.iter().any(|t| is_stateful_token(t.kind))
        {
            return EditResult::FallbackFullLex;
        }

        let mut offset = old_window_start;
        let mut new_offsets = Vec::with_capacity(relexed.tokens.len());
        for token in &relexed.tokens {
            new_offsets.push(offset);
            offset += token.len;
        }
        for later in &mut self.offsets[window_end..] {
            *later = (i64::from(*later) + delta) as u32;
        }
        self.tokens
            .splice(window_start..window_end, relexed.tokens.iter().copied());
        self.offsets.splice(window_start..window_end, new_offsets);
        self.rebuild_checkpoints();

        EditResult::Replaced {
            old_range: old_window_start..old_window_end,
            new_range: new_start as u32..new_end as u32,
        }
    }

    fn edit_crosses_string_boundary(&self, range: Range<u32>) -> bool {
        for i in 0..self.tokens.len() {
            let tok_start = self.offsets[i];
            let tok_end = tok_start + self.tokens[i].len;
            if tok_end <= range.start || tok_start >= range.end {
                continue;
            }
            match self.tokens[i].kind {
                SyntaxKind::STRING_LITERAL
                | SyntaxKind::TEXT_BLOCK
                | SyntaxKind::STRING_TEMPLATE_START
                | SyntaxKind::STRING_TEMPLATE_END
                | SyntaxKind::STRING_REF
                | SyntaxKind::TEMPLATE_ENTRY_START
                | SyntaxKind::TEMPLATE_ENTRY_END => {
                    let crossed_start = range.start >= tok_start && range.start < tok_end;
                    let crossed_end = range.end > tok_start && range.end <= tok_end;
                    if crossed_start || crossed_end {
                        return true;
                    }
                }
                _ => {}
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
        let current_end = current.new_start + current.new_len;
        if edit.old_start <= current_end {
            current.new_len = (current_end.max(edit.new_start + edit.new_len)) - current.new_start;
            current.new_start = current.new_start.min(edit.new_start);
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
