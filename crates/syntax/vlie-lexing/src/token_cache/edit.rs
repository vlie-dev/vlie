// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edit normalization, guard checks, and boundary-isolated single-token fast
//! path for `TokenCache`.

use std::sync::Arc;

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use super::splice::{incremental_relex_and_splice, rebase_diagnostic, shift_u32};
use super::{Checkpoint, Edit, EditResult, TokenSnapshot, lex_slice_in_range};

/// Validated edit span normalized into original and post-edit coordinates.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NormalizedEdit {
    /// Start offset in the original source.
    pub old_start: u32,
    /// End offset in the original source.
    pub old_end: u32,
    /// Start offset in the edited source.
    pub new_start: u32,
    /// End offset in the edited source.
    pub new_end: u32,
    /// Difference of the edit span lengths, in bytes.
    pub delta: i64,
}

/// Apply `edits` to `snapshot`, returning `(optional_new_snapshot, EditResult)`.
///
/// Returns `None` for the snapshot only when [`EditResult::Unchanged`] retains
/// the existing snapshot untouched.
pub(super) fn apply_edit(
    snapshot: &Arc<TokenSnapshot>,
    new_source: Arc<str>,
    edits: &[Edit],
) -> (Option<Arc<TokenSnapshot>>, EditResult) {
    let language = snapshot.language();
    if !is_supported_language(language) {
        return fallback_full_lex(language, new_source);
    }

    if edits.is_empty() {
        if Arc::ptr_eq(snapshot.source_arc(), &new_source)
            || snapshot.source() == new_source.as_ref()
        {
            return (None, EditResult::Unchanged);
        }
        return fallback_full_lex(language, new_source);
    }

    let Some(edit) = normalize_edits(snapshot.source(), &new_source, edits) else {
        return fallback_full_lex(language, new_source);
    };

    if snapshot.source().as_bytes()[edit.old_start as usize..edit.old_end as usize]
        == new_source.as_bytes()[edit.new_start as usize..edit.new_end as usize]
    {
        return (None, EditResult::Unchanged);
    }

    if snapshot.tokens().is_empty()
        || touches_string_or_template_token(snapshot, &new_source, edit)
        || exceeds_half_tokens(snapshot, edit)
    {
        return fallback_full_lex(language, new_source);
    }

    if let Some((next, result)) = try_single_token_fast_path(snapshot, &new_source, edit) {
        return (Some(next), result);
    }

    if let Some((next, result)) = incremental_relex_and_splice(snapshot, &new_source, edit) {
        return (Some(next), result);
    }

    fallback_full_lex(language, new_source)
}

fn fallback_full_lex(
    language: Language,
    new_source: Arc<str>,
) -> (Option<Arc<TokenSnapshot>>, EditResult) {
    (
        Some(TokenSnapshot::lex(language, new_source)),
        EditResult::FallbackFullLex,
    )
}

fn is_supported_language(language: Language) -> bool {
    matches!(
        language,
        Language::Java | Language::Kotlin | Language::KotlinScript
    )
}

/// Normalize a non-empty edit batch in original coordinates, validating
/// ordering, non-overlap, cumulative deltas, UTF-8 boundaries, and byte
/// agreement across the prefix, every inter-edit gap, and the suffix.
pub fn normalize_edits(
    old_source: &str,
    new_source: &str,
    edits: &[Edit],
) -> Option<NormalizedEdit> {
    if edits.is_empty() {
        return None;
    }
    let old_len = u32::try_from(old_source.len()).ok()?;
    let new_len = u32::try_from(new_source.len()).ok()?;

    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| (e.old_start, e.old_end, e.new_start));

    let mut cum_delta = 0i64;
    let mut prev_old_end = 0u32;
    let mut prev_new_end = 0u32;

    for e in &sorted {
        if e.old_start > e.old_end || e.old_end > old_len || e.old_start < prev_old_end {
            return None;
        }
        if !old_source.is_char_boundary(e.old_start as usize)
            || !old_source.is_char_boundary(e.old_end as usize)
        {
            return None;
        }
        let expected_new_start = i64::from(e.old_start).checked_add(cum_delta)?;
        if i64::from(e.new_start) != expected_new_start {
            return None;
        }
        let e_new_end = u64::from(e.new_start).checked_add(u64::from(e.new_len))?;
        if e_new_end > u64::from(new_len) {
            return None;
        }
        let e_new_end = u32::try_from(e_new_end).ok()?;
        if !new_source.is_char_boundary(e.new_start as usize)
            || !new_source.is_char_boundary(e_new_end as usize)
        {
            return None;
        }
        // Verify the prefix (first edit) and every undeclared gap between
        // consecutive edits stayed byte-identical.
        if old_source
            .as_bytes()
            .get(prev_old_end as usize..e.old_start as usize)
            != new_source
                .as_bytes()
                .get(prev_new_end as usize..e.new_start as usize)
        {
            return None;
        }
        let removed = i64::from(e.old_end - e.old_start);
        let inserted = i64::from(e.new_len);
        cum_delta = cum_delta.checked_add(inserted - removed)?;
        prev_old_end = e.old_end;
        prev_new_end = e_new_end;
    }

    if i64::from(old_len).checked_add(cum_delta)? != i64::from(new_len) {
        return None;
    }
    if old_source.as_bytes().get(prev_old_end as usize..)
        != new_source.as_bytes().get(prev_new_end as usize..)
    {
        return None;
    }

    let first = &sorted[0];
    let last = &sorted[sorted.len() - 1];
    Some(NormalizedEdit {
        old_start: first.old_start,
        old_end: last.old_end,
        new_start: first.new_start,
        new_end: prev_new_end,
        delta: cum_delta,
    })
}

