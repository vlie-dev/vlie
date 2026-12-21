// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java documentation comments, read as javac's documentation comment
//! parser reads them, for the checks javac makes under `-Xdoclint`
//! (SPC-1828).
//!
//! The reader works on a comment token's own text, so it needs no second
//! parse of the file: the declarations it documents come from the tree, and
//! the references inside a comment are read by the Java grammar of types.

mod markdown;
mod reference;
mod scan;
mod text;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::{DiagnosticKind, SyntaxKind};

use crate::parser::{SyntaxNode, SyntaxToken};

/// A syntax problem in a documentation comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocProblem {
    /// The diagnostic javac's `-Xdoclint` reports for it.
    pub kind: DiagnosticKind,
    /// Where javac reports it, relative to the comment token's start.
    pub range: TextRange,
}

/// A block tag, as the checks of missing documentation read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocTag {
    /// `@param name`, or `@param <name>` for a type parameter.
    Param {
        /// Whether the name is written in `<>`, naming a type parameter.
        type_parameter: bool,
        /// The documented name.
        name: SmolStr,
    },
    /// `@deprecated`.
    Deprecated,
    /// Any other tag, including one whose syntax is wrong.
    Other,
}

/// What a `/** */` comment holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocComment {
    /// Its syntax problems.
    pub problems: Vec<DocProblem>,
    /// Whether text, HTML or an inline tag precedes its first block tag.
    pub has_main_description: bool,
    /// Its block tags, each with the offset of its `@` relative to the
    /// comment token's start.
    pub tags: Vec<(DocTag, TextSize)>,
    /// Whether it holds an `{@inheritDoc}` tag.
    pub inherits_doc: bool,
}

/// Whether a doc comment before the declaration's first token carries the
/// `@deprecated` block tag, which makes javac's parser mark the declaration
/// deprecated (`Tokens.Token.deprecatedFlag`, read where `modifiersOpt`
/// starts): it reads every doc comment there, not only the last one, and
/// none after the first token, such as one between two annotations.
pub fn deprecated_by_doc_comment(decl: &SyntaxNode) -> bool {
    decl.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .take_while(|t| t.kind().is_trivia())
        .any(|t| t.kind() == SyntaxKind::DOC_COMMENT && has_deprecated_tag(t.text()))
}

/// Whether a doc comment has a line that starts, after its leading `*`s and
/// whitespace, with the tag `@deprecated` ending at whitespace, a `*` or the
/// end of the comment. An inline `{@deprecated}` or a mention mid-line is no
/// tag.
pub fn has_deprecated_tag(comment: &str) -> bool {
    let body = comment.strip_prefix("/**").unwrap_or(comment);
    body.lines().any(|line| {
        let line = line.trim_start().trim_start_matches('*').trim_start();
        line.strip_prefix("@deprecated").is_some_and(|rest| {
            rest.chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || c == '*')
        })
    })
}

#[cfg(test)]
mod deprecated_tag_tests {
    use super::{deprecated_by_doc_comment, has_deprecated_tag};
    use crate::parser::{ParseMode, parse_java};
    use vlie_common::SyntaxKind;

    /// Only a doc comment before the declaration's first token marks it, as
    /// javac's `modifiersOpt` reads `deprecatedFlag` there alone.
    #[test]
    fn the_doc_comment_before_the_first_token_deprecates() {
        let source = "package p;\n\n/** @deprecated x */\n@Deprecated\nclass A {}\n\n@SuppressWarnings(\"all\")\n/** @deprecated x */\nclass B {}\n";
        let root = crate::parser::SyntaxNode::new_root(
            parse_java(source, ParseMode::Full).green().clone(),
        );
        let marked: Vec<bool> = root
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::CLASS_DECL)
            .map(|n| deprecated_by_doc_comment(&n))
            .collect();
        assert_eq!(marked, [true, false]);
    }

    #[test]
    fn a_block_tag_deprecates_and_a_mention_does_not() {
        assert!(has_deprecated_tag("/** @deprecated */"));
        assert!(has_deprecated_tag("/**\n *@deprecated*/"));
        assert!(has_deprecated_tag("/**\n * Text.\n * @deprecated old\n */"));
        assert!(!has_deprecated_tag("/** mentions @deprecated inline */"));
        assert!(!has_deprecated_tag("/** {@deprecated} */"));
        assert!(!has_deprecated_tag("/**\n * @deprecatedX */"));
    }
}

