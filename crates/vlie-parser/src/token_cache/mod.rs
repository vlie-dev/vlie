// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental re-lexing infrastructure built around immutable token snapshots.
//!
//! [`TokenCache`] maintains an immutable [`TokenSnapshot`] holding the source
//! text, tokens, cumulative byte offsets, lexer diagnostics, and stateful lexer
//! restart checkpoints spaced every [`CHECKPOINT_INTERVAL`] tokens. Every
//! [`TokenCache::edit`] leaves the cache holding tokens, offsets, and lexer
//! diagnostics identical to a fresh lex of the new source.

mod edit;
mod splice;
#[cfg(test)]
mod tests;

pub(crate) use splice::{rebase_diagnostic, shift_size};

use std::ops::Range;
use std::sync::Arc;

use vlie_common::counters::AnalysisPhase;
use vlie_common::{ContentHash, Diagnostic, Language};

use crate::lexer::java::JavaIncrementalLexer;
use crate::lexer::java_cursor::JavaLexerState;
use crate::lexer::kotlin::{KotlinIncrementalLexer, KotlinLexerState};
use crate::lexer::{LexOutput, Token, read_u32};

/// Number of tokens between consecutive stateful lexer checkpoints.
///
/// Spacing checkpoints every 128 tokens bounds the backward scan before an
/// edit while keeping checkpoint storage under 1% of the token stream.
pub const CHECKPOINT_INTERVAL: usize = 128;

/// Format version tag for checkpoints encoded in [`vlie_salsa::TokenCacheSnapshot`].
const CHECKPOINTS_FORMAT_VERSION: u8 = 1;

/// Tag identifying a serialized Java checkpoint state.
const CHECKPOINT_TAG_JAVA: u8 = 0;

/// Tag identifying a serialized Kotlin checkpoint state.
const CHECKPOINT_TAG_KOTLIN: u8 = 1;

/// Complete language-specific lexer restart state captured at a token boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LexerState {
    Java(JavaLexerState),
    Kotlin(KotlinLexerState),
}

impl LexerState {
    pub(super) fn is_restartable(&self) -> bool {
        match self {
            Self::Java(state) => state.is_restartable(),
            Self::Kotlin(_) => true,
        }
    }
}

/// Stateful checkpoint at a token boundary in a [`TokenSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Checkpoint {
    pub(super) token_index: usize,
    pub(super) byte_offset: u32,
    pub(super) state: LexerState,
}

/// The deepest stack of open Kotlin templates a checkpoint keeps.
///
/// A checkpoint holds the whole stack, so without a bound the checkpoints of a
/// file that opens templates without end would take memory in the square of its
/// length. A restart inside a deeper nest starts from the last checkpoint
/// outside it.
pub(super) const MAX_CHECKPOINT_TEMPLATE_DEPTH: usize = 64;

/// A lexer that can stop at any token boundary and start again there.
pub(super) trait RestartableLexer {
    /// Whether the text is read to its end.
    fn is_eof(&self) -> bool;
    /// The offset in the file of the next token.
    fn current_offset(&self) -> u32;
    /// The next token and its offset in the file.
    fn next_token(&mut self) -> Option<(Token, u32)>;
    /// A checkpoint at the next token, the file's `token_index`th, or `None`
    /// where the lexer's state is too large to keep.
    fn checkpoint(&self, token_index: usize) -> Option<Checkpoint>;
    /// The diagnostics of the text read, which ends the file.
    fn finish(self) -> Vec<Diagnostic>;
    /// The diagnostics of the text before `offset`, where the file goes on.
    fn finish_before(self, offset: u32) -> Vec<Diagnostic>;
    /// Count a lex of a whole file that gave `tokens` tokens.
    fn record_run(tokens: u64);
    /// Count a lex of part of a file that gave `tokens` tokens.
    fn record_window(tokens: u64);
}

impl RestartableLexer for JavaIncrementalLexer<'_> {
    fn is_eof(&self) -> bool {
        self.is_eof()
    }
    fn current_offset(&self) -> u32 {
        self.current_offset()
    }
    fn next_token(&mut self) -> Option<(Token, u32)> {
        self.next_token()
    }
    fn checkpoint(&self, token_index: usize) -> Option<Checkpoint> {
        Some(Checkpoint {
            token_index,
            byte_offset: self.current_offset(),
            state: LexerState::Java(self.state()),
        })
    }
    fn finish(self) -> Vec<Diagnostic> {
        self.finish()
    }
    fn finish_before(self, offset: u32) -> Vec<Diagnostic> {
        self.into_diagnostics_before(offset)
    }
    fn record_run(tokens: u64) {
        crate::lexer::java::record_lexed_run(tokens);
    }
    fn record_window(tokens: u64) {
        crate::lexer::java::record_lexed_window(tokens);
    }
}

