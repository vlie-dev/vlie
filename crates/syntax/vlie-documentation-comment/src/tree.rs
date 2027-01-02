// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned syntax tree nodes for parsed Java documentation comments.
//!
//! Every range in this tree is relative to the start of the comment's first
//! token, matching [`super::DocProblem::range`].

use rowan::TextRange;
use smol_str::SmolStr;

/// A block tag at the top level of a documentation comment, such as
/// `@param x the value` or `@see Object`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockTag {
    /// Tag name without the leading `@`, or empty when no name followed `@`.
    pub name: SmolStr,
    /// Full range of the block tag from its `@` through the end of its
    /// content.
    pub range: TextRange,
    /// Range of `@name`, or `@` when no name is present.
    pub name_range: TextRange,
    /// Range of the tag's content after its name, or an empty range at the
    /// end of `name_range` when no content follows.
    pub content_range: TextRange,
    /// Structured payload parsed for standard block tags, or
    /// [`BlockTagKind::Erroneous`] when javac discards the tag.
    pub kind: BlockTagKind,
    /// Rich-text content nodes of the tag (empty for erroneous tags).
    pub content: Vec<DocNode>,
}

/// The structured form of a [`BlockTag`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockTagKind {
    /// `@param name` or `@param <name>` for a type parameter.
    Param {
        /// Whether the name is written in `<>`, naming a type parameter.
        type_parameter: bool,
        /// The documented parameter or type parameter name.
        param_name: SmolStr,
        /// Range of the parameter name, including `<>` when present.
        param_range: TextRange,
        /// Exact source span of the identifier, excluding angle brackets.
        name_range: TextRange,
    },
    /// `@throws`, `@exception`, `@provides`, `@uses`, or `@see` with a
    /// reference (`None` when `}` immediately follows a block reference tag,
    /// matching javac's `DocCommentParser`).
    Reference(Option<Box<DocReference>>),
    /// `@serialField name Type [description]`.
    SerialField {
        /// The documented serial field name.
        field_name: SmolStr,
        /// Range of the field name.
        field_name_range: TextRange,
        /// The parsed field type reference (`None` when `}` immediately
        /// follows the field name).
        field_type: Option<Box<DocReference>>,
    },
    /// `@spec url title`.
    Spec {
        /// The specification URL.
        url: SmolStr,
        /// Range of the specification URL.
        url_range: TextRange,
    },
    /// A standard or unknown block tag carrying rich-text content only.
    Standard,
    /// A block tag whose syntax javac rejects and discards.
    Erroneous,
}

/// An inline tag `{@name ...}` inside a documentation comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineTag {
    /// Tag name without the leading `{@`.
    pub name: SmolStr,
    /// Range covering the tag from `{` through `}` when `closed` is `true`,
    /// or from `{` to the end of the recovered tag when `closed` is `false`.
    pub range: TextRange,
    /// Range of the tag name.
    pub name_range: TextRange,
    /// Whether the closing `}` delimiter was present. When `false`, the tag
    /// reached the end of the comment without closing and `content` holds an
    /// erroneous node for the unterminated body.
    pub closed: bool,
    /// Optional parsed reference for `{@link}`, `{@linkplain}`,
    /// `{@inheritDoc}`, or `{@value}`.
    pub reference: Option<Box<DocReference>>,
    /// Attributes and optional inline body for `{@snippet}`.
    pub snippet: Option<Snippet>,
    /// Content nodes inside the inline tag.
    pub content: Vec<DocNode>,
}

/// The attributes and optional inline body of a `{@snippet}` tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// Attributes written before `:` or `}`, such as `lang="java"`.
    pub attributes: Vec<HtmlAttribute>,
    /// Inline snippet body text after `:`, or `None` for an external snippet.
    pub body: Option<SmolStr>,
    /// Range of the inline snippet body text (an empty range at the body
    /// offset for an empty inline body), or `None` for an external snippet.
    pub body_range: Option<TextRange>,
}

/// A parsed reference in a documentation comment, such as
/// `java.base/java.util.List#add(int, Object)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocReference {
    /// Full reference text as written in the comment.
    pub text: SmolStr,
    /// Full range of the reference.
    pub range: TextRange,
    /// Module name before `/`, when present.
    pub module: Option<SmolStr>,
    /// Range of the module name, when present.
    pub module_range: Option<TextRange>,
    /// Type name before `#` (or the whole reference when it names a type),
    /// when present.
    pub type_text: Option<SmolStr>,
    /// Range of the type name, when present.
    pub type_range: Option<TextRange>,
    /// Member name after `#` (or before `(`), when present.
    pub member: Option<SmolStr>,
    /// Range of the member name, when present.
    pub member_range: Option<TextRange>,
    /// Page fragment name after `##`, when present.
    pub fragment: Option<SmolStr>,
    /// Range of the fragment name, when present.
    pub fragment_range: Option<TextRange>,
    /// Parameter types inside `(...)`, or `None` when no parameter list is
    /// written.
    pub params: Option<Vec<DocParamType>>,
}

