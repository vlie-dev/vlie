// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Stateful checkpoint restart, language-specific resynchronization, and
//! suffix splicing for `TokenCache`.

use std::sync::Arc;

use vlie_common::counters::AnalysisPhase;
use vlie_common::{Diagnostic, Language, SyntaxKind};

use crate::lexer::Token;
use crate::lexer::java::JavaIncrementalLexer;
use crate::lexer::java_cursor::JavaLexerState;
use crate::lexer::kotlin::{KotlinIncrementalLexer, KotlinLexerState, KotlinStateTracker};

use super::edit::{NormalizedEdit, has_unbounded_lookahead_diag_before};
use super::{CHECKPOINT_INTERVAL, Checkpoint, EditResult, LexerState, TokenSnapshot};

/// Maximum number of new or displaced tokens past the end of an edit before
/// falling back to a full lex of the file.
///
/// Bounding both newly lexed and displaced old tokens keeps worst-case
/// incremental splice work proportional to a small window.
pub(super) const MAX_RESYNC_TOKENS: usize = 256;

/// Minimum token spacing kept between adjacent rebased checkpoints when
/// splicing, preventing dense checkpoint clusters after repeated deletions.
const MIN_CHECKPOINT_SPACING: usize = CHECKPOINT_INTERVAL / 2;

/// Output of an incremental re-lex pass from a restart checkpoint.
struct RelexOutput {
    tokens: Vec<Token>,
    offsets: Vec<u32>,
    checkpoints: Vec<Checkpoint>,
    diagnostics: Vec<Diagnostic>,
    synced_old_idx: Option<usize>,
}

/// Restart from a stateful checkpoint strictly before the affected boundary,
/// re-lex incrementally, and splice the old suffix only where mapped bytes,
/// token boundaries, and complete lexer state all match.
pub(super) fn incremental_relex_and_splice(
    snapshot: &Arc<TokenSnapshot>,
    new_source: &Arc<str>,
    edit: NormalizedEdit,
) -> Option<(Arc<TokenSnapshot>, EditResult)> {
    let language = snapshot.language();
    let restart_cp_idx = choose_restart_checkpoint(snapshot, edit)?;
    let restart_cp = &snapshot.checkpoints()[restart_cp_idx];
    let restart_byte = restart_cp.byte_offset;

    if has_unbounded_lookahead_diag_before(snapshot, restart_byte) {
        return None;
    }

    let tail = new_source.get(restart_byte as usize..)?;
    let initial_old_cursor = snapshot.offsets().partition_point(|&o| o < edit.old_end);

    let relex = match (&restart_cp.state, language) {
        (LexerState::Java(start_state), Language::Java) => relex_java(
            snapshot,
            tail,
            restart_cp.token_index,
            restart_byte,
            *start_state,
            initial_old_cursor,
            edit,
        )?,
        (LexerState::Kotlin(start_state), Language::Kotlin | Language::KotlinScript) => {
            relex_kotlin(
                snapshot,
                tail,
                restart_cp.token_index,
                restart_byte,
                start_state,
                initial_old_cursor,
                edit,
            )?
        }
        _ => return None,
    };

    splice_snapshot(snapshot, new_source, restart_cp_idx, edit, relex)
}

/// Choose the last restartable checkpoint at or before two tokens preceding
/// `edit.old_start` (walking past contiguous Kotlin `$` `ERROR` runs).
fn choose_restart_checkpoint(snapshot: &TokenSnapshot, edit: NormalizedEdit) -> Option<usize> {
    let old_tokens = snapshot.tokens();
    let old_offsets = snapshot.offsets();
    let old_len = snapshot.byte_range().end;

    // Step back two tokens before the edit to cover maximum multi-token
    // lookahead (e.g., `1` + `.` + `5` or `?` + `:` + `:`).
    let first = if edit.old_start >= old_len {
        old_tokens.len()
    } else {
        old_offsets
            .partition_point(|&o| o <= edit.old_start)
            .saturating_sub(1)
    };
    let mut target_idx = first.saturating_sub(2);

    // In Kotlin, a run of `$` `ERROR` tokens can collapse into one
    // `INTERPOLATION_PREFIX` when a `"` is inserted immediately after them.
    if matches!(
        snapshot.language(),
        Language::Kotlin | Language::KotlinScript
    ) {
        while target_idx > 0
            && old_tokens[target_idx - 1].kind == SyntaxKind::ERROR
            && snapshot
                .source()
                .as_bytes()
                .get(old_offsets[target_idx - 1] as usize)
                == Some(&b'$')
        {
            target_idx -= 1;
        }
    }

    snapshot.find_restartable_checkpoint(target_idx)
}

