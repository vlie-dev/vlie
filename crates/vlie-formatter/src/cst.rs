// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared CST-to-IR lowering helpers used by both the Java and Kotlin
//! frontends.
//!
//! Keeps token emission, verbatim slicing, comment wrapping, delimited lists,
//! and block-body layout uniform across languages without leaking any language
//! knowledge into [`crate::printer`].

mod lists;

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::{SyntaxNode, SyntaxToken, VlieLang};

pub(crate) type SyntaxElement = rowan::SyntaxElement<VlieLang>;

use crate::comments::Comments;
use crate::ir::{FormatElement, line_suffix_boundary, list, source_text, space, verbatim};

pub(crate) use self::lists::{format_argument_list, format_brace_body, format_delimited_list};

/// Maximum CST recursion depth before falling back to verbatim slicing so
/// pathological nesting never overflows the stack (`REQ-9889`).
pub(crate) const MAX_FORMAT_DEPTH: usize = 256;

/// Returns whether `token` is non-trivia, non-EOF content.
pub(crate) fn is_significant_token(token: &SyntaxToken) -> bool {
    let kind = token.kind();
    !kind.is_trivia() && kind != SyntaxKind::EOF
}

/// Returns whether `node` contains at least one significant token.
pub(crate) fn has_significant_tokens(node: &SyntaxNode, comments: &Comments) -> bool {
    comments.trimmed_range(node).is_some()
}

/// Collects direct non-trivia, non-EOF children (nodes and tokens) of `node`.
pub(crate) fn significant_children(node: &SyntaxNode) -> Vec<SyntaxElement> {
    node.children_with_tokens()
        .filter(|el| match el {
            NodeOrToken::Node(_) => true,
            NodeOrToken::Token(tok) => is_significant_token(tok),
        })
        .collect()
}

/// Emits one significant token with its attached token-level comments.
/// Multi-line string literals and text blocks emit verbatim (`REQ-1422`).
pub(crate) fn format_token(token: &SyntaxToken, comments: &Comments) -> FormatElement {
    let text = token.text();
    let range = token.text_range();
    let inner = if matches!(
        token.kind(),
        SyntaxKind::TEXT_BLOCK | SyntaxKind::STRING_LITERAL
    ) {
        verbatim(text, range)
    } else {
        source_text(text, range)
    };
    let mut trailing = comments.format_token_trailing(token);
    // A token's suffix belongs before the next operand, even in tight
    // constructs such as member access and negated Kotlin keywords.
    if matches!(trailing.last(), Some(FormatElement::LineSuffix(_)))
        && let Some(next) =
            std::iter::successors(next_token_of(token), next_token_of).find(is_significant_token)
        && !allows_preceding_line_suffix(&NodeOrToken::Token(next))
    {
        trailing.push(line_suffix_boundary());
    }
    with_comments(comments.format_token_leading(token), inner, trailing)
}

/// Emits a verbatim node's trimmed source span byte-for-byte while preserving
/// its attached outer leading and trailing comments (`REQ-1422`, `REQ-1421`).
pub(crate) fn format_verbatim_node(
    node: &SyntaxNode,
    source: &str,
    comments: &Comments,
) -> FormatElement {
    let inner = if let Some(range) = comments.trimmed_range(node) {
        match source.get(std::ops::Range::<usize>::from(range)) {
            Some(slice) => verbatim(slice, range),
            None => verbatim(node.text().to_string(), node.text_range()),
        }
    } else {
        list(comments.format_dangling(node))
    };
    wrap_comments(node, comments, inner)
}

/// Wraps a lowered node body with the node's leading and trailing comments.
pub(crate) fn wrap_comments(
    node: &SyntaxNode,
    comments: &Comments,
    inner: FormatElement,
) -> FormatElement {
    with_comments(
        comments.format_leading(node),
        inner,
        comments.format_trailing(node),
    )
}

