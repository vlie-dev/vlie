// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free structured Javadoc and KDoc documentation comment parser.
//!
//! Java documentation comments, read as javac's documentation comment
//! parser reads them, for the checks javac makes under `-Xdoclint`
//! (SPC-1828).
//!
//! The reader works on a comment token's own text, so it needs no second
//! parse of the file: the declarations it documents come from the tree, and
//! the references inside a comment are read by the Java grammar of types.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Structured comments retain node ranges and tag contents. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/documentation_comments.rs::traditional_comment_builds_tree_with_ranges` |
//! | HTML attribute values retain their contained nodes. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/documentation_comments.rs::html_attribute_value_nodes_retained_while_suppressing_diagnostics` |
//! | Malformed HTML and entities report their own syntax problem. | error path | REQ-5329, REQ-5333, REQ-5334, REQ-5335 | `tests/crates/vlie-documentation-comment-tests/tests/it/syntax_errors.rs::malformed_entities_and_html_report_their_own_problem` |
//! | Malformed tag bodies report their own syntax problem. | error path | REQ-5330, REQ-5331, REQ-5332 | `tests/crates/vlie-documentation-comment-tests/tests/it/syntax_errors.rs::malformed_tag_bodies_report_their_own_problem` |
//! | Comment delimiters and line endings preserve source ranges. | error path | — | `tests/crates/vlie-documentation-comment-tests/tests/it/syntax_errors.rs::block_comment_delimiters_and_line_endings_preserve_ranges` |
//! | Malformed constructs retain erroneous nodes and suppress inner problems. | error path | — | `tests/crates/vlie-documentation-comment-tests/tests/it/documentation_comments/recovery.rs::discarded_constructs_yield_erroneous_nodes_with_ranges_and_no_inner_problems` |
//! | Unicode escapes map back to original source offsets. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/documentation_comments/recovery.rs::unicode_escape_ranges_map_back_to_source_token` |
//! | The standard tag table covers supported tag forms. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/documentation_comments/recovery.rs::standard_tag_table_covers_all_javac_25_tags` |
//! | Markdown code and links retain their ranges. | pure data structure or algorithm | REQ-6834 | `tests/crates/vlie-documentation-comment-tests/tests/it/documentation_comments.rs::markdown_comment_builds_tree_with_code_spans_blocks_and_ranges` |
//! | Markdown line classification distinguishes block markers. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/doc_markdown.rs::a_line_is_classified_by_its_start` |
//! | Invalid Markdown token runs are rejected. | error path | REQ-6834 | `tests/crates/vlie-documentation-comment-tests/tests/it/documentation_comments/recovery.rs::markdown_reader_rejects_invalid_token_runs` |
//! | Markdown attachment joins lines across exactly one break. | pure data structure or algorithm | REQ-6834 | `tests/crates/vlie-documentation-comment-tests/tests/it/attachment.rs::markdown_runs_join_only_across_one_line_break` |
//! | Declaration traversal excludes bodies that doclint does not read. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/attachment.rs::only_documentable_declarations_are_visited_in_source_order` |
//! | Module reference failures report character offsets. | error path | — | `tests/crates/vlie-documentation-comment-tests/tests/it/doc_references.rs::module_name_errors_report_character_offsets` |
//! | Semantic items preserve tag kinds and ranges. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/items.rs::semantic_items_preserve_tag_kinds_and_source_offsets` |
//! | Deprecation is determined by the leading documentation comment. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/documentation_deprecation.rs::the_doc_comment_before_the_first_token_deprecates` |
//! | Markdown reference links exclude defined links and code spans. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/attachment.rs::markdown_reference_links_distinguish_definitions_and_inline_links` |
//! | Nested references in inline tags and attribute values are retained. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/items.rs::nested_inline_and_html_attribute_references_are_read` |
//! | Every node reports its full source span. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/syntax_errors.rs::node_range_accessor_returns_each_nodes_full_source_span` |
//! | Generated comment fragments keep ranges within UTF-8 boundaries. | property over generated input | — | `tests/crates/vlie-documentation-comment-tests/tests/it/syntax_errors.rs::generated_comment_fragments_keep_ranges_on_character_boundaries` |
//! | EOF diagnostics stay within Markdown tokens. | error path | REQ-6834 | `tests/crates/vlie-documentation-comment-tests/tests/it/attachment.rs::markdown_eof_problems_do_not_extend_past_token` |
//! | Fences and spans respect Markdown container boundaries. | pure data structure or algorithm | REQ-6834 | `tests/crates/vlie-documentation-comment-tests/tests/it/doc_markdown.rs::fences_and_unclosed_spans_respect_container_boundaries` |
//! | Escaped parameter names preserve their exact original byte spans. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/items.rs::escaped_parameter_name_retains_exact_source_span` |
//! | HTML attribute escapes retain following text. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/documentation_comments.rs::attribute_escape_retains_text_after_escape` |
//! | Documentation tags retain their form and payload. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/tag_contracts.rs::tag_forms_and_unknown_tags_preserve_payloads` |
//! | Reference modes reject invalid signatures. | error path | REQ-5342, REQ-5343 | `tests/crates/vlie-documentation-comment-tests/tests/it/doc_references.rs::reference_modes_and_parameter_errors_preserve_diagnostics` |
//! | Generated Markdown fragments keep ranges within the token. | property over generated input | REQ-6834 | `tests/crates/vlie-documentation-comment-tests/tests/it/syntax_errors.rs::generated_markdown_fragments_keep_errors_inside_the_token` |
//! | Syntax problems retain their precise source positions. | error path | REQ-5331, REQ-5334, REQ-5337, REQ-5342, REQ-5344 | `tests/crates/vlie-documentation-comment-tests/tests/it/syntax_errors.rs::diagnostic_spans_match_the_failing_character` |
//! | Reference qualifier and parameter combinations retain component ranges. | property over generated input | — | `tests/crates/vlie-documentation-comment-tests/tests/it/doc_references.rs::parameter_and_qualifier_combinations_retain_component_ranges` |
//! | Fences close only at the matching run and container. | property over generated input | REQ-6834 | `tests/crates/vlie-documentation-comment-tests/tests/it/doc_markdown.rs::matching_fence_lengths_and_quote_depths_protect_only_literal_code` |
//! | Edited value tags with non-text children have no format. | error path | — | `tests/crates/vlie-documentation-comment-tests/tests/it/items.rs::edited_value_tag_with_nontext_content_has_no_format` |
//! | Escaped documentation markers retain original ranges. | pure data structure or algorithm | — | `tests/crates/vlie-documentation-comment-tests/tests/it/tag_contracts.rs::escaped_at_signs_and_braces_are_text_with_original_ranges` |

