// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared CST-to-IR lowering helpers used by both the Java and Kotlin
//! frontends.
//!
//! Keeps token emission, verbatim slicing, comment wrapping, delimited lists,
//! and block-body layout uniform across languages without leaking any language
//! knowledge into `vlie_format_document::printer`.

mod chains;
mod lists;
mod sequence;

use rowan::NodeOrToken;
use vlie_core::Language;
use vlie_lexing::lexer::{java, kotlin};
use vlie_syntax::{SyntaxNode, SyntaxToken, VlieLang};
use vlie_syntax_kind::SyntaxKind;

pub(crate) type SyntaxElement = rowan::SyntaxElement<VlieLang>;

use crate::comments::Comments;
use crate::ir::{
    FormatElement, hard_line, line_suffix_boundary, list, no_break, source_text, verbatim,
};

pub(crate) use self::chains::{CallChain, call_chain, clause_gap, if_ladder, operator_chain};
pub(crate) use self::lists::{Delimited, argument_list, brace_body, delimited_list, spaced_edge};
pub(crate) use self::sequence::{Frontend, Gap, ItemRules, recovery_runs};

/// Maximum CST recursion depth before falling back to verbatim slicing so
/// pathological nesting never overflows the stack (`REQ-9889`).
pub(crate) const MAX_FORMAT_DEPTH: usize = 256;

/// Returns whether `token` is non-trivia, non-EOF content.
pub(crate) fn is_significant_token(token: &SyntaxToken) -> bool {
    let kind = token.kind();
    !kind.is_trivia() && kind != SyntaxKind::EOF
}