/// One parameter entry in a [`DocReference`]'s parameter list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocParamType {
    /// The parameter type as written (e.g. `int`, `Object`, `String...`).
    pub type_text: SmolStr,
    /// Range of the parameter type within the comment.
    pub type_range: TextRange,
    /// Optional parameter name following the type.
    pub name: Option<SmolStr>,
    /// Range of the parameter name, when present.
    pub name_range: Option<TextRange>,
    /// Full range of this parameter entry (type and optional name) within
    /// the comment.
    pub range: TextRange,
}

/// An HTML start tag such as `<a href="https://example.com">` or `<br/>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HtmlStartTag {
    /// Element name without `<` and `>`.
    pub name: SmolStr,
    /// Full range from `<` through `>`.
    pub range: TextRange,
    /// Range of the element name.
    pub name_range: TextRange,
    /// Attributes written on the start tag.
    pub attributes: Vec<HtmlAttribute>,
    /// Whether the tag closes itself with `/>`.
    pub self_closing: bool,
}

/// An attribute on an [`HtmlStartTag`] or [`Snippet`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HtmlAttribute {
    /// Attribute name.
    pub name: SmolStr,
    /// Full range of the attribute including any `=value`.
    pub range: TextRange,
    /// Range of the attribute name.
    pub name_range: TextRange,
    /// How the attribute value was quoted.
    pub value_kind: AttributeValueKind,
    /// Raw attribute value text without surrounding quotes, when a value was
    /// given.
    pub value: Option<SmolStr>,
    /// Range of the attribute value (inside quotes for quoted values), when
    /// a value was given.
    pub value_range: Option<TextRange>,
    /// Parsed child nodes inside the attribute value (text runs, entities,
    /// inline tags, or recovered erroneous nodes for HTML attributes; plain
    /// text for snippet attributes). Empty when no value was given or the
    /// value is empty.
    pub value_nodes: Vec<DocNode>,
}

/// How an [`HtmlAttribute`] value is delimited.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AttributeValueKind {
    /// Boolean attribute with no `=value`.
    Empty,
    /// Unquoted value (`name=value`).
    Unquoted,
    /// Single-quoted value (`name='value'`).
    SingleQuoted,
    /// Double-quoted value (`name="value"`).
    DoubleQuoted,
}

/// The kind of a literal code construct in a Markdown (`///`) comment.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MarkdownCodeKind {
    /// Inline code span delimited by backticks.
    Span,
    /// Fenced code block delimited by backtick or tilde fences.
    FencedBlock,
    /// Indented code block indented four or more spaces past its container.
    IndentedBlock,
}

/// A node in a documentation comment's main description or tag content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocNode {
    /// A run of plain text (including escape sequences such as `@@`).
    Text {
        /// The text content.
        text: SmolStr,
        /// Range relative to the comment token's start.
        range: TextRange,
    },
    /// An HTML character entity such as `&amp;`, `&#64;`, or `&#x41;`.
    Entity {
        /// Entity name or numeric code without `&` and `;`.
        name: SmolStr,
        /// Range covering `&...;`.
        range: TextRange,
    },
    /// An HTML start tag such as `<p>` or `<br/>`.
    HtmlStartTag(HtmlStartTag),
    /// An HTML end tag such as `</p>`.
    HtmlEndTag {
        /// Element name without `</` and `>`.
        name: SmolStr,
        /// Range covering `</name>`.
        range: TextRange,
    },
    /// An HTML comment `<!-- ... -->`.
    HtmlComment {
        /// Full comment text including `<!--` and `-->`.
        text: SmolStr,
        /// Range covering `<!-- ... -->`.
        range: TextRange,
    },
    /// An HTML doctype `<!DOCTYPE ...>` or CDATA section `<![CDATA[...]]>`.
    HtmlRaw {
        /// Full construct text.
        text: SmolStr,
        /// Range covering the construct.
        range: TextRange,
    },
    /// An inline tag `{@name ...}`.
    InlineTag(Box<InlineTag>),
    /// A Markdown code span or code block in a `///` comment.
    MarkdownCode {
        /// Whether this is a code span, fenced block, or indented block.
        kind: MarkdownCodeKind,
        /// Raw code text.
        text: SmolStr,
        /// Range relative to the first `///` token's start.
        range: TextRange,
    },
    /// A malformed or discarded construct with no children.
    Erroneous {
        /// Range of the discarded construct.
        range: TextRange,
    },
}

impl DocNode {
    /// Returns the source range of this node relative to the comment's first
    /// token start.
    pub fn range(&self) -> TextRange {
        match self {
            DocNode::Text { range, .. }
            | DocNode::Entity { range, .. }
            | DocNode::HtmlEndTag { range, .. }
            | DocNode::HtmlComment { range, .. }
            | DocNode::HtmlRaw { range, .. }
            | DocNode::MarkdownCode { range, .. }
            | DocNode::Erroneous { range } => *range,
            DocNode::HtmlStartTag(tag) => tag.range,
            DocNode::InlineTag(tag) => tag.range,
        }
    }
}