/// Token kinds representing string literals, text blocks, and string templates
/// (`REQ-1651`).
fn is_string_or_template_token(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::STRING_TEMPLATE_START
            | SyntaxKind::STRING_TEMPLATE_END
            | SyntaxKind::STRING_TEMPLATE_PART
            | SyntaxKind::STRING_REF
            | SyntaxKind::TEMPLATE_ENTRY_START
            | SyntaxKind::TEMPLATE_ENTRY_END
            | SyntaxKind::INTERPOLATION_PREFIX
    )
}

/// Returns `true` when `edit` overlaps, encloses, or unsafely touches a
/// boundary of any string, text-block, or template token in `snapshot`
/// (`REQ-1651`).
///
/// Pure horizontal-whitespace edits strictly outside a string/template token
/// (inserting horizontal whitespace at an outer boundary, or editing an
/// existing adjacent whitespace token while keeping it non-empty) cannot alter
/// the string or template token and stay incremental (`REQ-8017`).
fn touches_string_or_template_token(
    snapshot: &TokenSnapshot,
    new_source: &str,
    edit: NormalizedEdit,
) -> bool {
    let language = snapshot.language();
    let old_bytes = &snapshot.source().as_bytes()[edit.old_start as usize..edit.old_end as usize];
    let new_bytes = &new_source.as_bytes()[edit.new_start as usize..edit.new_end as usize];
    let pure_outer_ws = (old_bytes.is_empty()
        || is_horizontal_whitespace_bytes(language, old_bytes))
        && !new_bytes.is_empty()
        && is_horizontal_whitespace_bytes(language, new_bytes);

    let offsets = snapshot.offsets();
    let tokens = snapshot.tokens();
    let start_scan = offsets
        .partition_point(|&o| o < edit.old_start)
        .saturating_sub(1);
    let end_scan = offsets.partition_point(|&o| o <= edit.old_end);
    for i in start_scan..end_scan {
        if !is_string_or_template_token(tokens[i].kind) {
            continue;
        }
        let tok_start = offsets[i];
        let tok_end = tok_start.saturating_add(tokens[i].len);
        if edit.old_start < tok_end && tok_start < edit.old_end {
            return true;
        }
        if tok_start <= edit.old_end && edit.old_start <= tok_end {
            let between_template_tokens = (edit.old_start == tok_start
                && i > 0
                && is_string_or_template_token(tokens[i - 1].kind))
                || (edit.old_end == tok_end
                    && i + 1 < tokens.len()
                    && is_string_or_template_token(tokens[i + 1].kind));
            if between_template_tokens || !pure_outer_ws {
                return true;
            }
        }
    }
    false
}

/// Returns `true` when `edit` touches more than half of all cached tokens
/// (`REQ-1652`).
fn exceeds_half_tokens(snapshot: &TokenSnapshot, edit: NormalizedEdit) -> bool {
    let offsets = snapshot.offsets();
    let total = snapshot.tokens().len();
    if total == 0 {
        return false;
    }
    let affected = if edit.old_start == edit.old_end {
        1
    } else {
        let first = offsets
            .partition_point(|&o| o <= edit.old_start)
            .saturating_sub(1);
        let end = offsets.partition_point(|&o| o < edit.old_end).min(total);
        end.saturating_sub(first).max(1)
    };
    affected > total / 2
}

/// Returns `true` when `snapshot` has an earlier unbounded-lookahead lexer
/// diagnostic before `limit_offset` whose extent could change if closing
/// delimiters appear later in the file.
pub(super) fn has_unbounded_lookahead_diag_before(
    snapshot: &TokenSnapshot,
    limit_offset: u32,
) -> bool {
    snapshot.diagnostics().iter().any(|d| {
        u32::from(d.range.start()) < limit_offset
            && matches!(
                d.kind,
                DiagnosticKind::JUnterminatedTextBlock
                    | DiagnosticKind::KUnterminatedBacktickIdentifier
                    | DiagnosticKind::KNewlineInBacktickIdentifier
            )
    })
}