fn with_comments(
    mut leading: Vec<FormatElement>,
    inner: FormatElement,
    trailing: Vec<FormatElement>,
) -> FormatElement {
    // Avoid allocating a singleton list for every uncommented node and token.
    if leading.is_empty() && trailing.is_empty() {
        return inner;
    }
    leading.push(inner);
    leading.extend(trailing);
    list(leading)
}

/// Returns whether a trailing `LineSuffix` may stay queued across `el` (only
/// terminating punctuation `,` and `;`).
pub(crate) fn allows_preceding_line_suffix(el: &SyntaxElement) -> bool {
    matches!(
        el,
        NodeOrToken::Token(tok) if matches!(tok.kind(), SyntaxKind::COMMA | SyntaxKind::SEMICOLON)
    )
}

/// Whether the `ERROR` region `item` starts on the line where `prev` ends. In
/// Kotlin a line break there would end the statement the region interrupts,
/// so the next parse would read the region as code of its own.
pub(crate) fn error_continues_line(
    prev: Option<&SyntaxNode>,
    item: &SyntaxElement,
    comments: &Comments,
) -> bool {
    match (prev, item) {
        (Some(prev), NodeOrToken::Node(error)) if error.kind() == SyntaxKind::ERROR => {
            crate::comments::newlines_between_nodes(prev, error, comments) == 0
        }
        _ => false,
    }
}

/// Recovery can split one expression, even a string, across sibling nodes.
/// Preserve their intervening trivia and attach only the outer comments.
pub(crate) fn verbatim_run(
    run: &[SyntaxElement],
    source: &str,
    comments: &Comments,
) -> Option<FormatElement> {
    let [NodeOrToken::Node(first), .., NodeOrToken::Node(last)] = run else {
        return None;
    };
    let range = comments
        .trimmed_range(first)?
        .cover(comments.trimmed_range(last)?);
    let text = source.get(std::ops::Range::<usize>::from(range))?;
    Some(with_comments(
        comments.format_leading(first),
        verbatim(text, range),
        comments.format_trailing(last),
    ))
}

/// Formats an arbitrary sequence of direct children with deterministic
/// token-boundary spacing rules, emitting any dangling comments before the
/// closing delimiter.
pub(crate) fn format_children_spaced<F>(
    node: &SyntaxNode,
    comments: &Comments,
    mut format_child: F,
) -> FormatElement
where
    F: FnMut(&SyntaxNode) -> FormatElement,
{
    let children = significant_children(node);
    let mut out = Vec::with_capacity(children.len() * 2);
    let mut prev_emitted: Option<&SyntaxElement> = None;

    for child in &children {
        if let NodeOrToken::Node(child_node) = child
            && !has_significant_tokens(child_node, comments)
            && !comments.has_leading(child_node)
            && !comments.has_dangling(child_node)
        {
            // Empty syntactic node (e.g. empty MODIFIER_LIST) emits nothing.
            continue;
        }

        if let Some(prev) = prev_emitted {
            if !allows_preceding_line_suffix(child) {
                out.push(line_suffix_boundary());
            }
            if needs_space_between_elements(prev, child, comments) {
                out.push(space());
            }
        }

        match child {
            NodeOrToken::Node(child_node) => out.push(format_child(child_node)),
            NodeOrToken::Token(tok) => out.push(format_token(tok, comments)),
        }
        prev_emitted = Some(child);
    }

    list(out)
}

/// Returns the first token inside `root` without stopping at empty child nodes.
pub(crate) fn first_token_of(root: &SyntaxNode) -> Option<SyntaxToken> {
    if root.text_range().is_empty() {
        return None;
    }
    let mut cur = root.first_child_or_token();
    while let Some(el) = cur {
        match el {
            NodeOrToken::Token(tok) => return Some(tok),
            NodeOrToken::Node(node) => {
                if !node.text_range().is_empty() {
                    cur = node.first_child_or_token();
                } else {
                    cur = node.next_sibling_or_token();
                }
            }
        }
    }
    None
}

