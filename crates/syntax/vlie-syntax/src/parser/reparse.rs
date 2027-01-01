// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental reparsing: reparse only the body an edit falls inside.
//!
//! An edit strictly inside the body of a method, constructor or function
//! touches nothing outside that body, so the full tree changes only there. The
//! reparser finds that body, parses its edited text alone with the same
//! grammar entry the full parse used for it, and splices the new subtree into
//! the old green tree (REQ-9883). Every unchanged subtree is shared by `Arc`.
//!
//! The result must equal a fresh parse of the new text (REQ-1039), so the
//! reparser declines whenever it can't be sure: an edit that touches a body's
//! braces, a token that crosses an end of the body, delimiters that don't
//! pair inside the old or the new body, a body whose subtree parse doesn't
//! consume exactly its text or close itself with its own `}`, an error on the
//! body's `{` or on both sides of its end, a nesting that could reach a
//! recursion budget in the whole file but not in the body alone, or a file with
//! more errors than the parser reports. The caller then parses the whole file.

use std::sync::Arc;

use rowan::{GreenNode, TextRange};

pub use vlie_core::Language;
use vlie_runtime::depth::MAX_NATIVE_DEPTH;
use vlie_diagnostics::Diagnostic;
use vlie_syntax_kind::SyntaxKind;

use crate::lexer;
use crate::parser::core::{MAX_ERRORS_PER_FILE, Parser};
use crate::parser::token_source::TokenSource;
use crate::parser::tree_sink::TreeSink;
use crate::parser::{ParseMode, SyntaxNode};
use crate::token_cache::{TokenSnapshot, rebase_diagnostic, shift_size};

/// One text edit: replace `range` of the old text with `new_text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    /// The range of the old text the edit replaces.
    pub range: TextRange,
    /// The text that replaces it.
    pub new_text: Arc<str>,
}

impl TextEdit {
    /// An edit replacing `range` with `new_text`.
    pub fn new(range: TextRange, new_text: impl Into<Arc<str>>) -> Self {
        Self {
            range,
            new_text: new_text.into(),
        }
    }
}

/// The text `content` becomes after `edits`, applied in order of their start.
/// An edit overlapping one before it is skipped.
pub fn apply_edits(content: &str, edits: &[TextEdit]) -> String {
    if edits.is_empty() {
        return content.to_string();
    }

    let mut sorted_edits = edits.to_vec();
    sorted_edits.sort_by_key(|e| e.range.start());

    let mut result = String::with_capacity(content.len());
    let mut pos = 0u32;

    for edit in &sorted_edits {
        let start = u32::from(edit.range.start());
        let end = u32::from(edit.range.end());

        if start < pos {
            continue;
        }

        result.push_str(&content[pos as usize..start as usize]);
        result.push_str(&edit.new_text);
        pos = end;
    }

    result.push_str(&content[pos as usize..]);
    result
}

/// Whether `node` is a body the reparser may replace on its own in `mode`.
///
/// In a full parse, that is a block that is the body of a method, constructor
/// or function, which the full parse built with the same grammar entry the
/// reparser calls (REQ-9883). A diet parse also keeps skipped bodies in
/// `BLOCK_STUB` nodes (REQ-9912) and keeps an `inline` function's body in full.
/// A named function expression outside such a body has a block too, but what
/// is inside it is stubbed, so that block is no boundary. A Java stub can end
/// before a member's access modifier with its own brace still open, which
/// declines the splice.
fn is_reparse_boundary(node: &SyntaxNode, mode: ParseMode) -> bool {
    // The root is the whole file, never a body.
    let Some(parent) = node.parent() else {
        return false;
    };
    if mode == ParseMode::Diet {
        return node.kind() == SyntaxKind::BLOCK_STUB
            || (node.kind() == SyntaxKind::KT_BLOCK
                && parent.kind() == SyntaxKind::KT_FUN_DECL
                && is_in_inline_body(node));
    }
    matches!(
        (node.kind(), parent.kind()),
        (
            SyntaxKind::BLOCK,
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
        ) | (
            SyntaxKind::KT_BLOCK,
            SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
        )
    )
}

