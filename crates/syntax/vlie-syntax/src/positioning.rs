// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The default positioning rule for diagnostic ranges (ADR-0384).
//!
//! The tree attaches whitespace and comments to the node that follows them, so
//! a node's range often starts on the line above its first token. A diagnostic
//! marks significant tokens only (REQ-3419), so the diagnostic layer trims the
//! range here and the tree keeps its trivia.

use rowan::{NodeOrToken, TextRange, TextSize, TokenAtOffset};
use vlie_syntax_kind::SyntaxKind;

use crate::{SyntaxNode, SyntaxToken, VlieLang};

type SyntaxElement = rowan::SyntaxElement<VlieLang>;

/// The token at `offset` in `node`, or the two tokens either side of it when
/// `offset` is a boundary, as [`rowan::SyntaxNode::token_at_offset`] answers,
/// and [`TokenAtOffset::None`] for an offset outside `node` or an empty node.
///
/// Each level of the tree is searched by binary search over the children's
/// ranges, so a lookup costs the tree's depth times the logarithm of each
/// level's width. rowan's own lookup tests every child of every node on the
/// way down, so one lookup in a block of `n` statements costs `n`, and a pass
/// that positions each of a body's call sites or diagnostics from the root
/// costs `n²`: on a 4,000-statement method body that was most of the body's
/// analysis time.
pub fn token_at_offset(node: &SyntaxNode, offset: TextSize) -> TokenAtOffset<SyntaxToken> {
    let range = node.text_range();
    if range.is_empty() || offset < range.start() || offset > range.end() {
        return TokenAtOffset::None;
    }
    let mut node = node.clone();
    loop {
        let (left, right) = children_touching(&node, offset);
        let Some(left) = left else {
            return TokenAtOffset::None;
        };
        if let Some(right) = right {
            // Each side touches `offset` at its own edge, so each holds one
            // token there.
            return match (single_token(left, offset), single_token(right, offset)) {
                (Some(left), Some(right)) => TokenAtOffset::Between(left, right),
                (Some(only), None) | (None, Some(only)) => TokenAtOffset::Single(only),
                (None, None) => TokenAtOffset::None,
            };
        }
        match left {
            NodeOrToken::Token(token) => return TokenAtOffset::Single(token),
            NodeOrToken::Node(child) => node = child,
        }
    }
}

/// The non-empty children of `node` whose ranges hold `offset`, ends
/// included, in order: one, or two that meet at `offset`. The children read
/// besides the binary search's are counted as `position_steps`.
fn children_touching(
    node: &SyntaxNode,
    offset: TextSize,
) -> (Option<SyntaxElement>, Option<SyntaxElement>) {
    let Some(probe) = node.child_or_token_at_range(TextRange::empty(offset)) else {
        return (None, None);
    };
    let mut steps = 1;
    // The binary search can land on an empty child at `offset`, or on the
    // right one of two children meeting there: step back over those.
    let mut first = probe;
    while let Some(previous) = first.prev_sibling_or_token() {
        steps += 1;
        if previous.text_range().end() < offset {
            break;
        }
        first = previous;
    }
    let touching = {
        let mut touching = std::iter::successors(Some(first), SyntaxElement::next_sibling_or_token)
            .inspect(|_| steps += 1)
            .take_while(|child| child.text_range().start() <= offset)
            .filter(|child| {
                let range = child.text_range();
                !range.is_empty() && range.end() >= offset
            });
        (touching.next(), touching.next())
    };
    crate::counters::POSITION_STEPS.add(steps);
    touching
}

/// The one token `element` holds at `offset`, an edge of its range.
fn single_token(element: SyntaxElement, offset: TextSize) -> Option<SyntaxToken> {
    match element {
        NodeOrToken::Token(token) => Some(token),
        NodeOrToken::Node(node) => match token_at_offset(&node, offset) {
            TokenAtOffset::Single(token) => Some(token),
            TokenAtOffset::None | TokenAtOffset::Between(..) => None,
        },
    }
}