mod items;
mod markdown;
mod reference;

mod scan;
mod scan_html;
mod scan_tags;
mod tags;
mod text;
mod tree;

pub use items::{DocItem, ReferenceTag};
pub use tags::{
    DeclarationKind, DeclarationKinds, STANDARD_TAGS, StandardTag, TagContent, TagForm, TagSpec,
    lookup_tag,
};
pub use tree::{
    AttributeValueKind, BlockTag, BlockTagKind, DocNode, DocParamType, DocReference, HtmlAttribute,
    HtmlStartTag, InlineTag, MarkdownCodeKind, Snippet,
};

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::parser::{SyntaxNode, SyntaxToken};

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

/// What a `/** */` or `///` documentation comment holds: its syntax
/// problems and its owned syntax tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocComment {
    /// Its syntax problems.
    pub problems: Vec<DocProblem>,
    /// The main description nodes preceding the first block tag.
    pub main_description: Vec<DocNode>,
    /// The block tags following the main description.
    pub block_tags: Vec<BlockTag>,
    /// The references of a Markdown comment's reference links, such as
    /// `[String]`, which the comment defines no link for.
    pub markdown_links: Vec<DocReference>,
}

impl DocComment {
    /// Whether text, HTML, an inline tag, or code precedes the first block
    /// tag.
    pub fn has_main_description(&self) -> bool {
        !self.main_description.is_empty()
    }

    /// Whether the comment holds a valid `{@inheritDoc}` inline tag.
    pub fn inherits_doc(&self) -> bool {
        let mut work: Vec<&DocNode> = self.main_description.iter().collect();
        for tag in &self.block_tags {
            work.extend(tag.content.iter());
        }
        while let Some(node) = work.pop() {
            if let DocNode::InlineTag(inline) = node {
                if inline.name == "inheritDoc" {
                    return true;
                }
                work.extend(inline.content.iter());
            }
        }
        false
    }

