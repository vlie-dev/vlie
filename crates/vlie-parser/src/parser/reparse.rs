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
//! braces, a body whose subtree parse doesn't consume exactly its text, a
//! nesting that could reach a recursion budget in the whole file but not in the
//! body alone, or a spliced tree whose text differs from the new text. The
//! caller then parses the whole file.

use std::sync::Arc;

use rowan::{GreenNode, TextRange, TextSize};

pub use vlie_common::Language;
use vlie_common::depth::MAX_NATIVE_DEPTH;
use vlie_common::{Diagnostic, SyntaxKind};

use crate::lexer;
use crate::parser::core::Parser;
use crate::parser::token_source::TokenSource;
use crate::parser::tree_sink::TreeSink;
use crate::parser::{ParseMode, SyntaxNode};
use crate::token_cache::TokenSnapshot;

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

/// Slice `snapshot`'s tokens and body-relative diagnostics for
/// `body_start..body_start + body_len` when the range aligns on token
/// boundaries.
fn body_lexed_from_snapshot(
    snapshot: &TokenSnapshot,
    body_start: usize,
    body_len: usize,
) -> Option<(&[lexer::Token], Vec<Diagnostic>)> {
    let start = u32::try_from(body_start).ok()?;
    let end = u32::try_from(body_start.checked_add(body_len)?).ok()?;
    let offsets = snapshot.offsets();
    let tokens = snapshot.tokens();
    let first = offsets.partition_point(|&o| o < start);
    let last = offsets.partition_point(|&o| o < end);
    if first >= last || offsets[first] != start {
        return None;
    }
    let slice_end = offsets[last - 1].checked_add(tokens[last - 1].len)?;
    if slice_end != end {
        return None;
    }
    let body_diags = snapshot
        .diagnostics()
        .iter()
        .filter(|d| {
            let ds = u32::from(d.range.start());
            ds >= start && ds < end
        })
        .map(|d| shifted(d, -(i64::from(start))))
        .collect();
    Some((&tokens[first..last], body_diags))
}

/// Parse `text` as one body of `kind` in `mode`, reusing `snapshot`'s tokens
/// when aligned or lexing the body slice otherwise, and return its green tree,
/// errors and height only when the grammar entry consumed exactly `text` into
/// one `kind` node.
fn parse_body(
    kind: SyntaxKind,
    text: &str,
    body_start: usize,
    language: Language,
    mode: ParseMode,
    snapshot: Option<&TokenSnapshot>,
) -> Option<(GreenNode, Vec<Diagnostic>, usize)> {
    if let Some((tokens, diagnostics)) =
        snapshot.and_then(|snap| body_lexed_from_snapshot(snap, body_start, text.len()))
    {
        return parse_body_from_tokens(kind, text, tokens, &diagnostics, language, mode);
    }
    let lexed = match language {
        Language::Java => lexer::java::lex_slice(text),
        Language::Kotlin | Language::KotlinScript => lexer::kotlin::lex_slice(text),
        Language::Unknown | Language::Groovy | Language::Scala | Language::Clojure => return None,
    };
    parse_body_from_tokens(
        kind,
        text,
        &lexed.tokens,
        &lexed.diagnostics,
        language,
        mode,
    )
}

fn parse_body_from_tokens(
    kind: SyntaxKind,
    text: &str,
    tokens: &[lexer::Token],
    diagnostics: &[Diagnostic],
    language: Language,
    mode: ParseMode,
) -> Option<(GreenNode, Vec<Diagnostic>, usize)> {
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
    let (green, errors, height) =
        TreeSink::new(TokenSource::new(tokens, text), text, events).finish_measured();
    (green.kind() == crate::parser::VlieLang::kind_to_raw(kind)
        && u32::from(green.text_len()) as usize == text.len())
    .then_some((green, errors, height))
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

/// Move a diagnostic by `delta` bytes.
fn shifted(diagnostic: &Diagnostic, delta: i64) -> Diagnostic {
    let shift = |offset: TextSize| TextSize::from((i64::from(u32::from(offset)) + delta) as u32);
    let mut moved = diagnostic.clone();
    moved.range = TextRange::new(
        shift(diagnostic.range.start()),
        shift(diagnostic.range.end()),
    );
    moved
}

/// The `mode` parse of `old_text` with `edit` applied, built by reparsing only
/// the body the edit falls inside, or `None` when the reparser can't be sure
/// the result equals a fresh parse.
///
/// `old_green` and `old_errors` are the `mode` parse of `old_text`. The
/// errors returned are the old errors outside the body, the ones after it
/// moved by the edit's length change, and the body's new errors at their
/// place in the new text.
pub fn incremental_reparse(
    old_green: &GreenNode,
    old_errors: &[Diagnostic],
    old_text: &str,
    edit: &TextEdit,
    language: Language,
    mode: ParseMode,
) -> Option<(GreenNode, Vec<Diagnostic>)> {
    incremental_reparse_with_snapshot(old_green, old_errors, old_text, edit, language, mode, None)
}

/// [`incremental_reparse`] reusing `snapshot`'s tokens for the edited body
/// when available, avoiding a redundant body re-lex in query-driven reparses.
pub(crate) fn incremental_reparse_with_snapshot(
    old_green: &GreenNode,
    old_errors: &[Diagnostic],
    old_text: &str,
    edit: &TextEdit,
    language: Language,
    mode: ParseMode,
    snapshot: Option<&TokenSnapshot>,
) -> Option<(GreenNode, Vec<Diagnostic>)> {
    let old_root = SyntaxNode::new_root(old_green.clone());
    let boundary = find_reparse_boundary(&old_root, edit.range, mode)?;
    let body_range = boundary.text_range();

    let body_start = usize::from(body_range.start());
    let mut body_text = old_text[body_start..usize::from(body_range.end())].to_string();
    body_text.replace_range(
        usize::from(edit.range.start()) - body_start..usize::from(edit.range.end()) - body_start,
        &edit.new_text,
    );
    let (body_green, body_errors, body_height) = parse_body(
        boundary.kind(),
        &body_text,
        body_start,
        language,
        mode,
        snapshot,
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
    let new_len = old_text.len() - usize::from(edit.range.len()) + edit.new_text.len();
    if usize::from(new_green.text_len()) != new_len {
        return None;
    }
    debug_assert_eq!(
        SyntaxNode::new_root(new_green.clone()).text().to_string(),
        apply_edits(old_text, std::slice::from_ref(edit)),
        "a spliced tree must spell the edited text",
    );

    let delta = edit.new_text.len() as i64 - i64::from(u32::from(edit.range.len()));
    let mut errors: Vec<Diagnostic> = Vec::with_capacity(old_errors.len() + body_errors.len());
    for error in old_errors {
        if error.range.end() <= body_range.start() {
            errors.push(error.clone());
        } else if error.range.start() >= body_range.end() {
            errors.push(shifted(error, delta));
        }
    }
    errors.extend(body_errors.iter().map(|e| shifted(e, body_start as i64)));
    errors.sort_by_key(|e| (e.range.start(), e.range.end()));
    Some((new_green, errors))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{ParseMode, parse_java, parse_kotlin};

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