/// Token kinds that cannot merge with an adjacent plain identifier or keyword.
fn is_ident_barrier(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::WHITESPACE
            | SyntaxKind::NEWLINE
            | SyntaxKind::L_PAREN
            | SyntaxKind::R_PAREN
            | SyntaxKind::L_BRACKET
            | SyntaxKind::R_BRACKET
            | SyntaxKind::L_BRACE
            | SyntaxKind::R_BRACE
            | SyntaxKind::SEMICOLON
            | SyntaxKind::COMMA
            | SyntaxKind::COLON
    )
}

fn is_plain_ident_or_keyword(kind: SyntaxKind) -> bool {
    (kind == SyntaxKind::IDENT || kind.is_keyword()) && kind != SyntaxKind::KT_AS_SAFE_KW
}

fn is_horizontal_whitespace_bytes(language: Language, bytes: &[u8]) -> bool {
    is_supported_language(language) && bytes.iter().all(|&b| matches!(b, b' ' | b'\t' | 0x0C))
}

/// Re-lex a single edited token in place when boundary isolation is provable,
/// shifting offsets only from `start_idx + 1`.
fn try_single_token_fast_path(
    snapshot: &Arc<TokenSnapshot>,
    new_source: &Arc<str>,
    edit: NormalizedEdit,
) -> Option<(Arc<TokenSnapshot>, EditResult)> {
    let old_len = snapshot.byte_range().end;
    if edit.old_start >= old_len {
        return None;
    }

    let tokens = snapshot.tokens();
    let offsets = snapshot.offsets();
    let mut start_idx = offsets
        .partition_point(|&o| o <= edit.old_start)
        .saturating_sub(1);
    if edit.old_start == edit.old_end && edit.old_start == offsets[start_idx] && start_idx > 0 {
        let inserted = &new_source.as_bytes()[edit.new_start as usize..edit.new_end as usize];
        let prev_kind = tokens[start_idx - 1].kind;
        let attaches_to_prev = (prev_kind == SyntaxKind::WHITESPACE
            && is_horizontal_whitespace_bytes(snapshot.language(), inserted))
            || (prev_kind == SyntaxKind::LINE_COMMENT
                && !inserted.iter().any(|&b| b == b'\n' || b == b'\r'));
        if attaches_to_prev {
            start_idx -= 1;
        }
    }
    let tok_start = offsets[start_idx];
    let old_token = tokens[start_idx];
    let tok_end = tok_start.checked_add(old_token.len)?;

    if edit.old_start < tok_start || edit.old_end > tok_end {
        return None;
    }
    let new_tok_len = u32::try_from(i64::from(old_token.len).checked_add(edit.delta)?).ok()?;
    if new_tok_len == 0 {
        return None;
    }
    let new_tok_end = tok_start.checked_add(new_tok_len)?;

    if has_unbounded_lookahead_diag_before(snapshot, tok_start) {
        return None;
    }
    if snapshot.diagnostics().iter().any(|d| {
        let ds = u32::from(d.range.start());
        let de = u32::from(d.range.end());
        ds <= tok_end && de > tok_start
    }) {
        return None;
    }

    let language = snapshot.language();
    let old_text = snapshot
        .source()
        .get(tok_start as usize..tok_end as usize)?;
    let new_text = new_source.get(tok_start as usize..new_tok_end as usize)?;

    let ctx = SingleTokenContext {
        language,
        tokens,
        start_idx,
        tok_start,
        tok_end,
        edit,
        old_text,
        new_text,
    };
    if !is_isolated_single_token_edit(&ctx) {
        return None;
    }

    let lexed = lex_slice_in_range(
        language,
        new_source,
        tok_start as usize..new_tok_end as usize,
    )?;
    if !lexed.diagnostics.is_empty() || lexed.tokens.len() != 1 {
        return None;
    }
    let new_token = lexed.tokens[0];
    if new_token.len != new_tok_len || !single_token_kind_preserved(old_token.kind, new_token.kind)
    {
        return None;
    }

    let mut next_tokens = tokens.to_vec();
    next_tokens[start_idx] = new_token;

    let mut next_offsets = offsets.to_vec();
    for offset in &mut next_offsets[start_idx + 1..] {
        *offset = shift_u32(*offset, edit.delta)?;
    }

    let mut next_diagnostics = Vec::with_capacity(snapshot.diagnostics().len());
    for diag in snapshot.diagnostics() {
        if u32::from(diag.range.start()) >= tok_end {
            next_diagnostics.push(rebase_diagnostic(diag, edit.delta)?);
        } else {
            next_diagnostics.push(diag.clone());
        }
    }

    let mut next_checkpoints = Vec::with_capacity(snapshot.checkpoints().len());
    for cp in snapshot.checkpoints() {
        if cp.token_index > start_idx {
            next_checkpoints.push(Checkpoint {
                token_index: cp.token_index,
                byte_offset: shift_u32(cp.byte_offset, edit.delta)?,
                state: cp.state.clone(),
            });
        } else {
            next_checkpoints.push(cp.clone());
        }
    }

    let next_snapshot = TokenSnapshot::from_parts(
        language,
        Arc::clone(new_source),
        next_tokens,
        next_offsets,
        next_diagnostics,
        next_checkpoints,
    );

    let result = if old_token.kind.is_trivia() && new_token.kind.is_trivia() {
        EditResult::Trivial
    } else {
        EditResult::Replaced {
            old_range: tok_start..tok_end,
            new_range: tok_start..new_tok_end,
        }
    };
    Some((next_snapshot, result))
}