/// Returns the last token inside `root` without stopping at empty child nodes.
pub(crate) fn last_token_of(root: &SyntaxNode) -> Option<SyntaxToken> {
    if root.text_range().is_empty() {
        return None;
    }
    let mut cur = root.last_child_or_token();
    while let Some(el) = cur {
        match el {
            NodeOrToken::Token(tok) => return Some(tok),
            NodeOrToken::Node(node) => {
                if !node.text_range().is_empty() {
                    cur = node.last_child_or_token();
                } else {
                    cur = node.prev_sibling_or_token();
                }
            }
        }
    }
    None
}

/// Returns the next token after `token` in document order, skipping empty nodes.
pub(crate) fn next_token_of(token: &SyntaxToken) -> Option<SyntaxToken> {
    let mut cur: SyntaxElement = NodeOrToken::Token(token.clone());
    loop {
        if let Some(next) = cur.next_sibling_or_token() {
            match next {
                NodeOrToken::Token(tok) => return Some(tok),
                NodeOrToken::Node(node) => {
                    if let Some(tok) = first_token_of(&node) {
                        return Some(tok);
                    }
                    cur = NodeOrToken::Node(node);
                }
            }
        } else {
            cur = NodeOrToken::Node(cur.parent()?);
        }
    }
}

/// Returns the previous token before `token` in document order, skipping empty
/// nodes.
pub(crate) fn prev_token_of(token: &SyntaxToken) -> Option<SyntaxToken> {
    let mut cur: SyntaxElement = NodeOrToken::Token(token.clone());
    loop {
        if let Some(prev) = cur.prev_sibling_or_token() {
            match prev {
                NodeOrToken::Token(tok) => return Some(tok),
                NodeOrToken::Node(node) => {
                    if let Some(tok) = last_token_of(&node) {
                        return Some(tok);
                    }
                    cur = NodeOrToken::Node(node);
                }
            }
        } else {
            cur = NodeOrToken::Node(cur.parent()?);
        }
    }
}

/// First significant token inside `el` in O(depth) amortized steps.
pub(crate) fn first_sig_token(el: &SyntaxElement) -> Option<SyntaxToken> {
    match el {
        NodeOrToken::Token(tok) => is_significant_token(tok).then(|| tok.clone()),
        NodeOrToken::Node(node) => {
            let end = node.text_range().end();
            let mut cur = first_token_of(node);
            while let Some(tok) = cur {
                if tok.text_range().start() >= end {
                    return None;
                }
                if is_significant_token(&tok) {
                    return Some(tok);
                }
                cur = next_token_of(&tok);
            }
            None
        }
    }
}

/// Last significant token inside `el` in O(depth) amortized steps.
pub(crate) fn last_sig_token(el: &SyntaxElement) -> Option<SyntaxToken> {
    match el {
        NodeOrToken::Token(tok) => is_significant_token(tok).then(|| tok.clone()),
        NodeOrToken::Node(node) => {
            let start = node.text_range().start();
            let mut cur = last_token_of(node);
            while let Some(tok) = cur {
                if tok.text_range().end() <= start {
                    return None;
                }
                if is_significant_token(&tok) {
                    return Some(tok);
                }
                cur = prev_token_of(&tok);
            }
            None
        }
    }
}

/// Whether `prev` and `next` lex as other tokens when nothing separates them:
/// `- -x` negates twice while `--x` mutates `x`, and `1.0.. .5` is a range
/// while `1.0...5` is not.
pub(crate) fn tokens_would_join(prev: &SyntaxToken, next: &SyntaxToken) -> bool {
    match prev.kind() {
        SyntaxKind::MINUS => matches!(next.kind(), SyntaxKind::MINUS | SyntaxKind::MINUS_MINUS),
        SyntaxKind::PLUS => matches!(next.kind(), SyntaxKind::PLUS | SyntaxKind::PLUS_PLUS),
        SyntaxKind::BANG => matches!(next.kind(), SyntaxKind::BANG | SyntaxKind::BANG_BANG),
        SyntaxKind::RANGE => next.text().starts_with('.'),
        _ => false,
    }
}