/// Reads a `/** */` comment token's text, or returns `None` for a token
/// that is no closed documentation comment.
pub fn parse(token_text: &str) -> Option<DocComment> {
    let text = text::block_comment_text(token_text)?;
    Some(read(&text, scan::Style::Traditional))
}

/// Reads a Markdown comment (JEP 467), the run of `///` line tokens `lines`,
/// with ranges relative to the first line's start, or returns `None` for a
/// run that isn't one.
pub fn parse_markdown(lines: &[SyntaxToken]) -> Option<DocComment> {
    let first = lines.first()?.text_range().start();
    let texts: Vec<(&str, u32)> = lines
        .iter()
        .map(|t| (t.text(), u32::from(t.text_range().start() - first)))
        .collect();
    let text = text::markdown_comment_text(&texts)?;
    Some(read(&text, scan::Style::Markdown))
}

fn read(text: &text::CommentText, style: scan::Style) -> DocComment {
    let scanned = scan::scan(&text.chars, style);
    let offset = |i: usize| TextSize::from(text.offsets[i.min(text.chars.len())]);
    let range = |i: usize| {
        let start = text.offsets[i.min(text.chars.len())];
        let end = text
            .offsets
            .get(i + 1)
            .copied()
            .filter(|end| *end > start)
            .unwrap_or(start + 1);
        TextRange::new(start.into(), end.into())
    };
    let mut problems = Vec::new();
    let mut inherits_doc = false;
    for fact in scanned.facts {
        match fact {
            scan::Fact::Problem(kind, at) => problems.push(DocProblem {
                kind,
                range: range(at),
            }),
            scan::Fact::InheritDoc => inherits_doc = true,
        }
    }
    let tags = scanned
        .tags
        .into_iter()
        .map(|(kind, at)| {
            let tag = match kind {
                scan::TagKind::Param {
                    type_parameter,
                    name,
                } => DocTag::Param {
                    type_parameter,
                    name: SmolStr::new(name),
                },
                scan::TagKind::Deprecated => DocTag::Deprecated,
                scan::TagKind::Other => DocTag::Other,
            };
            (tag, offset(at))
        })
        .collect();
    DocComment {
        problems,
        has_main_description: scanned.has_main_description,
        tags,
        inherits_doc,
    }
}

/// The documentation comment a declaration takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachedComment {
    /// A `/** */` comment.
    Block(SyntaxToken),
    /// A run of `///` lines, a Markdown comment (JEP 467), one token a line.
    Markdown(Vec<SyntaxToken>),
}

impl AttachedComment {
    /// The comment's first token, whose start its problems' ranges are
    /// relative to.
    pub fn first_token(&self) -> &SyntaxToken {
        match self {
            AttachedComment::Block(token) => token,
            AttachedComment::Markdown(lines) => &lines[0],
        }
    }

    /// Reads the comment, or `None` for one that isn't a documentation
    /// comment javac reads.
    pub fn parse(&self) -> Option<DocComment> {
        match self {
            AttachedComment::Block(token) => parse(token.text()),
            AttachedComment::Markdown(lines) => parse_markdown(lines),
        }
    }
}

/// Whether the white space tokens `between` join two `///` lines into one
/// comment: one line break, and only spaces, tabs and form feeds besides, as
/// javac's `JavaTokenizer` reads on from a `///` line to the next.
fn joins_markdown_lines(between: &[SyntaxToken]) -> bool {
    let mut breaks = 0;
    for token in between {
        let text = token.text();
        if !text
            .chars()
            .all(|c| matches!(c, ' ' | '\t' | '\u{000C}' | '\n' | '\r'))
        {
            return false;
        }
        breaks +=
            text.matches('\n').count() + text.matches('\r').count() - text.matches("\r\n").count();
    }
    breaks == 1
}