/// Finds the last non-trivia token ending at or before `offset` in `root`.
///
/// Empty recovery nodes do not interrupt the search.
pub fn significant_token_before(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    let mut token = token_at_offset(root, offset).left_biased()?;
    while token.kind().is_trivia() || token.text_range().end() > offset {
        let start = token.text_range().start();
        token = token.prev_token().or_else(|| {
            // Rowan's sibling walk stops when it descends into a zero-width
            // node. Offset lookup skips empty nodes and finds the token on the left.
            token_at_offset(root, start)
                .left_biased()
                .filter(|previous| previous.text_range().end() <= start)
        })?;
    }
    Some(token)
}

/// Shrinks `range` so it starts and ends on a significant token.
///
/// A range that holds no significant token is returned unchanged, because it
/// marks trivia on purpose, such as an unterminated comment. So is a range
/// that reaches past the end of the tree. An end that falls inside a
/// significant token stays where it is.
pub fn significant_range(root: &SyntaxNode, range: TextRange) -> TextRange {
    if range.is_empty() || range.end() > root.text_range().end() {
        return range;
    }
    let Some(first) = first_significant(root, range) else {
        return range;
    };
    let Some(last) = last_significant(root, range) else {
        return range;
    };
    let start = range.start().max(first.text_range().start());
    let end = range.end().min(last.text_range().end());
    if start < end {
        TextRange::new(start, end)
    } else {
        range
    }
}

/// The tokens `node` spells, its whitespace and comments left out, joined.
/// A node's text holds the trivia before its first token, as `</** doc */E>`
/// gives the type parameter's name `/** doc */E`, so a name compared by its
/// text is read this way.
pub fn source_text(node: &SyntaxNode) -> String {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .map(|t| t.text().to_string())
        .collect()
}

/// The type `node` writes as a message names it: its tokens joined as
/// [`source_text`] joins them, the annotations on it and inside it left out,
/// so `Outer.@A Inner` is named `Outer.Inner`.
pub fn type_text(node: &SyntaxNode) -> String {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .filter(|t| {
            !t.parent_ancestors()
                .take_while(|a| a != node)
                .any(|a| a.kind() == SyntaxKind::ANNOTATION)
        })
        .map(|t| t.text().to_string())
        .collect()
}

/// The text of `node` from its first significant token to its last, as a
/// message shows a type or a name: the trivia around it left out, the
/// spacing inside it kept.
pub fn significant_text(node: &SyntaxNode) -> String {
    let tokens = || {
        node.descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| !t.kind().is_trivia())
    };
    let (Some(first), Some(last)) = (tokens().next(), tokens().last()) else {
        return String::new();
    };
    let range = TextRange::new(first.text_range().start(), last.text_range().end())
        - node.text_range().start();
    node.text().slice(range).to_string()
}

/// The keyword that introduces the declaration `decl` past its modifiers,
/// such as `class`, `interface` or `record`, where javac reports an error
/// about the declaration as a whole.
pub fn declaration_keyword(decl: &SyntaxNode) -> Option<SyntaxToken> {
    decl.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
}

/// The offset of javac's tree for the expression or type `node`: the `(`
/// of a call's arguments and the operator of a postfix expression, which
/// javac's parser places its tree at, and otherwise
/// [`javac_expression_position`].
pub fn javac_tree_position(node: &SyntaxNode) -> TextSize {
    let token = match node.kind() {
        SyntaxKind::CALL_EXPR => node
            .children()
            .find(|c| c.kind() == SyntaxKind::ARG_LIST)
            .and_then(|args| args.first_token()),
        SyntaxKind::POSTFIX_EXPR => node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| !t.kind().is_trivia())
            .last(),
        _ => None,
    };
    token.map_or_else(
        || javac_expression_position(node),
        |t| t.text_range().start(),
    )
}