/// Returns whether a single ASCII space belongs between two adjacent sibling
/// elements in general expression/declaration contexts.
pub(crate) fn needs_space_between_elements(
    prev: &SyntaxElement,
    next: &SyntaxElement,
    comments: &Comments,
) -> bool {
    let Some(prev_tok) = last_sig_token(prev) else {
        return false;
    };
    let Some(next_tok) = first_sig_token(next) else {
        return false;
    };
    let pk = prev_tok.kind();
    let nk = next_tok.kind();

    if tokens_would_join(&prev_tok, &next_tok) {
        return true;
    }

    // Never put a space after BOM or before terminating/tight punctuation.
    if pk == SyntaxKind::BOM {
        return false;
    }
    if matches!(
        nk,
        SyntaxKind::COMMA
            | SyntaxKind::SEMICOLON
            | SyntaxKind::R_PAREN
            | SyntaxKind::R_BRACKET
            | SyntaxKind::DOT
            | SyntaxKind::SAFE_DOT
            | SyntaxKind::ELLIPSIS
            | SyntaxKind::RANGE
            | SyntaxKind::RANGE_UNTIL
            | SyntaxKind::BANG_BANG
    ) {
        return false;
    }
    if matches!(
        pk,
        SyntaxKind::L_PAREN
            | SyntaxKind::L_BRACKET
            | SyntaxKind::DOT
            | SyntaxKind::SAFE_DOT
            | SyntaxKind::COLON_COLON
            | SyntaxKind::AT
            | SyntaxKind::RANGE
            | SyntaxKind::RANGE_UNTIL
    ) {
        return false;
    }
    if comments.has_token_leading(&next_tok) {
        return true;
    }
    // An unbound callable reference still needs its preceding separator.
    if matches!(
        pk,
        SyntaxKind::COMMA | SyntaxKind::SEMICOLON | SyntaxKind::COLON
    ) || is_spaced_operator(pk)
    {
        return true;
    }
    if nk == SyntaxKind::COLON_COLON {
        return false;
    }
    // Space before `{`.
    if nk == SyntaxKind::L_BRACE {
        return true;
    }
    // Space around binary/assignment/arrow operators.
    if is_spaced_operator(nk) {
        return true;
    }
    // Space after `)` before identifiers/keywords/literals/open-brace (e.g. casts, control headers).
    if pk == SyntaxKind::R_PAREN
        && (is_word_like(nk)
            || matches!(
                nk,
                SyntaxKind::L_BRACE
                    | SyntaxKind::AT
                    | SyntaxKind::BANG
                    | SyntaxKind::TILDE
                    | SyntaxKind::L_PAREN
                    | SyntaxKind::MINUS
                    | SyntaxKind::PLUS
                    | SyntaxKind::PLUS_PLUS
                    | SyntaxKind::MINUS_MINUS
            ))
    {
        return true;
    }
    // Space after the `...` of a variable-arity parameter before its name.
    if pk == SyntaxKind::ELLIPSIS && is_word_like(nk) {
        return true;
    }
    // Space after `]` before a word (e.g. `int[] args`).
    if pk == SyntaxKind::R_BRACKET && is_word_like(nk) {
        return true;
    }
    // Space after `>` of type arguments/parameters before a word or `(`.
    if pk == SyntaxKind::GT && (is_word_like(nk) || nk == SyntaxKind::L_BRACE) {
        return true;
    }
    // Kotlin reads `@A(x)` as an annotation's arguments, and `@A (x)` as a
    // parenthesized type or expression that `@A` annotates.
    if nk == SyntaxKind::L_PAREN && kotlin_modifies_next(prev) {
        return true;
    }
    // Space before `(` only after control-flow keywords.
    if nk == SyntaxKind::L_PAREN {
        return matches!(
            pk,
            SyntaxKind::IF_KW
                | SyntaxKind::FOR_KW
                | SyntaxKind::WHILE_KW
                | SyntaxKind::SWITCH_KW
                | SyntaxKind::CATCH_KW
                | SyntaxKind::SYNCHRONIZED_KW
                | SyntaxKind::TRY_KW
                | SyntaxKind::RETURN_KW
                | SyntaxKind::THROW_KW
                | SyntaxKind::ASSERT_KW
                | SyntaxKind::CASE_KW
                | SyntaxKind::KT_IF_KW
                | SyntaxKind::KT_FOR_KW
                | SyntaxKind::KT_WHILE_KW
                | SyntaxKind::KT_WHEN_KW
                | SyntaxKind::KT_RETURN_KW
                | SyntaxKind::KT_THROW_KW
                | SyntaxKind::KT_IN_KW
        );
    }
    // Space after `?` in Kotlin nullable types (`String? = null`) or wildcard (`? extends T`).
    if pk == SyntaxKind::QUESTION && is_word_like(nk) {
        return true;
    }
    // Space between two word-like tokens or before `@` annotation after a word.
    if is_word_like(pk) && (is_word_like(nk) || nk == SyntaxKind::AT) {
        return true;
    }
    // Space after `}` before words (e.g. `} else`, `} catch`, `} while`).
    if pk == SyntaxKind::R_BRACE && is_word_like(nk) {
        return true;
    }
    // Respect `comments` parameter for future context-sensitive checks.
    let _ = comments;
    false
}