struct SingleTokenContext<'a> {
    language: Language,
    tokens: &'a [crate::lexer::Token],
    start_idx: usize,
    tok_start: u32,
    tok_end: u32,
    edit: NormalizedEdit,
    old_text: &'a str,
    new_text: &'a str,
}

fn is_isolated_single_token_edit(ctx: &SingleTokenContext<'_>) -> bool {
    if ctx.language == Language::Java
        && (ctx.old_text.as_bytes().contains(&b'\\') || ctx.new_text.as_bytes().contains(&b'\\'))
    {
        return false;
    }
    if matches!(ctx.language, Language::Kotlin | Language::KotlinScript)
        && ctx.start_idx > 0
        && ctx.tokens[ctx.start_idx - 1].kind == SyntaxKind::INTERPOLATION_PREFIX
    {
        return false;
    }

    match ctx.tokens[ctx.start_idx].kind {
        SyntaxKind::WHITESPACE => {
            // Exclude Java EOF-sensitive Ctrl-Z (`\u{001A}`) and adjacent
            // whitespace tokens (which can occur next to trailing Ctrl-Z) so
            // standalone re-lexing never misclassifies Ctrl-Z or leaves two
            // adjacent WHITESPACE tokens unmerged.
            let left_ws =
                ctx.start_idx > 0 && ctx.tokens[ctx.start_idx - 1].kind == SyntaxKind::WHITESPACE;
            let right_ws = ctx.start_idx + 1 < ctx.tokens.len()
                && ctx.tokens[ctx.start_idx + 1].kind == SyntaxKind::WHITESPACE;
            !left_ws
                && !right_ws
                && is_horizontal_whitespace_bytes(ctx.language, ctx.old_text.as_bytes())
                && is_horizontal_whitespace_bytes(ctx.language, ctx.new_text.as_bytes())
        }
        SyntaxKind::LINE_COMMENT => {
            ctx.edit.old_start >= ctx.tok_start.saturating_add(2)
                && ctx.old_text.starts_with("//")
                && !ctx
                    .new_text
                    .as_bytes()
                    .iter()
                    .any(|&b| b == b'\n' || b == b'\r')
        }
        SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT => {
            ctx.tokens[ctx.start_idx].len >= 4
                && ctx.old_text.starts_with("/*")
                && ctx.old_text.ends_with("*/")
                && ctx.edit.old_start >= ctx.tok_start.saturating_add(2)
                && ctx.edit.old_end <= ctx.tok_end.saturating_sub(2)
        }
        kind if is_plain_ident_or_keyword(kind) => {
            let left_ok =
                ctx.start_idx == 0 || is_ident_barrier(ctx.tokens[ctx.start_idx - 1].kind);
            let right_ok = ctx.start_idx + 1 == ctx.tokens.len()
                || is_ident_barrier(ctx.tokens[ctx.start_idx + 1].kind);
            let kotlin_safe = !matches!(ctx.language, Language::Kotlin | Language::KotlinScript)
                || (!ctx.old_text.starts_with('`')
                    && !ctx
                        .new_text
                        .as_bytes()
                        .iter()
                        .any(|&b| b == b'`' || b == b'$'));
            left_ok && right_ok && kotlin_safe
        }
        _ => false,
    }
}

fn single_token_kind_preserved(old_kind: SyntaxKind, new_kind: SyntaxKind) -> bool {
    match old_kind {
        SyntaxKind::WHITESPACE => new_kind == SyntaxKind::WHITESPACE,
        SyntaxKind::LINE_COMMENT => new_kind == SyntaxKind::LINE_COMMENT,
        SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT => {
            matches!(
                new_kind,
                SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT
            )
        }
        _ => is_plain_ident_or_keyword(new_kind),
    }
}