impl RestartableLexer for KotlinIncrementalLexer<'_> {
    fn is_eof(&self) -> bool {
        self.is_eof()
    }
    fn current_offset(&self) -> u32 {
        self.current_offset()
    }
    fn next_token(&mut self) -> Option<(Token, u32)> {
        self.next_token()
    }
    fn checkpoint(&self, token_index: usize) -> Option<Checkpoint> {
        (self.template_depth() <= MAX_CHECKPOINT_TEMPLATE_DEPTH).then(|| Checkpoint {
            token_index,
            byte_offset: self.current_offset(),
            state: LexerState::Kotlin(self.state()),
        })
    }
    fn finish(self) -> Vec<Diagnostic> {
        self.finish()
    }
    fn finish_before(self, _offset: u32) -> Vec<Diagnostic> {
        self.into_diagnostics_before_eof()
    }
    fn record_run(tokens: u64) {
        crate::lexer::kotlin::record_lexed_run(tokens);
    }
    fn record_window(tokens: u64) {
        crate::lexer::kotlin::record_lexed_window(tokens);
    }
}

/// Lex a whole file with `lexer`, filling the snapshot's parts, and return the
/// lexer's diagnostics.
fn lex_all<L: RestartableLexer>(
    mut lexer: L,
    tokens: &mut Vec<Token>,
    offsets: &mut Vec<u32>,
    checkpoints: &mut Vec<Checkpoint>,
) -> Vec<Diagnostic> {
    vlie_common::phase_spans::phase_span(AnalysisPhase::Lexing, || {
        while !lexer.is_eof() {
            if tokens.len().is_multiple_of(CHECKPOINT_INTERVAL) {
                checkpoints.extend(lexer.checkpoint(tokens.len()));
            }
            let Some((token, offset)) = lexer.next_token() else {
                break;
            };
            tokens.push(token);
            offsets.push(offset);
        }
        L::record_run(tokens.len() as u64);
        lexer.finish()
    })
}

/// Immutable snapshot of a lexed source file, including lexer diagnostics and
/// stateful checkpoints for incremental restart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenSnapshot {
    language: Language,
    source: Arc<str>,
    tokens: Arc<[Token]>,
    offsets: Arc<[u32]>,
    diagnostics: Arc<[Diagnostic]>,
    checkpoints: Arc<[Checkpoint]>,
}

impl TokenSnapshot {
    /// Lex `source` once from scratch for `language` and capture stateful
    /// checkpoints every [`CHECKPOINT_INTERVAL`] tokens.
    ///
    /// Unsupported languages produce an empty snapshot without panicking.
    pub fn lex(language: Language, source: Arc<str>) -> Arc<Self> {
        let mut tokens = Vec::new();
        let mut offsets = Vec::new();
        let mut checkpoints = Vec::new();

        let diagnostics = match language {
            Language::Java => lex_all(
                JavaIncrementalLexer::new_full(&source),
                &mut tokens,
                &mut offsets,
                &mut checkpoints,
            ),
            Language::Kotlin | Language::KotlinScript => lex_all(
                KotlinIncrementalLexer::new_full(&source),
                &mut tokens,
                &mut offsets,
                &mut checkpoints,
            ),
            Language::Unknown | Language::Groovy | Language::Scala | Language::Clojure => {
                Vec::new()
            }
        };

        Arc::new(Self {
            language,
            source,
            tokens: tokens.into(),
            offsets: offsets.into(),
            diagnostics: diagnostics.into(),
            checkpoints: checkpoints.into(),
        })
    }

    /// Construct a snapshot from pre-validated parts produced by incremental
    /// splicing.
    pub(super) fn from_parts(
        language: Language,
        source: Arc<str>,
        tokens: Vec<Token>,
        offsets: Vec<u32>,
        mut diagnostics: Vec<Diagnostic>,
        checkpoints: Vec<Checkpoint>,
    ) -> Arc<Self> {
        debug_assert_eq!(tokens.len(), offsets.len());
        debug_assert!(
            checkpoints.iter().all(|cp| cp.token_index < tokens.len()),
            "checkpoint token_index must point to an existing token"
        );
        if language == Language::Java {
            crate::lexer::java::collapse_chained_malformed_fp(&mut diagnostics);
        }
        Arc::new(Self {
            language,
            source,
            tokens: tokens.into(),
            offsets: offsets.into(),
            diagnostics: diagnostics.into(),
            checkpoints: checkpoints.into(),
        })
    }

