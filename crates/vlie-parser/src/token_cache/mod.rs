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

        let total_tokens = self.tokens.len();
        let affected_start = self.offsets.partition_point(|&o| o < dirty_range.start);
        let affected_end = self
            .offsets
            .partition_point(|&o| o < dirty_range.end)
            .min(total_tokens);

        if is_trivia_only_change(
            &self.tokens[affected_start..affected_end],
            &new_source,
            &combined,
        ) {
            return EditResult::Trivial;
        }

        if self.edit_crosses_string_boundary(dirty_range.clone()) {
            return EditResult::FallbackFullLex;
        }

        if affected_end.saturating_sub(affected_start) > total_tokens / 2 {
            return EditResult::FallbackFullLex;
        }

        if let Some(result) = self.try_single_token_fast_path(&new_source, dirty_range.clone()) {
            return result;
        }

        let result = self.incremental_relex(&new_source, &combined, dirty_range);
        if let EditResult::Replaced { .. } = result {
            self.source = new_source;
        }
        result
    }

    fn try_single_token_fast_path(
        &mut self,
        new_source: &str,
        dirty_range: Range<u32>,
    ) -> Option<EditResult> {
        let start_idx = self.offsets.partition_point(|&o| o < dirty_range.start);
        let end_idx = self
            .offsets
            .partition_point(|&o| o < dirty_range.end)
            .min(self.tokens.len());

        if start_idx >= end_idx || start_idx >= self.tokens.len() {
            return None;
        }

        let token = &self.tokens[start_idx];
        let token_start = self.offsets[start_idx];
        let token_end = token_start + token.len;

        if dirty_range.start >= token_start && dirty_range.end <= token_end {
            let new_content = &new_source[dirty_range.start as usize..dirty_range.end as usize];
            let single_result = token_stream_in_range(
                self.language,
                new_source,
                dirty_range.start as usize..dirty_range.end as usize,
            )?;

            if single_result.tokens.len() == 1 {
                let new_token = &single_result.tokens[0];
                if new_token.kind == token.kind {
                    let delta = new_token.len as i32 - token.len as i32;
                    for i in start_idx..self.tokens.len() {
                        self.offsets[i] = (self.offsets[i] as i32 + delta) as u32;
                    }
                    self.tokens[start_idx] = *new_token;
                    return Some(EditResult::Replaced {
                        old_range: dirty_range.clone(),
                        new_range: dirty_range,
                    });
                }
            }

            if new_content.is_empty()
                && token.kind.is_trivia()
                && single_result.tokens.iter().all(|t| t.kind.is_trivia())
            {
                return Some(EditResult::Trivial);
            }
        }

        None
    }

    fn incremental_relex(
        &mut self,
        new_source: &str,
        combined: &[Edit],
        dirty_range: Range<u32>,
    ) -> EditResult {
        let checkpoint_idx =
            self.find_nearest_checkpoint(self.offsets.partition_point(|&o| o < dirty_range.start));
        let checkpoint = &self.checkpoints[checkpoint_idx];
        let prefix_end = checkpoint.token_index;

        let prefix_tokens = self.tokens[..prefix_end].to_vec();
        let prefix_offsets = self.offsets[..prefix_end].to_vec();

        let old_dirty_start = dirty_range.start;
        let new_dirty_start = combined[0].new_start;
        let dirty_len = dirty_range.len() as u32;
        let delta = new_dirty_start as i64 - old_dirty_start as i64;

        let suffix_start_idx = self
            .offsets
            .partition_point(|&o| o <= dirty_range.end)
            .min(self.tokens.len());
        let suffix_tokens = self.tokens[suffix_start_idx..].to_vec();

        let Some(relex_result) = token_stream_in_range(
            self.language,
            new_source,
            new_dirty_start as usize..(new_dirty_start + dirty_len) as usize,
        ) else {
            return EditResult::FallbackFullLex;
        };

        let old_dirty_tokens = &self.tokens[prefix_end..suffix_start_idx];
        let resync_idx = find_resync_point(old_dirty_tokens, &relex_result.tokens);

        let mut new_tokens = prefix_tokens;
        let mut new_offsets = prefix_offsets;

        let mut offset = new_offsets.last().copied().unwrap_or(0);

        for tok in relex_result.tokens.iter().take(resync_idx) {
            new_offsets.push(offset);
            new_tokens.push(*tok);
            offset += tok.len;
        }

        let remaining_old = &old_dirty_tokens[resync_idx..];
        let old_dirty_end = self.offsets[prefix_end + resync_idx];

        for tok in remaining_old.iter() {
            new_offsets.push(offset);
            new_tokens.push(*tok);
            offset += tok.len;
        }

        offset = old_dirty_end + delta as u32;

        for tok in suffix_tokens.iter() {
            new_offsets.push(offset);
            new_tokens.push(*tok);
            offset += tok.len;
        }

        self.tokens = new_tokens;
        self.offsets = new_offsets;
        self.rebuild_checkpoints();

        EditResult::Replaced {
            old_range: dirty_range,
            new_range: new_dirty_start..new_dirty_start + dirty_len,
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

fn find_resync_point(old_tokens: &[Token], new_tokens: &[Token]) -> usize {
    for i in 0.. {
        if i >= old_tokens.len() || i >= new_tokens.len() {
            return i;
        }
        if old_tokens[i].kind != new_tokens[i].kind {
            return i;
        }
    }
    old_tokens.len().min(new_tokens.len())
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

fn is_trivia_only_change(_tokens: &[Token], _new_source: &str, _edits: &[Edit]) -> bool {
    for tok in _tokens {
        if !tok.kind.is_trivia() {
            return false;
        }
    }
    true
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