/// The offset at which javac reports an error about the expression `expr`,
/// the `pos` of its tree: the operator of a binary expression or assignment,
/// the `instanceof` keyword, the `?` of a conditional, the `.` of a field
/// access or class literal, the `[` of an array access and the `(` of a
/// parenthesized expression or a cast; for a type,
/// which javac's tree holds as an expression, the first dimension of an array
/// type (its `[`, or an annotation ahead of it) and the last `.` or type
/// argument list `<` of a class type; what recovery wrapped as misplaced or
/// read as a name, the position of the type it holds; any other expression,
/// its first token. An expression recovery left out, an empty node, stands at
/// the token found in its place, where javac's parser puts its erroneous tree.
pub fn javac_expression_position(expr: &SyntaxNode) -> TextSize {
    if matches!(expr.kind(), SyntaxKind::ERROR | SyntaxKind::NAME_EXPR)
        && let Some(ty) = expr
            .first_child()
            .filter(|c| matches!(c.kind(), SyntaxKind::ARRAY_TYPE | SyntaxKind::CLASS_TYPE))
    {
        return javac_expression_position(&ty);
    }
    let token_of = |kind: SyntaxKind| {
        expr.children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == kind)
    };
    let operator = match expr.kind() {
        SyntaxKind::BINARY_EXPR | SyntaxKind::ASSIGN_EXPR => expr
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| !t.kind().is_trivia()),
        SyntaxKind::INSTANCEOF_EXPR => token_of(SyntaxKind::INSTANCEOF_KW),
        SyntaxKind::TERNARY_EXPR => token_of(SyntaxKind::QUESTION),
        SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::CLASS_LITERAL_EXPR => token_of(SyntaxKind::DOT),
        SyntaxKind::ARRAY_ACCESS_EXPR => token_of(SyntaxKind::L_BRACKET),
        // Recovery reads `int[]` in place of a value as a name around the
        // type's tokens.
        SyntaxKind::NAME_EXPR => expr
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::L_BRACKET),
        SyntaxKind::PAREN_EXPR | SyntaxKind::CAST_EXPR => token_of(SyntaxKind::L_PAREN),
        // javac's array type tree stands at its first dimension, the token
        // after its element type.
        SyntaxKind::ARRAY_TYPE => expr
            .descendants()
            .find(|d| {
                matches!(
                    d.kind(),
                    SyntaxKind::CLASS_TYPE | SyntaxKind::PRIMITIVE_TYPE
                )
            })
            .and_then(|element| element.last_token())
            .and_then(|last| {
                std::iter::successors(last.next_token(), |t| t.next_token())
                    .find(|t| !t.kind().is_trivia())
            }),
        // A qualified type is a selection, at its last `.`, and a
        // parameterized one a type application, at its last `<`.
        SyntaxKind::CLASS_TYPE => expr
            .children_with_tokens()
            .filter_map(|e| match e {
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::DOT => Some(t),
                rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::TYPE_ARG_LIST => n
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::LT),
                _ => None,
            })
            .last(),
        _ => None,
    };
    operator
        .or_else(|| {
            expr.descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| !t.kind().is_trivia())
        })
        .map_or_else(|| next_token_start(expr), |t| t.text_range().start())
}

/// Where the first significant token at or after the start of `node`, which
/// holds none itself, starts, or the end of the file past the last one.
fn next_token_start(node: &SyntaxNode) -> TextSize {
    let start = node.text_range().start();
    let Some(root) = node.ancestors().last() else {
        return start;
    };
    let end = root.text_range().end();
    first_significant(&root, TextRange::new(start, end))
        .map(|t| t.text_range().start())
        // At the end of the file the lookup finds the token before it.
        .filter(|&found| found >= start)
        .unwrap_or(end)
}

/// The clause whose list node is `list`, the construct a clause error covers
/// (ADR-0531): from the keyword written ahead of the list, such as
/// `extends`, `implements` or `permits`, to the end of the list.
pub fn clause_range(list: &SyntaxNode) -> TextRange {
    let start = clause_keyword(list).map_or(list.text_range().start(), |k| k.text_range().start());
    TextRange::new(start, list.text_range().end().max(start))
}

/// The keyword token written ahead of the clause list `list`, when the
/// significant element before the list is a token.
pub fn clause_keyword(list: &SyntaxNode) -> Option<SyntaxToken> {
    std::iter::successors(list.prev_sibling_or_token(), |e| e.prev_sibling_or_token())
        .find(|e| !e.kind().is_trivia())?
        .into_token()
}