    /// Returns the language this snapshot was lexed with.
    pub fn language(&self) -> Language {
        self.language
    }

    /// Returns the source text captured in this snapshot.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Returns the shared source text handle captured in this snapshot.
    pub fn source_arc(&self) -> &Arc<str> {
        &self.source
    }

    /// Returns the cached token slice.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    /// Returns the cumulative byte start offset of every token.
    pub fn offsets(&self) -> &[u32] {
        &self.offsets
    }

    /// Returns the lexer diagnostics captured for this snapshot.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns the number of stateful checkpoints stored in this snapshot.
    pub fn checkpoint_count(&self) -> usize {
        self.checkpoints.len()
    }

    /// Locate the token covering `offset`, returning its index and token.
    pub fn token_at_offset(&self, offset: u32) -> Option<(usize, &Token)> {
        if self.tokens.is_empty() {
            return None;
        }
        let total_len = self.byte_range().end;
        if offset >= total_len {
            return None;
        }
        let idx = self.offsets.partition_point(|&o| o <= offset);
        if idx == 0 {
            return None;
        }
        let token_idx = idx - 1;
        let token_end = self.offsets[token_idx].saturating_add(self.tokens[token_idx].len);
        if offset < token_end {
            Some((token_idx, &self.tokens[token_idx]))
        } else {
            None
        }
    }

    /// Returns the starting byte offset of token `idx`.
    ///
    /// # Panics
    ///
    /// Panics if `idx >= self.tokens().len()`.
    pub fn token_offset(&self, idx: usize) -> u32 {
        self.offsets[idx]
    }

    /// Returns the total byte span `0..total_len` covered by the cached tokens.
    pub fn byte_range(&self) -> Range<u32> {
        let end = self
            .offsets
            .last()
            .copied()
            .unwrap_or(0)
            .saturating_add(self.tokens.last().map_or(0, |t| t.len));
        0..end
    }

    /// Returns the shared token slice handle.
    pub(crate) fn tokens_arc(&self) -> &Arc<[Token]> {
        &self.tokens
    }

    /// Returns the shared cumulative byte start offset slice handle.
    pub(crate) fn offsets_arc(&self) -> &Arc<[u32]> {
        &self.offsets
    }

    /// Returns the shared lexer diagnostics slice handle.
    pub(crate) fn diagnostics_arc(&self) -> &Arc<[Diagnostic]> {
        &self.diagnostics
    }

    /// Convert this snapshot into owned, parser-independent Salsa input data
    /// without copying `source`, `tokens`, `offsets`, or `diagnostics`.
    pub(crate) fn to_salsa_snapshot(
        &self,
        base_content_hash: ContentHash,
        content_hash: ContentHash,
    ) -> Option<vlie_salsa::TokenCacheSnapshot> {
        let checkpoints = encode_checkpoints(&self.checkpoints)?;
        Some(vlie_salsa::TokenCacheSnapshot {
            base_content_hash,
            content_hash,
            language: self.language,
            source: Arc::clone(&self.source),
            tokens: Arc::clone(&self.tokens),
            offsets: Arc::clone(&self.offsets),
            diagnostics: Arc::clone(&self.diagnostics),
            checkpoints,
        })
    }

    /// Reconstruct a validated [`TokenSnapshot`] from owned Salsa input data,
    /// returning `None` if structural or checkpoint invariants do not hold.
    pub(crate) fn from_salsa_snapshot(
        cached: &vlie_salsa::TokenCacheSnapshot,
    ) -> Option<Arc<Self>> {
        if cached.tokens.len() != cached.offsets.len() {
            return None;
        }
        let supported = matches!(
            cached.language,
            Language::Java | Language::Kotlin | Language::KotlinScript
        );
        if supported {
            let expected_len = u32::try_from(cached.source.len()).ok()?;
            if cached.tokens.is_empty() {
                if expected_len != 0 {
                    return None;
                }
            } else {
                if cached.offsets[0] != 0 {
                    return None;
                }
                let last_idx = cached.tokens.len() - 1;
                let total_len =
                    cached.offsets[last_idx].checked_add(cached.tokens[last_idx].len)?;
                if total_len != expected_len {
                    return None;
                }
            }
        } else if !cached.tokens.is_empty() || !cached.diagnostics.is_empty() {
            return None;
        }

        let checkpoints = decode_checkpoints(
            cached.language,
            &cached.checkpoints,
            &cached.tokens,
            &cached.offsets,
        )?;
        Some(Arc::new(Self {
            language: cached.language,
            source: Arc::clone(&cached.source),
            tokens: Arc::clone(&cached.tokens),
            offsets: Arc::clone(&cached.offsets),
            diagnostics: Arc::clone(&cached.diagnostics),
            checkpoints: checkpoints.into(),
        }))
    }