/// Whether `token` is a `///` line, a line of a Markdown documentation
/// comment (JEP 467). javac reads one on every release unless
/// `--disable-line-doc-comments` is given (`JavaTokenizer.readToken`).
pub fn is_markdown_line(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::LINE_COMMENT && token.text().starts_with("///")
}

/// Whether `token` starts a documentation comment: a `/** */` comment, or the
/// first `///` line of a Markdown comment. javac's tokenizer joins `///`
/// lines that only a line break and horizontal white space separate into one
/// comment, which starts at its first line (`JavaTokenizer.readToken`).
pub fn starts_doc_comment(token: &SyntaxToken) -> bool {
    match token.kind() {
        SyntaxKind::DOC_COMMENT => true,
        SyntaxKind::LINE_COMMENT => is_markdown_line(token) && !continues_markdown(token),
        _ => false,
    }
}

/// Whether the `///` line `token` continues the Markdown comment of the line
/// above it.
fn continues_markdown(token: &SyntaxToken) -> bool {
    let mut between = Vec::new();
    let mut previous = token.prev_token();
    while let Some(t) = previous
        .clone()
        .filter(|t| matches!(t.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE))
    {
        previous = t.prev_token();
        between.push(t);
    }
    between.reverse();
    previous.is_some_and(|p| is_markdown_line(&p) && joins_markdown_lines(&between))
}

/// The documentation comment javac attaches to `decl`: the last one before
/// its first token, a `/** */` comment or a run of `///` lines. One after an
/// annotation or a modifier attaches to nothing.
pub fn attached_comment(decl: &SyntaxNode) -> Option<AttachedComment> {
    let trivia: Vec<SyntaxToken> = decl
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .take_while(|t| t.kind().is_trivia())
        .collect();
    let last = trivia
        .iter()
        .rposition(|t| t.kind() == SyntaxKind::DOC_COMMENT || is_markdown_line(t))?;
    if trivia[last].kind() == SyntaxKind::DOC_COMMENT {
        return Some(AttachedComment::Block(trivia[last].clone()));
    }
    // The run of `///` lines that ends at the last one.
    let mut first = last;
    while let Some(previous) = trivia[..first]
        .iter()
        .rposition(|t| !matches!(t.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE))
    {
        if !is_markdown_line(&trivia[previous])
            || !joins_markdown_lines(&trivia[previous + 1..first])
        {
            break;
        }
        first = previous;
    }
    Some(AttachedComment::Markdown(
        trivia[first..=last]
            .iter()
            .filter(|t| is_markdown_line(t))
            .cloned()
            .collect(),
    ))
}

/// Whether `node` is the body of an anonymous class, which `-Xdoclint`
/// reads as a class of its own.
pub fn is_anonymous_class_body(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::CLASS_BODY
        && node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::NEW_EXPR)
}

/// The declarations of a file javac's `-Xdoclint` reads, in source order:
/// its types, their members, its module and its package, and the
/// anonymous classes of field initializers and enum constants, as the body
/// [`is_anonymous_class_body`] names each. javac reads nothing inside a
/// method, a constructor, an initializer or a lambda.
pub fn documented_declarations(root: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut out = Vec::new();
    let mut stack: Vec<SyntaxNode> = root.children().collect();
    stack.reverse();
    while let Some(node) = stack.pop() {
        let descend = match node.kind() {
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::FIELD_DECL
            | SyntaxKind::ENUM_CONSTANT => {
                out.push(node.clone());
                true
            }
            SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::MODULE_DECL
            | SyntaxKind::PACKAGE_DECL => {
                out.push(node.clone());
                false
            }
            SyntaxKind::CLASS_BODY if is_anonymous_class_body(&node) => {
                out.push(node.clone());
                true
            }
            SyntaxKind::BLOCK | SyntaxKind::LAMBDA_EXPR | SyntaxKind::INITIALIZER_BLOCK => false,
            _ => true,
        };
        if descend {
            let start = stack.len();
            stack.extend(node.children());
            stack[start..].reverse();
        }
    }
    out
}