/// Whether `node` is, or lies in, the body of an `inline` function, which a
/// diet parse keeps in full: its block, or the expression after its `=`. The
/// signature before the body, default values included, is stubbed as usual.
fn is_in_inline_body(node: &SyntaxNode) -> bool {
    node.ancestors().any(|child| {
        child.parent().is_some_and(|function| {
            is_inline_function(&function)
                && (child.kind() == SyntaxKind::KT_BLOCK
                    || function.children_with_tokens().any(|element| {
                        element.kind() == SyntaxKind::EQ
                            && element.text_range().end() <= child.text_range().start()
                    }))
        })
    })
}

/// Whether `node` is a function declared `inline`.
fn is_inline_function(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::KT_FUN_DECL
        && node
            .children()
            .filter(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .flat_map(|list| list.children_with_tokens())
            .filter_map(|element| element.into_token())
            .any(|token| token.kind() == SyntaxKind::IDENT && token.text() == "inline")
}

/// The innermost body around `edit_range` that the reparser may replace in
/// `mode`, with the edit strictly inside its braces, so the braces survive.
pub fn find_reparse_boundary(
    root: &SyntaxNode,
    edit_range: TextRange,
    mode: ParseMode,
) -> Option<SyntaxNode> {
    let token_at_start =
        crate::positioning::token_at_offset(root, edit_range.start()).right_biased()?;
    let mut node = token_at_start.parent()?;
    loop {
        if is_reparse_boundary(&node, mode)
            && brace_interior(&node).is_some_and(|inside| inside.contains_range(edit_range))
        {
            return Some(node);
        }
        node = node.parent()?;
    }
}

/// The text between a body's own `{` and `}` tokens, or `None` for a body
/// missing either.
///
/// A body node's range can include trivia before its `{`, so the node's range
/// alone would let an edit on the brace itself count as inside the body.
pub fn brace_interior(node: &SyntaxNode) -> Option<TextRange> {
    let mut tokens = node
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .filter(|t| !t.kind().is_trivia());
    let open = tokens.next()?;
    if open.kind() != SyntaxKind::L_BRACE {
        return None;
    }
    // A flat stub can end in a nested closing brace while its own is missing.
    let mut depth = 1u32;
    let close = tokens.find(|token| {
        match token.kind() {
            SyntaxKind::L_BRACE => depth += 1,
            SyntaxKind::R_BRACE => depth -= 1,
            _ => {}
        }
        depth == 0
    })?;
    tokens
        .next()
        .is_none()
        .then(|| TextRange::new(open.text_range().end(), close.text_range().start()))
}

/// The tokens of `snapshot` that make up `range`, with the diagnostics in them
/// relative to its start, or `None` when a token crosses either end: a string,
/// a comment or a text block then runs into the body or out of it, and the
/// body ends at another place than its braces say.
fn body_tokens(
    snapshot: &TokenSnapshot,
    range: TextRange,
) -> Option<(&[lexer::Token], Vec<Diagnostic>)> {
    let start = u32::from(range.start());
    let end = u32::from(range.end());
    let offsets = snapshot.offsets();
    let first = offsets.binary_search(&start).ok()?;
    let last = if end == snapshot.byte_range().end {
        offsets.len()
    } else {
        offsets.binary_search(&end).ok()?
    };
    let diagnostics = snapshot
        .diagnostics()
        .iter()
        .filter(|d| range.contains(d.range.start()))
        .map(|d| rebase_diagnostic(d, -i64::from(start)))
        .collect::<Option<_>>()?;
    Some((snapshot.tokens().get(first..last)?, diagnostics))
}

/// Parse `text`, whose tokens are `tokens`, as one body of `kind` in `mode`,
/// and return its green tree, errors and height only when the grammar entry
/// consumed exactly `text` into one `kind` node that its own `}` closes.
fn parse_body(
    kind: SyntaxKind,
    text: &str,
    tokens: &[lexer::Token],
    diagnostics: &[Diagnostic],
    language: Language,
    mode: ParseMode,
    parse_body_fn: fn(&mut Parser, SyntaxKind, Language, ParseMode) -> bool,
) -> Option<(GreenNode, Vec<Diagnostic>, usize)> {
    if !delimiters_pair_within_body(tokens.iter().map(|t| t.kind)) {
        return None;
    }
    let mut p = Parser::new(TokenSource::new(tokens, text), mode);
    if language == Language::Java {
        p.report_one_error_per_fault(lexer::java::lexer_faults(diagnostics));
    }
    if !parse_body_fn(&mut p, kind, language, mode) {
        return None;
    }
    if !p.at_end() {
        return None;
    }
    let events = p.finish();
    let (green, errors, height) =
        TreeSink::new(TokenSource::new(tokens, text), text, events).finish_measured();
    // Recovery inside the body can skip the body's own `}` as junk. A parse
    // of the whole file goes on past it, so the body must still close itself.
    (green.kind() == crate::parser::VlieLang::kind_to_raw(kind)
        && u32::from(green.text_len()) as usize == text.len()
        && brace_interior(&SyntaxNode::new_root(green.clone())).is_some())
    .then_some((green, errors, height))
}

/// Whether a body's tokens open with `{`, pair every `(`, `[` and `{` with
/// its closer, and close the opening `{` only at the last token, so not even
/// a comment follows it: a body ends at its `}`.
///
/// A body whose delimiters don't pair inside it would end at another place in
/// a fresh parse of the whole file: an extra `{` swallows the following
/// members, and an unclosed `(` lets recovery run past the body's `}`. The
/// parent structure then changes, and the splice can't equal a fresh parse
/// (SPC-0170's delimiter-balance rule). The body parser recovers from either
/// and consumes the text anyway, so the check comes before it.
///
/// The old body must pair them too. Recovery can skip a `{` as junk there,
/// so the tree closes the body where a count of braces doesn't, and lookahead
/// over the whole file, such as javac's for a compact compilation unit, counts
/// them: balancing the body would change what follows it.
fn delimiters_pair_within_body(tokens: impl Iterator<Item = SyntaxKind>) -> bool {
    let mut tokens = tokens.skip_while(|k| k.is_trivia()).peekable();
    if tokens.peek() != Some(&SyntaxKind::L_BRACE) {
        return false;
    }
    let mut open: Vec<SyntaxKind> = Vec::new();
    while let Some(kind) = tokens.next() {
        let closes = match kind {
            SyntaxKind::L_BRACE | SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => {
                open.push(kind);
                continue;
            }
            SyntaxKind::R_BRACE => SyntaxKind::L_BRACE,
            SyntaxKind::R_PAREN => SyntaxKind::L_PAREN,
            SyntaxKind::R_BRACKET => SyntaxKind::L_BRACKET,
            _ => continue,
        };
        if open.pop() != Some(closes) {
            return false;
        }
        if open.is_empty() {
            return tokens.peek().is_none();
        }
    }
    false
}

/// Where an old error stands to the body that is parsed again.
enum Place {
    Before,
    Inside,
    After,
}

/// Where `error` stands to `body`, whose braces enclose `interior`, or `None`
/// for one whose text or whose reported position reaches across an end of it,
/// as when javac reports a construct before the body once it has read past it.
///
/// `None` also for one on the body's `{` or before it in the body: the parser
/// around the body reports there, as when it wants a `(` and finds the `{`,
/// so parsing the body alone can't tell whether the error stays.
fn place_of(error: &Diagnostic, body: TextRange, interior: TextRange) -> Option<Place> {
    let context = error.context.as_deref();
    let at = context.and_then(|c| c.reported_at);
    let suppressed = context.and_then(|c| c.suppression_at);
    let replaced = context
        .and_then(|c| c.replacement.as_ref())
        .map(|r| r.range);
    let covered = [at, suppressed]
        .into_iter()
        .flatten()
        .map(TextRange::empty)
        .chain(replaced)
        .fold(error.range, TextRange::cover);
    if covered.end() <= body.start() {
        Some(Place::Before)
    } else if covered.start() >= body.end() {
        Some(Place::After)
    } else {
        (covered.start() >= interior.start() && covered.end() <= body.end())
            .then_some(Place::Inside)
    }
}

/// The `mode` parse of `old_text` with `edit` applied, built by reparsing only
/// the body the edit falls inside, or `None` when the reparser can't be sure
/// the result equals a fresh parse.
///
/// `old_green` and `old_errors` are the `mode` parse of `old_text`, and
/// `tokens` is the edited text's snapshot, such as [`TokenCache::edit`] leaves.
/// The errors returned are the old errors outside the body, the ones after it
/// moved by the edit's length change, and the body's new errors at their
/// place in the new text.
///
/// [`TokenCache::edit`]: crate::token_cache::TokenCache::edit
pub fn incremental_reparse_with(
    old_green: &GreenNode,
    old_errors: &[Diagnostic],
    old_text: &str,
    edit: &TextEdit,
    tokens: &TokenSnapshot,
    mode: ParseMode,
    parse_body_fn: fn(&mut Parser, SyntaxKind, Language, ParseMode) -> bool,
) -> Option<(GreenNode, Vec<Diagnostic>)> {
    // The parser stops reporting at its cap, so past it an error outside the
    // body can depend on how many the body has.
    if old_errors.len() >= MAX_ERRORS_PER_FILE {
        return None;
    }
    let removed = usize::from(edit.range.len());
    let new_len = old_text.len().checked_sub(removed)? + edit.new_text.len();
    if tokens.source().len() != new_len {
        return None;
    }
    debug_assert_eq!(
        tokens.source(),
        apply_edits(old_text, std::slice::from_ref(edit)),
        "the snapshot must hold the edited text's tokens",
    );

    let old_root = SyntaxNode::new_root(old_green.clone());
    let boundary = find_reparse_boundary(&old_root, edit.range, mode)?;
    let old_body = boundary.text_range();
    let interior = brace_interior(&boundary)?;
    let delta = edit.new_text.len() as i64 - removed as i64;
    let new_body = TextRange::new(old_body.start(), shift_size(old_body.end(), delta)?);
    let old_tokens = boundary
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .map(|token| token.kind());
    if !delimiters_pair_within_body(old_tokens) {
        return None;
    }

    let (body_tokens, body_diagnostics) = body_tokens(tokens, new_body)?;
    let (body_green, body_errors, body_height) = parse_body(
        boundary.kind(),
        tokens.source().get(std::ops::Range::from(new_body))?,
        body_tokens,
        &body_diagnostics,
        tokens.language(),
        mode,
        parse_body_fn,
    )?;
    // A body is parsed on its own, so its nesting budgets don't count the
    // levels around it. Every level of a budget opens a node, so a tree no
    // higher than the smallest budget reached none of them.
    let outer_height = boundary.ancestors().skip(1).count();
    if outer_height + body_height > MAX_NATIVE_DEPTH as usize {
        return None;
    }

    let new_green = boundary.replace_with(body_green);
    // The splice is the new text by construction: the body's tree covers
    // exactly the edited body text, which `parse_body` checks, and every
    // other token is the old tree's over the unchanged text. So the length
    // check is enough, and a keystroke costs the body, not a pass over the
    // whole file; debug builds and the property test compare the text.
    if usize::from(new_green.text_len()) != new_len {
        return None;
    }
    debug_assert_eq!(
        SyntaxNode::new_root(new_green.clone()).text().to_string(),
        tokens.source(),
        "a spliced tree must spell the edited text",
    );

    let mut errors: Vec<Diagnostic> = Vec::with_capacity(old_errors.len() + body_errors.len());
    for error in old_errors {
        match place_of(error, old_body, interior)? {
            Place::Before => errors.push(error.clone()),
            Place::Inside => {}
            Place::After => errors.push(rebase_diagnostic(error, delta)?),
        }
    }
    let body_start = i64::from(u32::from(new_body.start()));
    for error in &body_errors {
        errors.push(rebase_diagnostic(error, body_start)?);
    }
    if errors.len() >= MAX_ERRORS_PER_FILE {
        return None;
    }
    errors.sort_by_key(|e| (e.range.start(), e.range.end()));
    Some((new_green, errors))
}

