// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The default positioning rule for diagnostic ranges (ADR-0384).
//!
//! The tree attaches whitespace and comments to the node that follows them, so
//! a node's range often starts on the line above its first token. A diagnostic
//! marks significant tokens only (REQ-3419), so the diagnostic layer trims the
//! range here and the tree keeps its trivia.

use rowan::{NodeOrToken, TextRange, TextSize, TokenAtOffset};
use vlie_common::SyntaxKind;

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

pub(crate) fn first_significant(root: &SyntaxNode, range: TextRange) -> Option<SyntaxToken> {
    let mut token = token_at(root, range.start())?;
    while token.kind().is_trivia() {
        token = token.next_token()?;
        if token.text_range().start() >= range.end() {
            return None;
        }
    }
    Some(token)
}

fn last_significant(root: &SyntaxNode, range: TextRange) -> Option<SyntaxToken> {
    let token = token_at(root, range.end() - TextSize::from(1))?;
    if token.kind().is_trivia() {
        let previous = significant_token_before(root, token.text_range().start())?;
        return (previous.text_range().end() > range.start()).then_some(previous);
    }
    Some(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ParseMode, parse_java};

    fn range_of(source: &str, text: &str) -> TextRange {
        let start = source.find(text).unwrap();
        TextRange::at(
            TextSize::from(start as u32),
            TextSize::from(text.len() as u32),
        )
    }

    fn root(source: &str) -> SyntaxNode {
        SyntaxNode::new_root(parse_java(source, ParseMode::Full).green().clone())
    }

    /// A binary-search lookup answers exactly as rowan's linear one, at every
    /// offset of trees with comments, empty recovery nodes and unclosed
    /// constructs, and at the ends.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "rowan's own lookup is the oracle the replacement is checked against"
    )]
    fn token_at_offset_answers_as_rowan_does() {
        let java = [
            "class A { /* c */ void f() { int x = 1; // end\n x += 2; } }",
            "class A { void f( { int = ; if (x) } ",
            "import a.; class { int[] a = {1,,2}; void g() { a.; } }",
            "",
            "  ",
        ];
        let kotlin = [
            "fun f(x: Int) = when (x) { 1 -> \"a${x}b\" else -> { } }",
            "class A { fun g( { val = } ",
            "/* only a comment */",
        ];
        let roots = java
            .iter()
            .map(|src| (*src, root(src)))
            .chain(kotlin.iter().map(|src| {
                let parse = crate::parse_kotlin(src, ParseMode::Full);
                (*src, SyntaxNode::new_root(parse.green().clone()))
            }));
        let show = |found: TokenAtOffset<SyntaxToken>| -> Vec<(SyntaxKind, TextRange)> {
            found.map(|t| (t.kind(), t.text_range())).collect()
        };
        for (source, root) in roots {
            let mut nodes: Vec<SyntaxNode> = root.descendants().collect();
            nodes.push(root.clone());
            for node in nodes {
                let range = node.text_range();
                if range.is_empty() {
                    continue;
                }
                for offset in u32::from(range.start())..=u32::from(range.end()) {
                    let offset = TextSize::from(offset);
                    assert_eq!(
                        show(token_at_offset(&node, offset)),
                        show(node.token_at_offset(offset)),
                        "{source:?} in {:?} at {offset:?}",
                        node.kind()
                    );
                }
            }
            assert!(
                matches!(
                    token_at_offset(&root, root.text_range().end() + TextSize::from(1)),
                    TokenAtOffset::None
                ),
                "{source:?}: an offset past the end has no token"
            );
        }
    }

    fn trimmed(source: &str, marked: &str) -> String {
        let root = root(source);
        let range = significant_range(&root, range_of(source, marked));
        source[range].to_string()
    }

    #[test]
    fn leading_comment_and_newline_are_trimmed() {
        let source = "class A {\n  // note\n  int x;\n}\n";
        assert_eq!(trimmed(source, "\n  // note\n  int x;"), "int x;");
    }

    #[test]
    fn trailing_whitespace_is_trimmed() {
        let source = "class A { int x;   }\n";
        assert_eq!(trimmed(source, "int x;   "), "int x;");
    }

    #[test]
    fn a_missing_initializer_does_not_hide_the_equals_token() {
        let source = "class A { void f() { int x = /* missing */ ; } }";
        let root = root(source);
        let semicolon = range_of(source, ";").start();
        let previous = significant_token_before(&root, semicolon).unwrap();
        assert_eq!(previous.kind(), SyntaxKind::EQ);
    }

    #[test]
    fn a_range_of_trivia_alone_is_kept() {
        let source = "class A { /* c */ }\n";
        assert_eq!(trimmed(source, "/* c */"), "/* c */");
    }

    #[test]
    fn a_range_inside_one_token_is_kept() {
        let source = "class Alpha {}\n";
        assert_eq!(trimmed(source, "lph"), "lph");
    }

    /// javac 25.0.5 reports `not.stmt` at these offsets, one expression
    /// statement each, on `tools/javac` behaviour read with `javac -XDrawDiagnostics`.
    #[test]
    fn javac_reports_an_expression_at_the_operator_that_roots_its_tree() {
        for (statement, token) in [
            ("a + 1;", "+ 1;"),
            ("this.a;", ".a;"),
            ("arr[0];", "[0];"),
            ("c ? 1 : 2;", "? 1"),
            ("(a);", "(a);"),
            ("(int) o;", "(int) o;"),
            ("o instanceof String;", "instanceof String;"),
            ("N.class;", ".class;"),
            ("a.b::c;", "a.b::c;"),
            ("int[];", "[];"),
            ("a;", "a;"),
            ("1;", "1;"),
        ] {
            let source = format!("class N {{ void m() {{ {statement} }} }}");
            let root = root(&source);
            let expr = first_of(&root, SyntaxKind::EXPR_STMT)
                .children()
                .next()
                .unwrap();
            let at = usize::from(javac_expression_position(&expr));
            assert!(
                source[at..].starts_with(token),
                "{statement}: javac's position is at {:?}",
                &source[at..]
            );
        }
    }

    #[test]
    fn an_array_type_in_place_of_a_value_stands_at_its_first_dimension() {
        for value in ["int[]", "String[]", "int [][]", "a.B[]"] {
            let source = format!("class N {{ void m() {{ return {value}; }} }}");
            let root = root(&source);
            let expr = first_of(&root, SyntaxKind::RETURN_STMT)
                .children()
                .next()
                .unwrap();
            assert_eq!(
                Some(usize::from(javac_expression_position(&expr))),
                source.find('['),
                "{value}: {expr:#?}"
            );
        }
    }

    #[test]
    fn a_missing_expression_stands_at_the_token_found_in_its_place() {
        for (rest, at) in [
            (" ); } }", 1),
            ("\n\n    ); } }", 6),
            (" /* c */ ); } }", 9),
            ("", 0),
            ("\n\n", 2),
        ] {
            let head = "class N { void m() { return";
            let root = root(&format!("{head}{rest}"));
            let expr = first_of(&root, SyntaxKind::RETURN_STMT)
                .children()
                .next()
                .unwrap();
            assert!(expr.text_range().is_empty(), "{rest:?}: {expr:#?}");
            assert_eq!(
                usize::from(javac_expression_position(&expr)),
                head.len() + at,
                "{rest:?}"
            );
        }
    }

    fn first_of(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
        root.descendants().find(|n| n.kind() == kind).unwrap()
    }

    #[test]
    fn a_header_runs_from_the_first_modifier_to_the_name() {
        let source =
            "class Base {}\n\n// note\n@Deprecated non-sealed class Child extends Base {}\n";
        let root = root(source);
        let decl = root
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::CLASS_DECL)
            .nth(1)
            .unwrap();
        let range = declaration_header(&decl);
        assert_eq!(&source[range], "non-sealed class Child");
        assert_eq!(declaration_keyword(&decl).unwrap().text(), "class");
    }

    #[test]
    fn a_clause_runs_from_its_keyword() {
        let source = "sealed class Shape permits Circle, Square {}\n";
        let root = root(source);
        let range = clause_range(&first_of(&root, SyntaxKind::PERMITS_LIST));
        assert_eq!(&source[range], "permits Circle, Square");
    }

    #[test]
    fn a_selected_name_takes_in_its_dot() {
        let source = "class A { void f(Thread t) { t . stop(); } }\n";
        let root = root(source);
        let range = member_selection(&root, range_of(source, "stop"));
        assert_eq!(&source[range], ". stop");
    }

    #[test]
    fn a_selected_name_takes_in_its_type_arguments() {
        let source = "class A { void f(A a) { a . <List<List<B>>> m(); } }\n";
        let root = root(source);
        let range = member_selection(&root, range_of(source, "m()"));
        assert_eq!(&source[range], ". <List<List<B>>> m()");
    }

    #[test]
    fn a_name_after_a_parameterized_type_keeps_its_range() {
        let source = "class A { java.util.List<List<B>> field; }\n";
        let root = root(source);
        let range = member_selection(&root, range_of(source, "field"));
        assert_eq!(&source[range], "field");
    }

    #[test]
    fn a_simple_name_keeps_its_range() {
        let source = "class A { void f() { stop(); } }\n";
        let root = root(source);
        let range = member_selection(&root, range_of(source, "stop"));
        assert_eq!(&source[range], "stop");
    }

    #[test]
    fn a_declaration_header_runs_from_its_modifiers_to_its_name() {
        let source = "/** doc */\n@Deprecated public final class Box<T> extends Object {}\n";
        let root = root(source);
        let header = declaration_header(&first_of(&root, SyntaxKind::CLASS_DECL));
        assert_eq!(&source[header], "public final class Box");
    }

    #[test]
    fn a_catch_header_runs_from_its_keyword_to_its_parenthesis() {
        let source = "class A { void f() { try {} catch (Exception e) { } } }\n";
        let root = root(source);
        let header = catch_clause_header(&first_of(&root, SyntaxKind::CATCH_CLAUSE));
        assert_eq!(&source[header], "catch (Exception e)");
    }

    #[test]
    fn a_trimmed_range_is_significant() {
        let source = "class A {\n  int x;\n}\n";
        let root = root(source);
        let range = significant_range(&root, range_of(source, "\n  int x;\n"));
        assert!(is_significant(&root, range));
        assert!(!is_significant(&root, range_of(source, "\n  int x;\n")));
    }

    fn header(source: &str, kind: SyntaxKind) -> String {
        let root = root(source);
        let decl = root.descendants().find(|n| n.kind() == kind).unwrap();
        source[declaration_header(&decl)].to_string()
    }

    #[test]
    fn a_class_header_runs_from_its_first_modifier_to_its_name() {
        let source = "/** Doc. */\n@Tag public final class Alpha extends B {}\n";
        assert_eq!(
            header(source, SyntaxKind::CLASS_DECL),
            "public final class Alpha"
        );
    }

    #[test]
    fn a_method_header_leaves_its_annotation_out() {
        let source = "class A {\n    @Override\n    void run() throws Exception {}\n}\n";
        assert_eq!(header(source, SyntaxKind::METHOD_DECL), "void run");
    }

    #[test]
    fn a_header_without_modifiers_starts_at_its_keyword() {
        let source = "class A {}\ninterface Beta extends A {}\n";
        assert_eq!(header(source, SyntaxKind::INTERFACE_DECL), "interface Beta");
    }
}