/// Whether `element` is a Kotlin annotation, a modifier list or the `suspend`
/// of a function type.
fn kotlin_modifies_next(element: &SyntaxElement) -> bool {
    match element {
        NodeOrToken::Node(node) => matches!(
            node.kind(),
            SyntaxKind::KT_ANNOTATION
                | SyntaxKind::KT_ANNOTATION_ENTRY
                | SyntaxKind::KT_MODIFIER_LIST
        ),
        NodeOrToken::Token(token) => token.kind() == SyntaxKind::IDENT && token.text() == "suspend",
    }
}

/// Returns whether `kind` is an operator that takes surrounding spaces in
/// binary/assignment/lambda/when contexts.
pub(crate) fn is_spaced_operator(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::EQ
            | SyntaxKind::PLUS_EQ
            | SyntaxKind::MINUS_EQ
            | SyntaxKind::STAR_EQ
            | SyntaxKind::SLASH_EQ
            | SyntaxKind::PERCENT_EQ
            | SyntaxKind::AMP_EQ
            | SyntaxKind::PIPE_EQ
            | SyntaxKind::CARET_EQ
            | SyntaxKind::LT_LT_EQ
            | SyntaxKind::GT_GT_EQ
            | SyntaxKind::GT_GT_GT_EQ
            | SyntaxKind::ARROW
            | SyntaxKind::EQ_EQ
            | SyntaxKind::BANG_EQ
            | SyntaxKind::EQ_EQ_EQ
            | SyntaxKind::BANG_EQ_EQ
            | SyntaxKind::LT_EQ
            | SyntaxKind::GT_EQ
            | SyntaxKind::AMP_AMP
            | SyntaxKind::PIPE_PIPE
            | SyntaxKind::AMP
            | SyntaxKind::PIPE
            | SyntaxKind::CARET
            | SyntaxKind::LT_LT
            | SyntaxKind::GT_GT
            | SyntaxKind::GT_GT_GT
            | SyntaxKind::ELVIS
    )
}

/// Returns whether `kind` is an identifier, keyword, or literal token.
pub(crate) fn is_word_like(kind: SyntaxKind) -> bool {
    kind == SyntaxKind::IDENT || kind.is_keyword() || kind.is_literal()
}