    pub(super) fn checkpoints(&self) -> &[Checkpoint] {
        &self.checkpoints
    }

    /// Return the index in `checkpoints` of the last restartable checkpoint at
    /// or before `token_idx`.
    pub(super) fn find_restartable_checkpoint(&self, token_idx: usize) -> Option<usize> {
        let upper = self
            .checkpoints
            .partition_point(|cp| cp.token_index <= token_idx);
        (0..upper)
            .rev()
            .find(|&i| self.checkpoints[i].state.is_restartable())
    }
}

/// Incremental token cache backed by immutable [`TokenSnapshot`] values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenCache {
    snapshot: Arc<TokenSnapshot>,
}

impl TokenCache {
    /// Lex `source` for `language` and construct a cache holding the resulting
    /// snapshot.
    pub fn new(language: Language, source: Arc<str>) -> Self {
        Self {
            snapshot: TokenSnapshot::lex(language, source),
        }
    }

    /// Wrap an existing immutable [`TokenSnapshot`] in a mutable cache handle.
    pub fn from_snapshot(snapshot: Arc<TokenSnapshot>) -> Self {
        Self { snapshot }
    }

    /// Returns the current immutable [`TokenSnapshot`].
    pub fn snapshot(&self) -> &Arc<TokenSnapshot> {
        &self.snapshot
    }

    /// Returns the cached token slice.
    pub fn tokens(&self) -> &[Token] {
        self.snapshot.tokens()
    }

    /// Returns the cumulative byte start offset of every token.
    pub fn offsets(&self) -> &[u32] {
        self.snapshot.offsets()
    }

    /// Returns the lexer diagnostics for the current source text.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        self.snapshot.diagnostics()
    }

    /// Returns the language of the cached file.
    pub fn language(&self) -> Language {
        self.snapshot.language()
    }

    /// Returns the current source text.
    pub fn source(&self) -> &str {
        self.snapshot.source()
    }

    /// Locate the token covering `offset`, returning its index and token.
    pub fn token_at_offset(&self, offset: u32) -> Option<(usize, &Token)> {
        self.snapshot.token_at_offset(offset)
    }

    /// Returns the starting byte offset of token `idx`.
    ///
    /// # Panics
    ///
    /// Panics if `idx >= self.tokens().len()`.
    pub fn token_offset(&self, idx: usize) -> u32 {
        self.snapshot.token_offset(idx)
    }

    /// Returns the total byte span `0..total_len` covered by the cached tokens.
    pub fn byte_range(&self) -> Range<u32> {
        self.snapshot.byte_range()
    }

    /// Apply `edits` that transform the cached source into `new_source`.
    ///
    /// On every returned [`EditResult`] variant — including
    /// [`EditResult::FallbackFullLex`] — the cache is updated so its source,
    /// tokens, offsets, and lexer diagnostics equal a fresh lex of
    /// `new_source`.
    pub fn edit(&mut self, new_source: Arc<str>, edits: &[Edit]) -> EditResult {
        let (next_snapshot, result) = edit::apply_edit(&self.snapshot, new_source, edits);
        if let Some(snapshot) = next_snapshot {
            self.snapshot = snapshot;
        }
        result
    }
}

/// A single source edit described in both original and post-edit byte
/// coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// Start byte offset in the pre-edit source.
    pub old_start: u32,
    /// Exclusive end byte offset in the pre-edit source.
    pub old_end: u32,
    /// Start byte offset of the replacement in the post-edit source.
    pub new_start: u32,
    /// Byte length of the replacement text in the post-edit source.
    pub new_len: u32,
}

impl Edit {
    /// `edit` on its own, or `None` when its text is too long for an offset.
    pub fn of(edit: &crate::TextEdit) -> Option<Self> {
        let start = u32::from(edit.range.start());
        Some(Self {
            old_start: start,
            old_end: u32::from(edit.range.end()),
            new_start: start,
            new_len: u32::try_from(edit.new_text.len()).ok()?,
        })
    }
}