/// Widens the range of a selected member's name to take in the `.` that
/// selects it, which a member selection error covers because javac reports it
/// at the `.` (ADR-0531). Explicit type arguments written between the two, as
/// in `obj.<T>m()`, are taken in as well.
///
/// A name no `.` precedes, such as a simple name, keeps its range.
pub fn member_selection(root: &SyntaxNode, name: TextRange) -> TextRange {
    if name.is_empty() || name.end() > root.text_range().end() {
        return name;
    }
    let Some(first) = first_significant(root, name) else {
        return name;
    };
    let before = significant_token_before(root, first.text_range().start());
    let type_arguments = before.as_ref().and_then(|last| {
        last.parent_ancestors()
            .take_while(|n| n.text_range().end() == last.text_range().end())
            .filter(|n| n.kind() == SyntaxKind::TYPE_ARG_LIST)
            .last()
    });
    let selector = match type_arguments {
        Some(list) => significant_token_before(root, list.text_range().start()),
        None => before,
    };
    match selector {
        Some(dot) if dot.kind() == SyntaxKind::DOT => {
            TextRange::new(dot.text_range().start(), name.end())
        }
        _ => name,
    }
}

/// The range of a declaration's header, from its first modifier keyword or,
/// with none, its declaration keyword or type, through the end of its name,
/// which a declaration-level error covers (ADR-0531).
///
/// An annotation is a construct of its own and javac never reports a
/// declaration's error at one, so the header starts after the annotations,
/// and a method annotated on the line above is marked on its own line. The
/// name is the declaration's last `NAME` or `NAME_REF` child, which for a
/// module is its last name component. A declaration without one falls back
/// to its whole range.
pub fn declaration_header(decl: &SyntaxNode) -> TextRange {
    let start = decl
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .find(|t| {
            !t.parent_ancestors()
                .take_while(|a| a != decl)
                .any(|a| a.kind() == SyntaxKind::ANNOTATION)
        })
        .map(|t| t.text_range().start());
    let end = decl
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF))
        .last()
        .map(|n| n.text_range().end());
    match (start, end) {
        (Some(start), Some(end)) if start < end => TextRange::new(start, end),
        _ => decl.text_range(),
    }
}

/// The range of a `catch` clause's header, from its `catch` keyword through
/// the `)` after the parameter, which a clause error covers (ADR-0531).
///
/// Falls back to the clause's whole range when recovery dropped the keyword
/// or the parenthesis.
pub fn catch_clause_header(clause: &SyntaxNode) -> TextRange {
    let tokens = || clause.children_with_tokens().filter_map(|e| e.into_token());
    let start = tokens()
        .find(|t| t.kind() == SyntaxKind::CATCH_KW)
        .map(|t| t.text_range().start());
    let end = tokens()
        .find(|t| t.kind() == SyntaxKind::R_PAREN)
        .map(|t| t.text_range().end());
    match (start, end) {
        (Some(start), Some(end)) if start < end => TextRange::new(start, end),
        _ => clause.text_range(),
    }
}

/// Whether `range` starts and ends on a significant token, or holds none.
pub fn is_significant(root: &SyntaxNode, range: TextRange) -> bool {
    significant_range(root, range) == range
}

fn token_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    match token_at_offset(root, offset) {
        TokenAtOffset::None => None,
        TokenAtOffset::Single(t) => Some(t),
        TokenAtOffset::Between(_, right) => Some(right),
    }
}

/// The token immediately after `token` in `root`, skipping past any empty
/// nodes where rowan's `SyntaxToken::next_token` stops early.
pub(crate) fn next_token_after(root: &SyntaxNode, token: &SyntaxToken) -> Option<SyntaxToken> {
    token.next_token().or_else(|| {
        let end = token.text_range().end();
        if end >= root.text_range().end() {
            return None;
        }
        // Rowan's sibling walk stops when it descends into a zero-width node.
        // Offset lookup skips empty nodes and finds the token on the right.
        token_at_offset(root, end)
            .right_biased()
            .filter(|next| next.text_range().start() >= end)
    })
}

pub fn first_significant(root: &SyntaxNode, range: TextRange) -> Option<SyntaxToken> {
    if range.is_empty() {
        return None;
    }
    let mut token = token_at(root, range.start())?;
    while token.kind().is_trivia() {
        token = next_token_after(root, &token)?;
        if token.text_range().start() >= range.end() {
            return None;
        }
    }
    (token.text_range().start() < range.end()).then_some(token)
}

fn last_significant(root: &SyntaxNode, range: TextRange) -> Option<SyntaxToken> {
    let token = token_at(root, range.end() - TextSize::from(1))?;
    if token.kind().is_trivia() {
        let previous = significant_token_before(root, token.text_range().start())?;
        return (previous.text_range().end() > range.start()).then_some(previous);
    }
    Some(token)
}
