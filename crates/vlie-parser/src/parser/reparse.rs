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
//! braces, a token that crosses an end of the body, a body whose subtree parse
//! doesn't consume exactly its text, an error that depends on text on both
//! sides of the body's end, or a file with more errors than the parser reports. The caller then parses
//! the whole file.

use std::sync::Arc;

use rowan::{GreenNode, TextRange};

pub use vlie_common::Language;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};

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
/// `BLOCK_STUB` nodes (REQ-9912). A Java stub can end before a member's
/// access modifier with its own brace still open, which declines the splice.
fn is_reparse_boundary(node: &SyntaxNode, mode: ParseMode) -> bool {
    // The root is the whole file, never a body.
    let Some(parent) = node.parent() else {
        return false;
    };
    if mode == ParseMode::Diet {
        // A diet tree stubs every body but a Kotlin `inline` function's,
        // which callers' analysis reads, so that body is parsed in the diet
        // tree too and reparses like a full one.
        return node.kind() == SyntaxKind::BLOCK_STUB
            || (node.kind() == SyntaxKind::KT_BLOCK && parent.kind() == SyntaxKind::KT_FUN_DECL);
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
/// and return its green tree and errors only when the grammar entry consumed
/// exactly `text` into one `kind` node.
fn parse_body(
    kind: SyntaxKind,
    text: &str,
    tokens: &[lexer::Token],
    diagnostics: &[Diagnostic],
    language: Language,
    mode: ParseMode,
) -> Option<(GreenNode, Vec<Diagnostic>)> {
    if !delimiters_pair_within_body(tokens) {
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
    let (green, errors) = TreeSink::new(TokenSource::new(tokens, text), text, events).finish();
    (green.kind() == crate::parser::VlieLang::kind_to_raw(kind)
        && u32::from(green.text_len()) as usize == text.len())
    .then_some((green, errors))
}

/// Whether a body's tokens open with `{`, pair every `(`, `[` and `{` with
/// its closer, and close the opening `{` only at the last token.
///
/// A body whose delimiters don't pair inside it would end at another place in
/// a fresh parse of the whole file: an extra `{` swallows the following
/// members, and an unclosed `(` lets recovery run past the body's `}`. The
/// parent structure then changes, and the splice can't equal a fresh parse
/// (SPC-0170's delimiter-balance rule). The body parser recovers from either
/// and consumes the text anyway, so the check comes before it.
fn delimiters_pair_within_body(tokens: &[lexer::Token]) -> bool {
    let significant: Vec<SyntaxKind> = tokens
        .iter()
        .map(|t| t.kind)
        .filter(|k| !k.is_trivia())
        .collect();
    if significant.first() != Some(&SyntaxKind::L_BRACE) {
        return false;
    }
    let mut open: Vec<SyntaxKind> = Vec::new();
    for (index, &kind) in significant.iter().enumerate() {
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
            return index == significant.len() - 1;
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

/// Where `error` stands to `body`, or `None` for one whose text or whose
/// reported position reaches across an end of it, as when javac reports a
/// construct before the body once it has read past it.
fn place_of(error: &Diagnostic, body: TextRange) -> Option<Place> {
    let context = error.context.as_deref();
    let at = context.and_then(|c| c.reported_at);
    let suppressed = context.and_then(|c| c.suppression_at);
    let replaced = context.and_then(|c| c.replacement.as_ref()).map(|r| r.range);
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
        body.contains_range(covered).then_some(Place::Inside)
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
    if old_errors.len() >= MAX_ERRORS_PER_FILE as usize {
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
    let delta = edit.new_text.len() as i64 - removed as i64;
    let new_body = TextRange::new(old_body.start(), shift_size(old_body.end(), delta)?);

    let (body_tokens, body_diagnostics) = body_tokens(tokens, new_body)?;
    // The full parse is this many levels deep at the body, or fewer, so a
    // body that stays under the recursion budget here stays under it there.
    let enclosing = boundary
        .ancestors()
        .map(|_| vlie_common::depth::enter())
        .collect::<Option<Vec<_>>>()?;
    let (body_green, body_errors) = parse_body(
        boundary.kind(),
        tokens.source().get(std::ops::Range::from(new_body))?,
        body_tokens,
        &body_diagnostics,
        tokens.language(),
        mode,
    )?;
    drop(enclosing);
    if body_errors.iter().any(|e| {
        matches!(
            e.kind,
            DiagnosticKind::JInternalLimit | DiagnosticKind::KInternalLimit
        )
    }) {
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
        match place_of(error, old_body)? {
            Place::Before => errors.push(error.clone()),
            Place::Inside => {}
            Place::After => errors.push(rebase_diagnostic(error, delta)?),
        }
    }
    let body_start = i64::from(u32::from(new_body.start()));
    for error in &body_errors {
        errors.push(rebase_diagnostic(error, body_start)?);
    }
    if errors.len() >= MAX_ERRORS_PER_FILE as usize {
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
                &["", "\"", "\"\"\"", "'", "\\", "/*", "*/", "$", "`", "\n", "{}", "é", ")", "@"],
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
    fn assert_every_edit_matches_or_declines(
        old: &str,
        language: Language,
        replacements: &[&str],
    ) {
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
        crate::parser::tests::on_worker_stack(move || {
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
                    let modes =
                        [ParseMode::Full, ParseMode::Diet].map(|m| (m, fresh_in(&old, language, m)));
                    let at = old.find("x =").unwrap();
                    let edit = edit_of(at..at + 1, "renamed");
                    assert_edit_matches_or_declines(&old, &modes, &edit, language);
                }
            }
        });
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