fn relex_java(
    snapshot: &TokenSnapshot,
    tail: &str,
    restart_token_idx: usize,
    restart_byte: u32,
    start_state: JavaLexerState,
    initial_old_cursor: usize,
    edit: NormalizedEdit,
) -> Option<RelexOutput> {
    vlie_common::phase_spans::phase_span(AnalysisPhase::Lexing, || {
        let mut lexed_tokens = 0u64;
        let output = (|| {
            let old_tokens = snapshot.tokens();
            let old_offsets = snapshot.offsets();
            let mut lexer = JavaIncrementalLexer::new(tail, restart_byte, start_state);
            let mut tokens = Vec::new();
            let mut offsets = Vec::new();
            let mut checkpoints = Vec::new();
            let mut old_cursor = initial_old_cursor;
            let mut next_cp_idx = snapshot
                .checkpoints()
                .partition_point(|cp| cp.token_index < old_cursor);
            let mut tokens_past_edit = 0usize;
            let mut synced_old_idx = None;

            while !lexer.is_eof() {
                let cur_offset = lexer.current_offset();
                let cur_state = lexer.state();

                if !tokens.is_empty() && tokens.len() % CHECKPOINT_INTERVAL == 0 {
                    checkpoints.push(Checkpoint {
                        token_index: restart_token_idx + tokens.len(),
                        byte_offset: cur_offset,
                        state: LexerState::Java(cur_state),
                    });
                }

                if cur_offset >= edit.new_end {
                    let mapped_old = shift_u32(cur_offset, -edit.delta)?;
                    while old_cursor < old_tokens.len() && old_offsets[old_cursor] < mapped_old {
                        old_cursor += 1;
                    }
                    if old_cursor.saturating_sub(initial_old_cursor) > MAX_RESYNC_TOKENS {
                        return None;
                    }
                    while next_cp_idx < snapshot.checkpoints().len()
                        && snapshot.checkpoints()[next_cp_idx].token_index < old_cursor
                    {
                        next_cp_idx += 1;
                    }
                    if old_cursor < old_tokens.len()
                        && old_offsets[old_cursor] == mapped_old
                        && java_state_matches(snapshot, old_cursor, next_cp_idx, cur_state)
                    {
                        synced_old_idx = Some(old_cursor);
                        break;
                    }
                    tokens_past_edit += 1;
                    if tokens_past_edit > MAX_RESYNC_TOKENS {
                        return None;
                    }
                }

                let Some((token, offset)) = lexer.next_token() else {
                    break;
                };
                lexed_tokens += 1;
                tokens.push(token);
                offsets.push(offset);
            }

            if synced_old_idx.is_none()
                && (tokens_past_edit > MAX_RESYNC_TOKENS
                    || old_tokens.len().saturating_sub(initial_old_cursor) > MAX_RESYNC_TOKENS)
            {
                return None;
            }

            let diagnostics = if let Some(sync_idx) = synced_old_idx {
                let sync_new_offset = shift_u32(old_offsets[sync_idx], edit.delta)?;
                lexer.into_diagnostics_before(sync_new_offset)
            } else {
                lexer.finish()
            };

            Some(RelexOutput {
                tokens,
                offsets,
                checkpoints,
                diagnostics,
                synced_old_idx,
            })
        })();
        if restart_token_idx == 0
            && output
                .as_ref()
                .is_some_and(|relex| relex.synced_old_idx.is_none())
        {
            crate::lexer::java::record_lexed_run(lexed_tokens);
        } else {
            crate::lexer::java::record_lexed_window(lexed_tokens);
        }
        output
    })
}