    /// The comment's block tags as [`DocTag`] entries, each with the offset
    /// of its `@` relative to the comment's first token start.
    pub fn doc_tags(&self) -> Vec<(DocTag, TextSize)> {
        self.block_tags
            .iter()
            .map(|tag| {
                let doc_tag = match &tag.kind {
                    BlockTagKind::Param {
                        type_parameter,
                        param_name,
                        ..
                    } => DocTag::Param {
                        type_parameter: *type_parameter,
                        name: param_name.clone(),
                    },
                    BlockTagKind::Standard if tag.name == "deprecated" => DocTag::Deprecated,
                    _ => DocTag::Other,
                };
                (doc_tag, tag.range.start())
            })
            .collect()
    }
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
    let (first, rest) = lines.split_first()?;
    parse_markdown_run(first, rest)
}

fn parse_markdown_run(first: &SyntaxToken, rest: &[SyntaxToken]) -> Option<DocComment> {
    let lines = std::iter::once(first).chain(rest);
    if !is_markdown_line(first)
        || lines.clone().zip(rest).any(|(previous, line)| {
            !is_markdown_line(line) || previous_markdown_line(line).as_ref() != Some(previous)
        })
    {
        return None;
    }
    let first = first.text_range().start();
    let texts: Vec<(&str, u32)> = lines
        .map(|t| (t.text(), u32::from(t.text_range().start() - first)))
        .collect();
    let text = text::markdown_comment_text(&texts)?;
    Some(read(&text, scan::Style::Markdown))
}

fn read(text: &text::CommentText, style: scan::Style) -> DocComment {
    let scanned = scan::scan(text, style);
    DocComment {
        problems: scanned.problems,
        main_description: scanned.main_description,
        block_tags: scanned.block_tags,
        markdown_links: scanned.markdown_links,
    }
}

/// The documentation comment a declaration takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachedComment {
    /// A `/** */` comment.
    Block(SyntaxToken),
    /// A run of `///` lines, a Markdown comment (JEP 467), one token a line.
    Markdown {
        /// The first line of the comment.
        first: SyntaxToken,
        /// The remaining consecutive lines.
        rest: Vec<SyntaxToken>,
    },
}

impl AttachedComment {
    /// The comment's first token, whose start its problems' ranges are
    /// relative to.
    pub fn first_token(&self) -> &SyntaxToken {
        match self {
            AttachedComment::Block(token) | AttachedComment::Markdown { first: token, .. } => token,
        }
    }

    /// Reads the comment, or `None` for one that isn't a documentation
    /// comment javac reads.
    pub fn parse(&self) -> Option<DocComment> {
        match self {
            AttachedComment::Block(token) => parse(token.text()),
            AttachedComment::Markdown { first, rest } => parse_markdown_run(first, rest),
        }
    }
}

/// The documentation comment that starts at `token`, one
/// [`starts_doc_comment`] accepts: the token itself, or the run of `///`
/// lines it opens.
pub fn comment_starting_at(token: &SyntaxToken) -> Option<AttachedComment> {
    if !starts_doc_comment(token) {
        return None;
    }
    if token.kind() == SyntaxKind::DOC_COMMENT {
        return Some(AttachedComment::Block(token.clone()));
    }
    let mut rest = Vec::new();
    let mut between = Vec::new();
    let mut next = token.next_token();
    while let Some(t) = next {
        next = t.next_token();
        if matches!(t.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE) {
            between.push(t);
        } else if is_markdown_line(&t) && joins_markdown_lines(&between) {
            between.clear();
            rest.push(t);
        } else {
            break;
        }
    }
    Some(AttachedComment::Markdown {
        first: token.clone(),
        rest,
    })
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
        SyntaxKind::LINE_COMMENT => {
            is_markdown_line(token) && previous_markdown_line(token).is_none()
        }
        _ => false,
    }
}

/// The preceding line of the same Markdown comment, if there is one.
fn previous_markdown_line(token: &SyntaxToken) -> Option<SyntaxToken> {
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
    previous.filter(|p| is_markdown_line(p) && joins_markdown_lines(&between))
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
    Some(AttachedComment::Markdown {
        first: trivia[first].clone(),
        rest: trivia[first + 1..=last]
            .iter()
            .filter(|t| is_markdown_line(t))
            .cloned()
            .collect(),
    })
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