/// Outcome of applying a batch of [`Edit`] values to a [`TokenCache`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditResult {
    /// The source text was unchanged and the previous snapshot was retained.
    Unchanged,
    /// Non-trivia tokens and lexer diagnostics in the replaced region were
    /// unchanged; the cache holds the updated snapshot. The CST is lossless,
    /// so parsing still runs over the updated tokens.
    Trivial,
    /// Incremental reuse could not be proved (or was disallowed by a guard),
    /// so the file was lexed once from scratch and installed in the cache.
    FallbackFullLex,
    /// Incremental re-lexing replaced the reported old byte range with the new
    /// byte range and spliced the remaining suffix.
    Replaced {
        /// Byte range in the pre-edit source that was replaced.
        old_range: Range<u32>,
        /// Byte range in the post-edit source that replaced it.
        new_range: Range<u32>,
    },
}

/// Lex the `range` slice of `source` as `language`, or return `None` when Vlie
/// has no lexer for `language` or `range` is not a valid UTF-8 subslice.
pub fn token_stream_in_range(
    language: Language,
    source: &str,
    range: Range<usize>,
) -> Option<LexOutput> {
    let input = source.get(range)?;
    match language {
        Language::Java => Some(crate::lexer::java::token_stream(input)),
        Language::Kotlin | Language::KotlinScript => {
            Some(crate::lexer::kotlin::token_stream(input))
        }
        Language::Unknown | Language::Groovy | Language::Scala | Language::Clojure => None,
    }
}

/// Lex an incremental `range` slice of `source` without counting a full-file
/// lex in `FILES_LEXED`.
pub(super) fn lex_slice_in_range(
    language: Language,
    source: &str,
    range: Range<usize>,
) -> Option<LexOutput> {
    let input = source.get(range)?;
    match language {
        Language::Java => Some(crate::lexer::java::lex_slice(input)),
        Language::Kotlin | Language::KotlinScript => Some(crate::lexer::kotlin::lex_slice(input)),
        Language::Unknown | Language::Groovy | Language::Scala | Language::Clojure => None,
    }
}

fn encode_checkpoints(checkpoints: &[Checkpoint]) -> Option<Arc<[u8]>> {
    let mut out = Vec::with_capacity(5 + checkpoints.len() * 16);
    out.push(CHECKPOINTS_FORMAT_VERSION);
    out.extend_from_slice(&u32::try_from(checkpoints.len()).ok()?.to_le_bytes());
    for cp in checkpoints {
        out.extend_from_slice(&u32::try_from(cp.token_index).ok()?.to_le_bytes());
        out.extend_from_slice(&cp.byte_offset.to_le_bytes());
        match &cp.state {
            LexerState::Java(state) => {
                out.push(CHECKPOINT_TAG_JAVA);
                state.encode(&mut out);
            }
            LexerState::Kotlin(state) => {
                out.push(CHECKPOINT_TAG_KOTLIN);
                state.encode(&mut out)?;
            }
        }
    }
    Some(out.into())
}

fn decode_checkpoints(
    language: Language,
    mut bytes: &[u8],
    tokens: &[Token],
    offsets: &[u32],
) -> Option<Vec<Checkpoint>> {
    let (&version, rest) = bytes.split_first()?;
    if version != CHECKPOINTS_FORMAT_VERSION {
        return None;
    }
    bytes = rest;
    let count = read_u32(&mut bytes)? as usize;
    // Each checkpoint takes at least 10 bytes (token_index + byte_offset + tag + state).
    if count > bytes.len() / 10 {
        return None;
    }
    if tokens.is_empty() {
        return (count == 0 && bytes.is_empty()).then(Vec::new);
    }
    if count == 0 {
        return None;
    }

    let mut checkpoints = Vec::with_capacity(count);
    for i in 0..count {
        let token_index = read_u32(&mut bytes)? as usize;
        let byte_offset = read_u32(&mut bytes)?;
        let (&tag, rest) = bytes.split_first()?;
        bytes = rest;
        let state = match (language, tag) {
            (Language::Java, CHECKPOINT_TAG_JAVA) => {
                LexerState::Java(JavaLexerState::decode(&mut bytes)?)
            }
            (Language::Kotlin | Language::KotlinScript, CHECKPOINT_TAG_KOTLIN) => {
                LexerState::Kotlin(KotlinLexerState::decode(&mut bytes)?)
            }
            _ => return None,
        };
        if token_index >= tokens.len() || offsets[token_index] != byte_offset {
            return None;
        }
        if i == 0 {
            if token_index != 0 || byte_offset != 0 {
                return None;
            }
        } else {
            let prev: &Checkpoint = &checkpoints[i - 1];
            if token_index <= prev.token_index || byte_offset <= prev.byte_offset {
                return None;
            }
        }
        checkpoints.push(Checkpoint {
            token_index,
            byte_offset,
            state,
        });
    }

    if !bytes.is_empty() {
        return None;
    }
    Some(checkpoints)
}