fn relex_kotlin(
    snapshot: &TokenSnapshot,
    tail: &str,
    restart_token_idx: usize,
    restart_byte: u32,
    start_state: &KotlinLexerState,
    initial_old_cursor: usize,
    edit: NormalizedEdit,
) -> Option<RelexOutput> {
    vlie_common::phase_spans::phase_span(AnalysisPhase::Lexing, || {
        let mut lexed_tokens = 0u64;
        let output = (|| {
            let old_tokens = snapshot.tokens();
            let old_offsets = snapshot.offsets();
            let mut lexer = KotlinIncrementalLexer::new(tail, restart_byte, start_state);
            let mut tokens = Vec::new();
            let mut offsets = Vec::new();
            let mut checkpoints = Vec::new();
            let mut old_cursor = initial_old_cursor;

            let tracker_cp_idx = snapshot
                .checkpoints()
                .partition_point(|cp| cp.token_index <= old_cursor)
                .saturating_sub(1);
            let tracker_cp = &snapshot.checkpoints()[tracker_cp_idx];
            let LexerState::Kotlin(ref tracker_state) = tracker_cp.state else {
                return None;
            };
            let mut tracker = KotlinStateTracker::from_state(tracker_state);
            let mut tracker_idx = tracker_cp.token_index;
            let mut tokens_past_edit = 0usize;
            let mut synced_old_idx = None;

            while !lexer.is_eof() {
                let cur_offset = lexer.current_offset();

                if !tokens.is_empty() && tokens.len() % CHECKPOINT_INTERVAL == 0 {
                    checkpoints.push(Checkpoint {
                        token_index: restart_token_idx + tokens.len(),
                        byte_offset: cur_offset,
                        state: LexerState::Kotlin(lexer.state()),
                    });
                }

                if cur_offset >= edit.new_end {
                    let mapped_old = shift_u32(cur_offset, -edit.delta)?;
                    while old_cursor < old_tokens.len() && old_offsets[old_cursor] < mapped_old {
                        old_cursor += 1;
                    }
                    if old_cursor.saturating_sub(initial_old_cursor) > MAX_RESYNC_TOKENS {
                        return None;
                    }
                    while tracker_idx < old_cursor && tracker_idx < old_tokens.len() {
                        tracker.advance(old_tokens[tracker_idx]);
                        tracker_idx += 1;
                    }
                    if old_cursor < old_tokens.len()
                        && old_offsets[old_cursor] == mapped_old
                        && lexer.matches_tracker(&tracker)
                    {
                        synced_old_idx = Some(old_cursor);
                        break;
                    }
                    tokens_past_edit += 1;
                    if tokens_past_edit > MAX_RESYNC_TOKENS {
                        return None;
                    }
                }

                let Some((token, offset)) = lexer.next_token() else {
                    break;
                };
                lexed_tokens += 1;
                tokens.push(token);
                offsets.push(offset);
            }

            if synced_old_idx.is_none()
                && (tokens_past_edit > MAX_RESYNC_TOKENS
                    || old_tokens.len().saturating_sub(initial_old_cursor) > MAX_RESYNC_TOKENS)
            {
                return None;
            }

            let diagnostics = if synced_old_idx.is_some() {
                lexer.into_diagnostics_before_eof()
            } else {
                lexer.finish()
            };

            Some(RelexOutput {
                tokens,
                offsets,
                checkpoints,
                diagnostics,
                synced_old_idx,
            })
        })();
        if restart_token_idx == 0
            && output
                .as_ref()
                .is_some_and(|relex| relex.synced_old_idx.is_none())
        {
            crate::lexer::kotlin::record_lexed_run(lexed_tokens);
        } else {
            crate::lexer::kotlin::record_lexed_window(lexed_tokens);
        }
        output
    })
}