/// Collects the direct children of `node` that print something: its
/// significant tokens, and its nodes that hold at least one.
pub(crate) fn significant_children(node: &SyntaxNode, comments: &Comments) -> Vec<SyntaxElement> {
    node.children_with_tokens()
        .filter(|el| match el {
            NodeOrToken::Node(child) => comments.trimmed_range(child).is_some(),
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
    let inner = keep_apart(inner, Some(token));
    let mut trailing = comments.format_token_trailing(token);
    // A token's suffix belongs before the next operand, even in tight
    // constructs such as member access and negated Kotlin keywords.
    if matches!(trailing.last(), Some(FormatElement::LineSuffix { .. }))
        && let Some(next) =
            std::iter::successors(next_token_of(token), next_token_of).find(is_significant_token)
        && !allows_preceding_line_suffix(&NodeOrToken::Token(next), comments)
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
        let span = match source.get(std::ops::Range::<usize>::from(range)) {
            Some(slice) => verbatim(slice, range),
            None => verbatim(node.text().to_string(), node.text_range()),
        };
        keep_apart(span, last_token(node).as_ref())
    } else {
        // Frontends reach nodes through significant_children, so a
        // trivia-only node cannot normally reach this fallback. Preserve
        // dangling comments if another lowering entry point is added.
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

/// Adds what keeps the text after `inner` out of the literal that `last`, its
/// last token, leaves open.
fn keep_apart(inner: FormatElement, last: Option<&SyntaxToken>) -> FormatElement {
    let Some(token) = last else { return inner };
    match token.kind() {
        // The literal ends with its line.
        SyntaxKind::STRING_LITERAL | SyntaxKind::CHAR_LITERAL
            if is_unclosed_literal(token.text()) =>
        {
            list(vec![inner, hard_line()])
        }
        // Java reports text after the opener of a text block. After a line
        // break that text would become the content of the block.
        SyntaxKind::TEXT_BLOCK if is_text_block_opener(token.text()) => {
            list(vec![inner, no_break()])
        }
        _ => inner,
    }
}

/// Whether the text of a one-line literal has no closing quote.
fn is_unclosed_literal(text: &str) -> bool {
    let mut chars = text.chars();
    let quote = chars.next();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if Some(ch) == quote {
            return false;
        }
    }
    true
}

/// Whether the text of a text block holds only its opener.
fn is_text_block_opener(text: &str) -> bool {
    text.strip_prefix("\"\"\"")
        .is_some_and(|rest| rest.trim_matches([' ', '\t', '\x0c']).is_empty())
}

/// Whether a line break after the source would become part of its last token,
/// as in an unclosed comment.
pub(crate) fn ends_open(root: &SyntaxNode, language: Language) -> bool {
    let last = std::iter::successors(last_token_of(root), prev_token_of)
        .find(|token| !token.text_range().is_empty());
    let Some(token) = last else { return false };
    // Extending a whitespace token does not change any protected text.
    if matches!(token.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE) {
        return false;
    }
    // The parts of a string read as such only behind its opening quote.
    if matches!(
        token.kind(),
        SyntaxKind::STRING_TEMPLATE_START
            | SyntaxKind::STRING_TEMPLATE_PART
            | SyntaxKind::STRING_REF
            | SyntaxKind::TEMPLATE_ENTRY_END
    ) {
        return true;
    }
    let text = format!("{}\n", token.text());
    let lexed = if language.is_kotlin() {
        kotlin::token_stream(&text)
    } else {
        java::token_stream(&text)
    };
    lexed
        .tokens
        .first()
        .is_some_and(|first| first.len > u32::from(token.text_range().len()))
}

/// Whether nothing may come between `prev` and `next`, because both are parts
/// of one Kotlin string. Recovery can leave them without a string node.
fn is_inside_string(prev: SyntaxKind, next: SyntaxKind) -> bool {
    matches!(
        prev,
        SyntaxKind::STRING_TEMPLATE_START
            | SyntaxKind::STRING_TEMPLATE_PART
            | SyntaxKind::STRING_REF
            | SyntaxKind::TEMPLATE_ENTRY_START
            | SyntaxKind::TEMPLATE_ENTRY_END
    ) || matches!(
        next,
        SyntaxKind::STRING_TEMPLATE_PART
            | SyntaxKind::STRING_TEMPLATE_END
            | SyntaxKind::STRING_REF
            | SyntaxKind::TEMPLATE_ENTRY_START
            | SyntaxKind::TEMPLATE_ENTRY_END
    )
}

/// Returns whether a trailing `LineSuffix` may stay queued across `el`: a `,`,
/// or a `;` that has no comment of its own on its line.
pub(crate) fn allows_preceding_line_suffix(el: &SyntaxElement, comments: &Comments) -> bool {
    let NodeOrToken::Token(token) = el else {
        return false;
    };
    match token.kind() {
        SyntaxKind::COMMA => true,
        SyntaxKind::SEMICOLON => !comments.trails_on_line(token),
        _ => false,
    }
}

/// Recovery can split one expression, even a string, across sibling nodes.
/// Preserve their intervening trivia and attach only the outer comments.
fn verbatim_run(run: &[SyntaxElement], source: &str, comments: &Comments) -> Option<FormatElement> {
    let [first, .., last] = run else {
        return None;
    };
    let extent = |element: &SyntaxElement| match element {
        NodeOrToken::Node(node) => comments.trimmed_range(node),
        NodeOrToken::Token(token) => Some(token.text_range()),
    };
    let range = extent(first)?.cover(extent(last)?);
    let text = source.get(std::ops::Range::<usize>::from(range))?;
    let leading = match first {
        NodeOrToken::Node(node) => comments.format_leading(node),
        NodeOrToken::Token(token) => comments.format_token_leading(token),
    };
    let trailing = match last {
        NodeOrToken::Node(node) => comments.format_trailing(node),
        NodeOrToken::Token(token) => comments.format_token_trailing(token),
    };
    Some(with_comments(
        leading,
        keep_apart(verbatim(text, range), last_sig_token(last).as_ref()),
        trailing,
    ))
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
    // A nonempty green node must contain a nonempty token. Skipping
    // zero-width children cannot exhaust its siblings before that token.
    None
}

/// The last token inside `node` that isn't trivia.
fn last_token(node: &SyntaxNode) -> Option<SyntaxToken> {
    last_sig_token(&NodeOrToken::Node(node.clone()))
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
    // The same nonempty-green-node invariant as first_token_of applies
    // when traversing from the right.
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
/// Current callers supply significant children, so the node's lower
/// boundary and exhausted traversal are defensive termination cases.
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

/// Returns whether a single ASCII space belongs between two adjacent sibling
/// elements in general expression/declaration contexts.
pub(crate) fn needs_space_between_elements(
    prev: &SyntaxElement,
    next: &SyntaxElement,
    comments: &Comments,
) -> bool {
    // The frontend collects significant children before applying gaps;
    // neither sibling can lack a significant token in normal lowering.
    let Some(prev_tok) = last_sig_token(prev) else {
        return false;
    };
    let Some(next_tok) = first_sig_token(next) else {
        return false;
    };
    let pk = prev_tok.kind();
    let nk = next_tok.kind();

    if is_inside_string(pk, nk) {
        return false;
    }
    // Explicit type arguments belong to the name after them: `A.<T>f()` and
    // `new <T>A()`.
    if prev.kind() == SyntaxKind::TYPE_ARG_LIST && is_word_like(nk) {
        return false;
    }
    if next.kind() == SyntaxKind::TYPE_ARG_LIST && pk == SyntaxKind::NEW_KW {
        return true;
    }
    // Never put a space before terminating/tight punctuation unless a
    // comment comes first.
    let after_comment = comments.leads(next) || comments.has_token_leading(&next_tok);
    if !after_comment
        && matches!(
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
        )
    {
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
    if after_comment {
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
    // Space after `>` of type arguments/parameters before a word or `{`, and
    // before a stray `>`, which would join it into Java's `>>`.
    if pk == SyntaxKind::GT
        && (is_word_like(nk) || matches!(nk, SyntaxKind::L_BRACE | SyntaxKind::GT))
    {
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
