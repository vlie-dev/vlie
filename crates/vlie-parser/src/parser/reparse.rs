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

pub use vlie_common::Language;
use vlie_common::depth::MAX_NATIVE_DEPTH;
use vlie_common::{Diagnostic, SyntaxKind};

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
fn brace_interior(node: &SyntaxNode) -> Option<TextRange> {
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
) -> Option<(GreenNode, Vec<Diagnostic>, usize)> {
    if !delimiters_pair_within_body(tokens.iter().map(|t| t.kind)) {
        return None;
    }
    let mut p = Parser::new(TokenSource::new(tokens, text), mode);
    if language == Language::Java {
        p.report_one_error_per_fault(lexer::java::lexer_faults(diagnostics));
    }
    match (kind, mode) {
        (SyntaxKind::BLOCK, ParseMode::Full) => {
            crate::parser::java::statements::parse_body(&mut p);
        }
        (SyntaxKind::BLOCK_STUB, ParseMode::Diet) if language == Language::Java => {
            crate::parser::java::statements::parse_body(&mut p);
        }
        (SyntaxKind::BLOCK_STUB, ParseMode::Diet) => {
            p.diet_skip_block();
        }
        (SyntaxKind::KT_BLOCK, ParseMode::Full) => {
            crate::parser::kotlin::statements::parse_block(&mut p);
        }
        // A diet tree holds a `KT_BLOCK` only for an `inline` function's body, which stays
        // in full with every declaration inside it.
        (SyntaxKind::KT_BLOCK, ParseMode::Diet) => {
            p.with_full_bodies(crate::parser::kotlin::statements::parse_block);
        }
        _ => return None,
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
pub fn incremental_reparse(
    old_green: &GreenNode,
    old_errors: &[Diagnostic],
    old_text: &str,
    edit: &TextEdit,
    tokens: &TokenSnapshot,
    mode: ParseMode,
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

#[cfg(test)]
mod tests {
    use rowan::TextSize;

    use super::*;
    use crate::parser::{ParseMode, parse_java, parse_kotlin};

    /// [`super::incremental_reparse`] with a fresh lex of the edited text.
    fn incremental_reparse(
        old_green: &GreenNode,
        old_errors: &[Diagnostic],
        old_text: &str,
        edit: &TextEdit,
        language: Language,
        mode: ParseMode,
    ) -> Option<(GreenNode, Vec<Diagnostic>)> {
        let new_text = apply_edits(old_text, std::slice::from_ref(edit));
        let tokens = TokenSnapshot::lex(language, new_text.into());
        super::incremental_reparse(old_green, old_errors, old_text, edit, &tokens, mode)
    }

    /// The `mode` parse of `text` as a green tree and sorted errors.
    fn fresh_in(text: &str, language: Language, mode: ParseMode) -> (GreenNode, Vec<Diagnostic>) {
        let (green, mut errors) = match language {
            Language::Java => {
                let parse = parse_java(text, mode);
                (parse.green().clone(), parse.errors().to_vec())
            }
            _ => {
                let parse = parse_kotlin(text, mode);
                (parse.green().clone(), parse.errors().to_vec())
            }
        };
        errors.sort_by_key(|e| (e.range.start(), e.range.end()));
        (green, errors)
    }

    /// The full parse of `text` as a green tree and sorted errors.
    fn fresh(text: &str, language: Language) -> (GreenNode, Vec<Diagnostic>) {
        fresh_in(text, language, ParseMode::Full)
    }

    /// Reparse `old` in `mode` with the edit that replaces `needle` with
    /// `replacement`, and assert the result equals a fresh parse of the new
    /// text (REQ-1039).
    fn assert_matches_fresh_in(
        old: &str,
        needle: &str,
        replacement: &str,
        language: Language,
        mode: ParseMode,
    ) {
        let start = old.find(needle).expect("needle in the old text");
        let edit = TextEdit::new(
            TextRange::new(
                TextSize::from(start as u32),
                TextSize::from((start + needle.len()) as u32),
            ),
            replacement,
        );
        let (old_green, old_errors) = fresh_in(old, language, mode);
        let new_text = apply_edits(old, std::slice::from_ref(&edit));
        let (expected_green, expected_errors) = fresh_in(&new_text, language, mode);
        let (green, errors) =
            incremental_reparse(&old_green, &old_errors, old, &edit, language, mode)
                .expect("an edit inside a body reparses incrementally");
        assert_eq!(green, expected_green, "tree differs from a fresh parse");
        assert_eq!(errors, expected_errors, "errors differ from a fresh parse");
    }

    fn assert_matches_fresh(old: &str, needle: &str, replacement: &str, language: Language) {
        assert_matches_fresh_in(old, needle, replacement, language, ParseMode::Full);
    }

    /// A body parsed alone starts with the whole native budget, which the
    /// declarations around it have used a part of in a fresh parse. Where that
    /// could change the result, the whole file is parsed (REQ-1039, REQ-9889).
    #[test]
    fn a_body_nested_near_a_recursion_budget_is_not_reparsed_alone() {
        for (language, method) in [
            (Language::Java, "void f() { a(); }"),
            (Language::Kotlin, "fun f() { a() }"),
        ] {
            for (levels, is_reparsed) in [(20, true), (200, false)] {
                let old = format!(
                    "{}{method}{}",
                    "class A { ".repeat(levels),
                    "}".repeat(levels)
                );
                let at = TextSize::from(old.find("a()").expect("the call") as u32);
                let edit = TextEdit::new(TextRange::at(at, TextSize::from(1)), "b");
                let (green, errors) = fresh(&old, language);
                let reparsed =
                    incremental_reparse(&green, &errors, &old, &edit, language, ParseMode::Full);
                assert_eq!(reparsed.is_some(), is_reparsed, "{language:?} x {levels}");
            }
        }
    }

    /// An edit inside a skipped body re-lexes that body's stub in the diet
    /// tree, to the tree a fresh diet parse produces (REQ-9912, REQ-1039).
    #[test]
    fn diet_edit_inside_a_body_stub_matches_a_fresh_diet_parse() {
        assert_matches_fresh_in(
            "class A { void m() { int x = 1; } int f; }",
            "1",
            "foo(2)",
            Language::Java,
            ParseMode::Diet,
        );
        assert_matches_fresh_in(
            "class A {\n  fun f() {\n    val x = 1\n  }\n}\n",
            "1",
            "listOf(2)",
            Language::Kotlin,
            ParseMode::Diet,
        );
    }

    /// A Kotlin `inline` function keeps its body in the diet tree, and an
    /// edit inside it reparses that body to the tree a fresh diet parse
    /// produces (REQ-9912, REQ-1039).
    #[test]
    fn diet_edit_inside_an_inline_body_matches_a_fresh_diet_parse() {
        assert_matches_fresh_in(
            "inline fun f(block: () -> Unit) {\n    val x = 1\n    block()\n}\nfun g() {\n    val y = 2\n}\n",
            "1",
            "listOf(2)",
            Language::Kotlin,
            ParseMode::Diet,
        );
    }

    /// The local properties of an `inline` body stay in full, so an edit to their
    /// initializers and delegates reparses to the tree a fresh diet parse produces.
    #[test]
    fn diet_edit_inside_an_inline_body_local_property_matches_a_fresh_diet_parse() {
        let old = "inline fun f(block: () -> Unit): Int {\n    val x = compute(1)\n    val d by lazy { 2 }\n    var v = x\n    return v + d\n}\nfun g() {}\n";
        for (needle, replacement) in [
            ("compute(1)", "compute(1, 2)"),
            ("lazy { 2 }", "lazy { 3 }"),
            ("v + d", "d + v"),
        ] {
            assert_matches_fresh_in(old, needle, replacement, Language::Kotlin, ParseMode::Diet);
        }
    }

    /// An edit that unbalances a stub's braces would end the stub elsewhere in
    /// a fresh diet parse, so the reparser declines (REQ-1039).
    #[test]
    fn diet_edit_that_unbalances_a_stub_declines() {
        let old = "class A { void m() { int x = 1; } int f; }";
        let start = old.find("1").unwrap() as u32;
        let edit = TextEdit::new(TextRange::new(start.into(), (start + 1).into()), "{");
        let (green, errors) = fresh_in(old, Language::Java, ParseMode::Diet);
        assert!(
            incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Diet)
                .is_none()
        );
    }

    #[test]
    fn diet_edit_that_exposes_a_java_member_declines() {
        let old = "class A { void a() { int x; } void c() {} }";
        let start = old.find("int x;").unwrap() as u32;
        // The stub's delimiters still pair, but the access modifier changes its boundary.
        let (green, errors) = fresh_in(old, Language::Java, ParseMode::Diet);
        for prefix in ["", "@Override final "] {
            let edit = TextEdit::new(
                TextRange::empty(start.into()),
                format!("{prefix}public void b() {{}}"),
            );
            assert!(
                incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Diet)
                    .is_none(),
                "{prefix}"
            );
        }
    }

    #[test]
    fn diet_edit_that_closes_a_recovered_java_body_declines() {
        let old = "class A { void a() { { call(); } public void b() {} }";
        let start = old.find("{ call()").unwrap() as u32;
        // Deleting the inner opener makes its closer end the method body.
        let edit = TextEdit::new(TextRange::new(start.into(), (start + 1).into()), "");
        let (green, errors) = fresh_in(old, Language::Java, ParseMode::Diet);
        assert_eq!(errors.len(), 1);
        assert!(
            incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Diet)
                .is_none()
        );
    }

    #[test]
    fn apply_edits_replaces_in_order() {
        let edits = [
            TextEdit::new(TextRange::new(0.into(), 1.into()), "X"),
            TextEdit::new(TextRange::new(5.into(), 6.into()), "Y"),
        ];
        assert_eq!(apply_edits("abcdef", &edits), "XbcdeY");
    }

    #[test]
    fn apply_edits_skips_an_overlapping_edit() {
        let edits = [
            TextEdit::new(TextRange::new(1.into(), 3.into()), "X"),
            TextEdit::new(TextRange::new(2.into(), 4.into()), "Y"),
        ];
        assert_eq!(apply_edits("abcdef", &edits), "aXdef");
    }

    /// The range of `needle`'s one occurrence in `text`.
    fn range_of(text: &str, needle: &str) -> TextRange {
        let mut found = text.match_indices(needle);
        let (start, _) = found.next().expect("needle in the text");
        assert!(found.next().is_none(), "{needle} occurs twice");
        TextRange::at(TextSize::of(&text[..start]), TextSize::of(needle))
    }

    /// Assert that in `mode` an edit of `needle` picks the body whose braces
    /// enclose exactly `interior`, and reparses to a fresh parse (REQ-1693,
    /// REQ-1039).
    fn assert_picks_body(
        old: &str,
        needle: &str,
        replacement: &str,
        interior: &str,
        language: Language,
        mode: ParseMode,
    ) {
        let (green, _) = fresh_in(old, language, mode);
        let root = SyntaxNode::new_root(green);
        let boundary = find_reparse_boundary(&root, range_of(old, needle), mode)
            .unwrap_or_else(|| panic!("no boundary around {needle} in {old}"));
        assert_eq!(
            brace_interior(&boundary),
            Some(range_of(old, interior)),
            "{mode:?} edit of {needle} in {old}"
        );
        assert_matches_fresh_in(old, needle, replacement, language, mode);
    }

    /// Of two nested bodies, an edit inside the inner one picks it, and an
    /// edit that also covers the outer body's own text picks the outer one
    /// (REQ-1693).
    fn assert_picks_innermost_body(old: &str, inner: &str, outer: &str, language: Language) {
        let full = ParseMode::Full;
        assert_picks_body(old, "111", "f(2)", inner, language, full);
        let start = usize::from(range_of(old, "111").start());
        let end = usize::from(range_of(old, "222").end());
        // Both numbers change, and the braces between them stay.
        let covering = &old[start..end];
        let changed = covering.replace("111", "333").replace("222", "444");
        assert_picks_body(old, covering, &changed, outer, language, full);
    }

    #[test]
    fn java_edit_in_an_anonymous_class_method_picks_the_inner_body() {
        assert_picks_innermost_body(
            "class A { void m() { Runnable r = new Runnable() { public void run() { int x = 111; } }; int y = 222; } }",
            " int x = 111; ",
            " Runnable r = new Runnable() { public void run() { int x = 111; } }; int y = 222; ",
            Language::Java,
        );
    }

    #[test]
    fn java_edit_in_a_local_class_method_picks_the_inner_body() {
        assert_picks_innermost_body(
            "class A { void m() { class B { void g() { int x = 111; } } int y = 222; } }",
            " int x = 111; ",
            " class B { void g() { int x = 111; } } int y = 222; ",
            Language::Java,
        );
    }

    #[test]
    fn java_edit_in_a_local_class_constructor_picks_the_inner_body() {
        assert_picks_innermost_body(
            "class A { A() { class B { B() { int x = 111; } } int y = 222; } }",
            " int x = 111; ",
            " class B { B() { int x = 111; } } int y = 222; ",
            Language::Java,
        );
    }

    #[test]
    fn kotlin_edit_in_an_object_expression_function_picks_the_inner_body() {
        assert_picks_innermost_body(
            "fun m() {\n  val r = object : Runnable {\n    override fun run() { val x = 111 }\n  }\n  val y = 222\n}\n",
            " val x = 111 ",
            "\n  val r = object : Runnable {\n    override fun run() { val x = 111 }\n  }\n  val y = 222\n",
            Language::Kotlin,
        );
    }

    #[test]
    fn kotlin_edit_in_a_local_function_picks_the_inner_body() {
        assert_picks_innermost_body(
            "fun m() {\n  fun g() { val x = 111 }\n  val y = 222\n}\n",
            " val x = 111 ",
            "\n  fun g() { val x = 111 }\n  val y = 222\n",
            Language::Kotlin,
        );
    }

    #[test]
    fn kotlin_edit_in_a_local_secondary_constructor_picks_the_inner_body() {
        assert_picks_innermost_body(
            "fun m() {\n  class B { constructor() { val x = 111 } }\n  val y = 222\n}\n",
            " val x = 111 ",
            "\n  class B { constructor() { val x = 111 } }\n  val y = 222\n",
            Language::Kotlin,
        );
    }

    /// A diet tree keeps an `inline` function's body in full, local functions
    /// included, so those nest there too (REQ-1693, REQ-9912).
    #[test]
    fn diet_edit_in_a_local_function_of_an_inline_body_picks_the_inner_body() {
        assert_picks_body(
            "inline fun m() {\n  fun g() { val x = 111 }\n  val y = 222\n}\n",
            "111",
            "f(2)",
            " val x = 111 ",
            Language::Kotlin,
            ParseMode::Diet,
        );
    }

    /// A one-character edit inside a Java method body reparses to the tree a
    /// fresh parse produces (REQ-9883, REQ-1039).
    #[test]
    fn java_edit_inside_a_method_body_matches_a_fresh_parse() {
        assert_matches_fresh(
            "class A { void m() { int x = 1; } int f; }",
            "1",
            "2",
            Language::Java,
        );
    }

    /// An edit that introduces a syntax error inside a body reports exactly the
    /// errors a fresh parse reports, at the same places (REQ-9883, REQ-1039).
    #[test]
    fn java_edit_that_breaks_a_body_reports_fresh_errors() {
        assert_matches_fresh(
            "class A { void m() { int x = 1; } void n() { foo(; } }",
            "int x = 1;",
            "int x = ;",
            Language::Java,
        );
    }

    /// A Kotlin function body reparses the same way (REQ-9883, REQ-1039).
    #[test]
    fn kotlin_edit_inside_a_function_body_matches_a_fresh_parse() {
        assert_matches_fresh(
            "fun f() {\n    val x = 1\n}\nfun g() = 2\n",
            "1",
            "x + 2",
            Language::Kotlin,
        );
    }

    /// Every one-character replacement and deletion at every position inside
    /// the bodies of a Java and a Kotlin file either declines or equals a
    /// fresh parse, so no position yields a tree that differs (REQ-1039).
    #[test]
    fn every_edit_inside_bodies_matches_a_fresh_parse_or_declines() {
        let cases = [
            (
                "class A {\n  int f(int a) {\n    if (a > 0) { return a * 2; }\n    String s = \"x\" + a;\n    return s.length();\n  }\n  A() { this.g(); }\n  void g() {}\n}\n",
                Language::Java,
            ),
            (
                "class A {\n  fun f(a: Int): Int {\n    if (a > 0) { return a * 2 }\n    val s = \"x$a\"\n    return s.length\n  }\n}\nfun g() {\n  listOf(1, 2).map { it + 1 }\n}\n",
                Language::Kotlin,
            ),
        ];
        for (old, language) in cases {
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let (old_green, old_errors) = fresh_in(old, language, mode);
                for (offset, _) in old.char_indices() {
                    for replacement in ["", "x", "(", "}", "{", ";"] {
                        let len = old[offset..].chars().next().map_or(0, char::len_utf8);
                        let edit = TextEdit::new(
                            TextRange::new(
                                TextSize::from(offset as u32),
                                TextSize::from((offset + len) as u32),
                            ),
                            replacement,
                        );
                        let Some((green, errors)) = incremental_reparse(
                            &old_green,
                            &old_errors,
                            old,
                            &edit,
                            language,
                            mode,
                        ) else {
                            continue;
                        };
                        let new_text = apply_edits(old, std::slice::from_ref(&edit));
                        let (expected_green, expected_errors) = fresh_in(&new_text, language, mode);
                        assert_eq!(
                            green, expected_green,
                            "{mode:?} tree differs for {new_text:?}"
                        );
                        assert_eq!(
                            errors, expected_errors,
                            "{mode:?} errors differ for {new_text:?}"
                        );
                    }
                }
            }
        }
    }

    /// Edits at every position of files whose bodies hold templates, text
    /// blocks and comments, and of files with faults before, inside and after
    /// a body, either decline or equal a fresh parse, errors and the offsets
    /// they carry included (REQ-1039).
    #[test]
    fn every_edit_of_literals_comments_and_broken_files_matches_or_declines() {
        let java = [
            "class A {\n  void f() {\n    String t = \"\"\"\n      a\\\"b\n      \"\"\"; /* c */ // d\n  }\n  void g() { int y; }\n  String z = \"\"\"\n    z\n    \"\"\";\n}\n",
            "class A {\n  void f() { int a = 1; }\n  void g() { var a = 1, b; foo(; }\n  void h() { var c = 1, d; }\n  int ;\n}\n",
            "class A { void e( { }\n  void f() { char c = 'x'; }\n  void g() { \"u\n } }\n",
            "class A {\n  void f() { int a = 1; }\n  String s = \"\"\"\n   open\n",
            "class A { int \\u00e9; void f() { int \\u0061 = '\\u12'; } void g() {} }",
        ];
        let kotlin = [
            "class A {\n  fun f(a: Int) {\n    val s = \"x${a + \"y$a\"}z\"\n    val r = \"\"\"q$a \"\" ${ a }\"\"\"\n    /* c /* d */ */ // e\n  }\n  val z = \"${1}\"\n}\n",
            "fun f() { val a = 1 }\nfun g() { foo(1 }\nfun h() { val s = \"\"\"r\"\"\" }\nval ;\n",
            "fun f( { }\nfun g() { val c = 'x' }\nfun h() { \"u\n }\nval `a b` = `c\n",
        ];
        let cases = java
            .iter()
            .map(|text| (*text, Language::Java))
            .chain(kotlin.iter().map(|text| (*text, Language::Kotlin)));
        for (old, language) in cases {
            assert_every_edit_matches_or_declines(
                old,
                language,
                &[
                    "", "\"", "\"\"\"", "'", "\\", "/*", "*/", "$", "`", "\n", "{}", "é", ")", "@",
                ],
            );
        }
    }

    /// A file with more faults than the parser reports keeps equal to a fresh
    /// parse when an edit adds or removes one (REQ-1039, REQ-1745).
    #[test]
    fn edits_around_the_error_cap_match_or_decline() {
        for faults in [98, 99, 100, 101] {
            let java = format!(
                "class A {{\n void f() {{ int x = 1; }}\n void g() {{ {} }}\n void h() {{ int y = 1; }}\n}}\n",
                "int = 1; ".repeat(faults)
            );
            let kotlin = format!(
                "fun f() {{ val x = 1 }}\nfun g() {{ {} }}\nfun h() {{ val y = 1 }}\n",
                "val = 1; ".repeat(faults)
            );
            for (old, language) in [(java, Language::Java), (kotlin, Language::Kotlin)] {
                let modes =
                    [ParseMode::Full, ParseMode::Diet].map(|m| (m, fresh_in(&old, language, m)));
                for name in ["x", "y"] {
                    let at = old.find(&format!(" {name} =")).unwrap() + 1;
                    let edit = edit_of(at..at + 1, "");
                    assert_edit_matches_or_declines(&old, &modes, &edit, language);
                }
            }
        }
    }

    /// Insert each replacement before every character of `old`, and replace the
    /// character with it.
    fn assert_every_edit_matches_or_declines(old: &str, language: Language, replacements: &[&str]) {
        let modes = [ParseMode::Full, ParseMode::Diet].map(|m| (m, fresh_in(old, language, m)));
        for (offset, c) in old.char_indices() {
            for replacement in replacements {
                for end in [offset, offset + c.len_utf8()] {
                    let edit = edit_of(offset..end, replacement);
                    assert_edit_matches_or_declines(old, &modes, &edit, language);
                }
            }
        }
    }

    fn edit_of(range: std::ops::Range<usize>, replacement: &str) -> TextEdit {
        let at = |offset: usize| TextSize::try_from(offset).unwrap();
        TextEdit::new(TextRange::new(at(range.start), at(range.end)), replacement)
    }

    /// Compare each mode's reparse of `edit` with a fresh parse. `modes` holds
    /// the parse of `old` in each.
    fn assert_edit_matches_or_declines(
        old: &str,
        modes: &[(ParseMode, (GreenNode, Vec<Diagnostic>)); 2],
        edit: &TextEdit,
        language: Language,
    ) {
        for (mode, (green, errors)) in modes {
            let Some(reparsed) = incremental_reparse(green, errors, old, edit, language, *mode)
            else {
                continue;
            };
            let new_text = apply_edits(old, std::slice::from_ref(edit));
            assert_eq!(
                reparsed,
                fresh_in(&new_text, language, *mode),
                "{mode:?} reparse differs for {new_text:?} from {old:?}"
            );
        }
    }

    /// A body parsed alone starts with the whole recursion budget, and a fresh
    /// parse has spent some of it on the constructs around the body, so a body
    /// that fits only alone declines (REQ-1039, REQ-9889).
    #[test]
    fn edits_around_the_recursion_budget_match_or_decline() {
        let limit = vlie_common::depth::MAX_DEPTH as usize;
        crate::parser::tests::on_default_stack(move || {
            for parens in [limit - 60, limit - 20, limit - 3, limit] {
                let nested = format!("{}1{}", "(".repeat(parens), ")".repeat(parens));
                let java = format!(
                    "class A {{ {} int x = {nested}; {} }}",
                    "void f() { class B { void g() {".repeat(5),
                    "} } }".repeat(5)
                );
                let kotlin = format!(
                    "{} val x = {nested} {}",
                    "fun f() { g { ".repeat(5),
                    "} }".repeat(5)
                );
                for (old, language) in [(java, Language::Java), (kotlin, Language::Kotlin)] {
                    let modes = [ParseMode::Full, ParseMode::Diet]
                        .map(|m| (m, fresh_in(&old, language, m)));
                    let at = old.find("x =").unwrap();
                    let edit = edit_of(at..at + 1, "renamed");
                    assert_edit_matches_or_declines(&old, &modes, &edit, language);
                }
            }
        });
    }

    /// Recovery from an unfinished `record` header skips to the end of the
    /// file, the body's own `}` included, so the reparser declines (REQ-9441,
    /// REQ-1039).
    #[test]
    fn edit_whose_recovery_swallows_the_body_brace_declines() {
        let old = "class A {\n  void f() {\n    Object v = 1;\n  }\n}\n";
        let at = old.find("Object").unwrap();
        let edit = edit_of(at..at, "record ");
        let (green, errors) = fresh(old, Language::Java);
        assert!(
            incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Full)
                .is_none()
        );
    }

    /// The parser around a body reports on its `{`, here the missing `(` of
    /// the declaration before it. Parsing the body alone can't find that
    /// again, so the reparser declines (REQ-9441, REQ-1039).
    #[test]
    fn edit_of_a_body_with_an_error_on_its_brace_declines() {
        let old = "class F { void f()class class @A <switch  { int x = 1; } }\n";
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let edit = edit_of(old.find('1').unwrap()..old.find('1').unwrap() + 1, "2");
            let (green, errors) = fresh_in(old, Language::Java, mode);
            assert!(
                incremental_reparse(&green, &errors, old, &edit, Language::Java, mode).is_none(),
                "{mode:?}"
            );
        }
    }

    /// A function body parses the same whatever surrounds it: an `if` whose
    /// recovery code would name its errors, or an interface or class body
    /// that decides which declarations need no body (REQ-9883, REQ-1039).
    #[test]
    fn edit_in_a_body_ignores_the_context_around_it() {
        for (old, language) in [
            (
                "fun f() {if fun init { \n <   val v = 111 }\n}\n",
                Language::Kotlin,
            ),
            (
                "fun f() { if (a) fun g() {\n <   val v = 111 } }\n",
                Language::Kotlin,
            ),
            (
                "interface I {\n  fun f() {\n    fun g()\n    val v = 111\n  }\n}\n",
                Language::Kotlin,
            ),
            (
                "class A {\n  fun f() {\n    constructor(1)\n    val v = 111\n  }\n}\n",
                Language::Kotlin,
            ),
            (
                "interface I {\n  default void f() {\n    class B { void g(); }\n    int v = 111;\n  }\n}\n",
                Language::Java,
            ),
        ] {
            assert_matches_fresh(old, "111", "< 2", language);
        }
    }

    /// A diet tree stubs what is inside a named function expression outside
    /// every `inline` body, the signature of an `inline` function included, so
    /// its block is no boundary (REQ-9912, REQ-1039).
    #[test]
    fn diet_edit_in_a_named_function_expression_declines() {
        for old in [
            "const val p = fun f() { val v = 1; g(111) }\n",
            "inline fun f(a: Any = fun g() { val v = 1; h(111) }) {}\n",
            "inline fun f(@A(fun g() { val v = 1; h(111) }) a: Int) {}\n",
        ] {
            let at = old.find("111").unwrap();
            let (green, errors) = fresh_in(old, Language::Kotlin, ParseMode::Diet);
            let edit = edit_of(at..at + 3, "2");
            let reparsed = incremental_reparse(
                &green,
                &errors,
                old,
                &edit,
                Language::Kotlin,
                ParseMode::Diet,
            );
            assert!(reparsed.is_none(), "{old}");
        }
    }

    /// An `inline` function's expression body is kept in full as a block body
    /// is, so a function expression's block in it is a boundary (REQ-1693).
    #[test]
    fn diet_edit_in_an_inline_expression_body_picks_the_inner_body() {
        assert_picks_body(
            "inline fun f() = run(fun g() { val x = 111 })\n",
            "111",
            "f(2)",
            " val x = 111 ",
            Language::Kotlin,
            ParseMode::Diet,
        );
    }

    /// Recovery skipped the `{` after `x`, so the tree closes the class one
    /// brace before a count does. Removing it makes `skip` a top-level method
    /// and the file a compact compilation unit (REQ-9441, REQ-1039).
    #[test]
    fn edit_of_a_body_with_a_skipped_brace_declines() {
        let old = "class T { void f() { switch (o) { x{ } } } void skip() {} }\n";
        let at = old.find("x{").unwrap() + 1;
        let (green, errors) = fresh(old, Language::Java);
        assert!(
            incremental_reparse(
                &green,
                &errors,
                old,
                &edit_of(at..at + 1, ""),
                Language::Java,
                ParseMode::Full
            )
            .is_none()
        );
    }

    /// Typing `}//` closes a body early and comments out its old `}`, so the
    /// body ends before the comment (REQ-9441, REQ-1039).
    #[test]
    fn edit_that_comments_out_the_body_brace_declines() {
        for (old, language) in [
            ("class A { A(int x) {} }\n", Language::Java),
            ("fun f() {}\n", Language::Kotlin),
        ] {
            let at = old.find("{}").unwrap() + 1;
            let edit = edit_of(at..at, "}//");
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let (green, errors) = fresh_in(old, language, mode);
                assert!(
                    incremental_reparse(&green, &errors, old, &edit, language, mode).is_none(),
                    "{language:?} {mode:?}"
                );
            }
        }
    }

    /// An edit that touches a body's brace changes the structure outside the
    /// body, so the reparser declines (REQ-1039).
    #[test]
    fn edit_on_a_body_brace_declines() {
        let old = "class A { void m() { int x = 1; } }";
        let start = old.find("{ int").unwrap() as u32;
        let edit = TextEdit::new(TextRange::new(start.into(), (start + 1).into()), "");
        let (green, errors) = fresh(old, Language::Java);
        assert!(
            incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Full)
                .is_none()
        );
    }

    /// An edit outside every body, such as in a signature, declines, because
    /// only bodies are reparse boundaries (REQ-1039).
    #[test]
    fn edit_in_a_signature_declines() {
        let old = "class A { void m(int a) { } }";
        let start = old.find("int a").unwrap() as u32;
        let edit = TextEdit::new(TextRange::new(start.into(), (start + 3).into()), "long");
        let (green, errors) = fresh(old, Language::Java);
        assert!(
            incremental_reparse(&green, &errors, old, &edit, Language::Java, ParseMode::Full)
                .is_none()
        );
    }
}