fn splice_snapshot(
    snapshot: &Arc<TokenSnapshot>,
    new_source: &Arc<str>,
    restart_cp_idx: usize,
    edit: NormalizedEdit,
    relex: RelexOutput,
) -> Option<(Arc<TokenSnapshot>, EditResult)> {
    let old_tokens = snapshot.tokens();
    let old_offsets = snapshot.offsets();
    let old_diags = snapshot.diagnostics();
    let old_len = snapshot.byte_range().end;
    let new_len = u32::try_from(new_source.len()).ok()?;

    let restart_cp = &snapshot.checkpoints()[restart_cp_idx];
    let restart_token_idx = restart_cp.token_index;
    let restart_byte = restart_cp.byte_offset;

    let sync_old_idx = relex.synced_old_idx.unwrap_or(old_tokens.len());
    let sync_old_offset = old_offsets.get(sync_old_idx).copied().unwrap_or(old_len);
    let sync_new_offset = if relex.synced_old_idx.is_some() {
        shift_u32(sync_old_offset, edit.delta)?
    } else {
        new_len
    };

    let prefix_diag_end = old_diags.partition_point(|d| u32::from(d.range.start()) < restart_byte);
    let suffix_diag_start =
        old_diags.partition_point(|d| u32::from(d.range.start()) < sync_old_offset);

    let result = if restart_token_idx == 0 && relex.synced_old_idx.is_none() {
        EditResult::FallbackFullLex
    } else {
        let old_mid = WindowSlice {
            source: snapshot.source(),
            tokens: &old_tokens[restart_token_idx..sync_old_idx],
            offsets: &old_offsets[restart_token_idx..sync_old_idx],
            diagnostics: &old_diags[prefix_diag_end..suffix_diag_start],
        };
        let new_mid = WindowSlice {
            source: new_source,
            tokens: &relex.tokens,
            offsets: &relex.offsets,
            diagnostics: &relex.diagnostics,
        };
        if is_trivial_replacement(&old_mid, &new_mid) {
            EditResult::Trivial
        } else {
            EditResult::Replaced {
                old_range: restart_byte..sync_old_offset,
                new_range: restart_byte..sync_new_offset,
            }
        }
    };

    let final_token_count =
        restart_token_idx + relex.tokens.len() + (old_tokens.len() - sync_old_idx);
    let mut final_tokens = Vec::with_capacity(final_token_count);
    final_tokens.extend_from_slice(&old_tokens[..restart_token_idx]);
    final_tokens.extend_from_slice(&relex.tokens);
    final_tokens.extend_from_slice(&old_tokens[sync_old_idx..]);

    let mut final_offsets = Vec::with_capacity(final_token_count);
    final_offsets.extend_from_slice(&old_offsets[..restart_token_idx]);
    final_offsets.extend_from_slice(&relex.offsets);
    for &offset in &old_offsets[sync_old_idx..] {
        final_offsets.push(shift_u32(offset, edit.delta)?);
    }

    let mut final_diags = Vec::with_capacity(
        prefix_diag_end + relex.diagnostics.len() + (old_diags.len() - suffix_diag_start),
    );
    final_diags.extend_from_slice(&old_diags[..prefix_diag_end]);
    final_diags.extend(relex.diagnostics);
    for diag in &old_diags[suffix_diag_start..] {
        final_diags.push(rebase_diagnostic(diag, edit.delta)?);
    }

    let index_delta = relex.tokens.len() as isize - (sync_old_idx - restart_token_idx) as isize;
    let final_checkpoints = splice_checkpoints(
        snapshot.checkpoints(),
        restart_cp_idx,
        relex.checkpoints,
        sync_old_idx,
        final_token_count,
        index_delta,
        edit.delta,
    )?;

    let next_snapshot = TokenSnapshot::from_parts(
        snapshot.language(),
        Arc::clone(new_source),
        final_tokens,
        final_offsets,
        final_diags,
        final_checkpoints,
    );
    Some((next_snapshot, result))
}

/// Verify whether `cur_state` matches the old Java lexer state entering
/// `old_idx` and both are safe resync boundaries.
fn java_state_matches(
    snapshot: &TokenSnapshot,
    old_idx: usize,
    next_cp_idx: usize,
    cur_state: JavaLexerState,
) -> bool {
    if !cur_state.is_restartable() {
        return false;
    }
    if let Some(cp) = snapshot.checkpoints().get(next_cp_idx)
        && cp.token_index == old_idx
    {
        return matches!(cp.state, LexerState::Java(old_state) if old_state == cur_state);
    }
    // Between checkpoints, a Java boundary immediately after a token that
    // neither contains `\` nor begins with `u` is provably in `INITIAL` state.
    if cur_state != JavaLexerState::INITIAL || old_idx == 0 {
        return false;
    }
    let prev_start = snapshot.offsets()[old_idx - 1] as usize;
    let prev_end = snapshot.offsets()[old_idx] as usize;
    let Some(prev_bytes) = snapshot.source().as_bytes().get(prev_start..prev_end) else {
        return false;
    };
    !prev_bytes.starts_with(b"u") && !prev_bytes.contains(&b'\\')
}

/// Splice prefix, middle, and rebased suffix checkpoints while keeping token
/// indices valid (`< final_token_count`), strictly increasing, and avoiding
/// dense clusters after deletions.
fn splice_checkpoints(
    old_checkpoints: &[Checkpoint],
    restart_cp_idx: usize,
    mid_checkpoints: Vec<Checkpoint>,
    sync_old_idx: usize,
    final_token_count: usize,
    index_delta: isize,
    byte_delta: i64,
) -> Option<Vec<Checkpoint>> {
    if final_token_count == 0 {
        return Some(Vec::new());
    }

    let suffix_start = old_checkpoints.partition_point(|cp| cp.token_index < sync_old_idx);
    let mut out = Vec::with_capacity(
        restart_cp_idx + 1 + mid_checkpoints.len() + (old_checkpoints.len() - suffix_start),
    );
    for cp in &old_checkpoints[..=restart_cp_idx] {
        if cp.token_index < final_token_count {
            out.push(cp.clone());
        }
    }
    for cp in mid_checkpoints {
        if cp.token_index < final_token_count {
            out.push(cp);
        }
    }

    for cp in &old_checkpoints[suffix_start..] {
        let rebased_idx = usize::try_from(cp.token_index as isize + index_delta).ok()?;
        if rebased_idx >= final_token_count {
            continue;
        }
        let rebased_off = shift_u32(cp.byte_offset, byte_delta)?;
        if let Some(last) = out.last()
            && rebased_idx.saturating_sub(last.token_index) < MIN_CHECKPOINT_SPACING
        {
            continue;
        }
        out.push(Checkpoint {
            token_index: rebased_idx,
            byte_offset: rebased_off,
            state: cp.state.clone(),
        });
    }
    Some(out)
}

struct WindowSlice<'a> {
    source: &'a str,
    tokens: &'a [Token],
    offsets: &'a [u32],
    diagnostics: &'a [Diagnostic],
}

fn is_trivial_replacement(old: &WindowSlice<'_>, new: &WindowSlice<'_>) -> bool {
    if old.diagnostics != new.diagnostics {
        return false;
    }
    let mut old_iter = old
        .tokens
        .iter()
        .zip(old.offsets.iter())
        .filter(|(t, _)| !t.kind.is_trivia());
    let mut new_iter = new
        .tokens
        .iter()
        .zip(new.offsets.iter())
        .filter(|(t, _)| !t.kind.is_trivia());

    loop {
        match (old_iter.next(), new_iter.next()) {
            (None, None) => return true,
            (Some((ot, &oo)), Some((nt, &no))) => {
                if ot != nt {
                    return false;
                }
                let os = oo as usize;
                let oe = os + ot.len as usize;
                let ns = no as usize;
                let ne = ns + nt.len as usize;
                if old.source.as_bytes().get(os..oe) != new.source.as_bytes().get(ns..ne) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

pub(super) fn shift_u32(value: u32, delta: i64) -> Option<u32> {
    let shifted = i64::from(value).checked_add(delta)?;
    u32::try_from(shifted).ok()
}

fn shift_size(size: rowan::TextSize, delta: i64) -> Option<rowan::TextSize> {
    shift_u32(u32::from(size), delta).map(rowan::TextSize::from)
}

fn shift_range(range: rowan::TextRange, delta: i64) -> Option<rowan::TextRange> {
    let start = shift_size(range.start(), delta)?;
    let end = shift_size(range.end(), delta)?;
    Some(rowan::TextRange::new(start, end))
}

pub(super) fn rebase_diagnostic(diag: &Diagnostic, delta: i64) -> Option<Diagnostic> {
    let range = shift_range(diag.range, delta)?;
    let context = match &diag.context {
        Some(ctx) => {
            let mut rebased = (**ctx).clone();
            if let Some(at) = rebased.checked_at {
                rebased.checked_at = Some(shift_size(at, delta)?);
            }
            if let Some(at) = rebased.reported_at {
                rebased.reported_at = Some(shift_size(at, delta)?);
            }
            if let Some(at) = rebased.suppression_at {
                rebased.suppression_at = Some(shift_size(at, delta)?);
            }
            if let Some(ref mut rep) = rebased.replacement {
                rep.range = shift_range(rep.range, delta)?;
            }
            Some(Box::new(rebased))
        }
        None => None,
    };
    Some(Diagnostic {
        kind: diag.kind,
        range,
        args: diag.args.clone(),
        context,
    })
}
