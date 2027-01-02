// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Block tag, inline tag, and `{@snippet}` parsing for [`Scanner`].

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;

use super::reference::Mode;
use super::scan::{
    Failure, Phase, Scanner, is_horizontal_white, is_identifier_part, is_identifier_start,
    is_unquoted_attribute_end, is_white,
};
use super::tags::{StandardTag, lookup_tag};
use super::tree::{
    AttributeValueKind, BlockTag, BlockTagKind, DocNode, DocReference, HtmlAttribute, InlineTag,
    Snippet,
};
use vlie_core::is_java_identifier_start;

/// How an inline tag's plain text treats the white space it starts with.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Leading {
    RemoveAll,
    RemoveFirstSpace,
    RetainAll,
}

/// Parsed payload of an inline tag's body.
struct InlineBody {
    closed: bool,
    reference: Option<Box<DocReference>>,
    snippet: Option<Snippet>,
    content: Vec<DocNode>,
}

impl Scanner<'_> {
    /// Reads an inline tag, standing at its `@`.
    pub(super) fn inline_tag(&mut self) -> DocNode {
        let p = self.bp - 1;
        let mark = self.mark();
        self.next();
        if !is_identifier_start(self.ch) {
            let pref = self.bp;
            return self.erroneous(DiagnosticKind::DocNoTagName, p, Some(pref));
        }
        let name_start = self.bp;
        let name = self.read_tag_name();
        let name_end = self.bp;
        let result = match lookup_tag(&name) {
            None => {
                self.skip_white();
                self.inline_text(Leading::RemoveAll).map(|text_node| {
                    self.next();
                    InlineBody {
                        closed: true,
                        reference: None,
                        snippet: None,
                        content: text_node.into_iter().collect(),
                    }
                })
            }
            Some(spec) => {
                if !spec.tag.keeps_white_space() {
                    self.skip_white();
                }
                if spec.is_block_only() {
                    // A block tag written inline is read as unknown text.
                    self.inline_text(Leading::RemoveAll).map(|text_node| {
                        self.next();
                        InlineBody {
                            closed: true,
                            reference: None,
                            snippet: None,
                            content: text_node.into_iter().collect(),
                        }
                    })
                } else {
                    self.inline_tag_body(spec.tag)
                }
            }
        };
        match result {
            Ok(body) => DocNode::InlineTag(Box::new(InlineTag {
                name: SmolStr::new(name),
                range: self.range(p, self.bp),
                name_range: self.range(name_start, name_end),
                closed: body.closed,
                reference: body.reference,
                snippet: body.snippet,
                content: body.content,
            })),
            Err((kind, pref)) => {
                self.discard(mark);
                self.erroneous(kind, p, pref)
            }
        }
    }

    fn inline_tag_body(&mut self, tag: StandardTag) -> Result<InlineBody, Failure> {
        let mut closed = true;
        let mut reference = None;
        let mut snippet = None;
        let mut content = Vec::new();
        match tag {
            StandardTag::Code | StandardTag::Literal => {
                if let Some(text_node) = self.inline_text(Leading::RemoveFirstSpace)? {
                    content.push(text_node);
                }
                self.next();
            }
            StandardTag::DocRoot => {
                if self.ch == '}' {
                    self.next();
                } else {
                    let at = self.bp;
                    self.inline_text(Leading::RemoveAll)?;
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, Some(at)));
                }
            }
            StandardTag::Index => {
                self.skip_white();
                if self.ch == '}' {
                    return Err((DiagnosticKind::DocNoContent, None));
                }
                let term = if self.ch == '"' {
                    self.quoted_string()
                } else {
                    self.inline_word()
                };
                let Some((term_start, term_end)) = term else {
                    return Err((DiagnosticKind::DocNoContent, None));
                };
                content.push(DocNode::Text {
                    text: self.slice(term_start, term_end),
                    range: self.range(term_start, term_end),
                });
                self.skip_white();
                if self.ch == '}' {
                    self.next();
                } else {
                    let (desc, desc_closed) = self.inline_content();
                    content.extend(desc);
                    closed = desc_closed;
                }
            }
            StandardTag::InheritDoc => {
                reference = self.reference(Mode::TypeOnly)?.map(Box::new);
                self.skip_white();
                if self.ch == '}' {
                    self.next();
                } else {
                    let at = self.bp;
                    self.inline_text(Leading::RemoveAll)?;
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, Some(at)));
                }
            }
            StandardTag::Link | StandardTag::LinkPlain => {
                reference = self.reference(Mode::TypeOrMember)?.map(Box::new);
                let (label, label_closed) = self.inline_content();
                content = label;
                closed = label_closed;
            }
            StandardTag::Return | StandardTag::Summary => {
                let (desc, desc_closed) = self.inline_content();
                content = desc;
                closed = desc_closed;
            }
            StandardTag::Snippet => {
                snippet = Some(self.snippet()?);
            }
            StandardTag::SystemProperty => {
                self.skip_white();
                if self.ch == '}' {
                    return Err((DiagnosticKind::DocNoContent, None));
                }
                let prop_start = self.bp;
                self.next();
                while (self.more() && is_identifier_part(self.ch)) || self.ch == '.' {
                    self.next();
                }
                let prop_end = self.bp;
                self.skip_white();
                if self.ch != '}' {
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, None));
                }
                self.next();
                content.push(DocNode::Text {
                    text: self.slice(prop_start, prop_end),
                    range: self.range(prop_start, prop_end),
                });
            }
            StandardTag::Value => {
                self.skip_white();
                match self.ch {
                    '%' => {
                        if let Some((fmt_start, fmt_end)) = self.inline_word() {
                            content.push(DocNode::Text {
                                text: self.slice(fmt_start, fmt_end),
                                range: self.range(fmt_start, fmt_end),
                            });
                        }
                        self.skip_white();
                    }
                    '"' => {
                        if let Some((fmt_start, fmt_end)) = self.quoted_string() {
                            content.push(DocNode::Text {
                                text: self.slice(fmt_start, fmt_end),
                                range: self.range(fmt_start, fmt_end),
                            });
                        }
                        self.skip_white();
                    }
                    _ => {}
                }
                reference = self.reference(Mode::Member)?.map(Box::new);
                self.skip_white();
                if self.ch != '}' {
                    self.next();
                    return Err((DiagnosticKind::DocUnexpectedContent, None));
                }
                self.next();
            }
            _ => unreachable!("{tag:?} is a block tag"),
        }
        Ok(InlineBody {
            closed,
            reference,
            snippet,
            content,
        })
    }

    fn snippet(&mut self) -> Result<Snippet, Failure> {
        self.skip_white();
        let attributes = self.snippet_attributes();
        let at_end = |s: &Self| !s.more();
        match self.ch {
            '}' => {
                self.next();
                Ok(Snippet {
                    attributes,
                    body: None,
                    body_range: None,
                })
            }
            ':' => {
                self.newline = false;
                self.next();
                while self.more() && is_horizontal_white(self.ch) {
                    self.next();
                }
                if !self.newline {
                    return Err(if at_end(self) {
                        (DiagnosticKind::DocNoContent, None)
                    } else {
                        (DiagnosticKind::DocUnexpectedContent, None)
                    });
                }
                self.next();
                let body_start = self.bp;
                let body_node = self.inline_text(Leading::RetainAll)?;
                let body_end = self.bp;
                self.next();
                let (body, body_range) = match body_node {
                    Some(DocNode::Text { text, range }) => (Some(text), Some(range)),
                    _ => (
                        Some(SmolStr::new_static("")),
                        Some(self.range(body_start, body_end)),
                    ),
                };
                Ok(Snippet {
                    attributes,
                    body,
                    body_range,
                })
            }
            _ if at_end(self) => Err((DiagnosticKind::DocNoContent, None)),
            _ => Err((DiagnosticKind::DocUnexpectedContent, None)),
        }
    }

    fn snippet_attributes(&mut self) -> Vec<HtmlAttribute> {
        let mut attrs = Vec::new();
        self.skip_white();
        while self.more() && is_identifier_start(self.ch) {
            let attr_start = self.bp;
            self.read_attribute_name();
            let name_end = self.bp;
            let name = self.slice(attr_start, name_end);
            let name_range = self.range(attr_start, name_end);
            self.skip_white();
            let (value_kind, value, value_range, value_nodes, attr_end) = if self.ch == '=' {
                self.next();
                self.skip_white();
                if self.ch == '\'' || self.ch == '"' {
                    self.newline = false;
                    let quote = self.ch;
                    let kind = if quote == '\'' {
                        AttributeValueKind::SingleQuoted
                    } else {
                        AttributeValueKind::DoubleQuoted
                    };
                    self.next();
                    let val_start = self.bp;
                    while self.more() && self.ch != quote {
                        self.next();
                    }
                    let val_end = self.bp;
                    let val = self.slice(val_start, val_end);
                    let val_range = self.range(val_start, val_end);
                    let nodes = if val_start < val_end {
                        vec![DocNode::Text {
                            text: val.clone(),
                            range: val_range,
                        }]
                    } else {
                        Vec::new()
                    };
                    self.next();
                    let end = self.bp;
                    self.text_start = -1;
                    self.skip_white();
                    (kind, Some(val), Some(val_range), nodes, end)
                } else {
                    let val_start = self.bp;
                    while self.more()
                        && self.ch != '}'
                        && self.ch != ':'
                        && !is_unquoted_attribute_end(self.ch)
                    {
                        self.next();
                    }
                    let val_end = self.bp;
                    let val = self.slice(val_start, val_end);
                    let val_range = self.range(val_start, val_end);
                    let nodes = if val_start < val_end {
                        vec![DocNode::Text {
                            text: val.clone(),
                            range: val_range,
                        }]
                    } else {
                        Vec::new()
                    };
                    self.text_start = -1;
                    self.skip_white();
                    (
                        AttributeValueKind::Unquoted,
                        Some(val),
                        Some(val_range),
                        nodes,
                        val_end,
                    )
                }
            } else {
                (AttributeValueKind::Empty, None, None, Vec::new(), name_end)
            };
            attrs.push(HtmlAttribute {
                name,
                range: self.range(attr_start, attr_end),
                name_range,
                value_kind,
                value,
                value_range,
                value_nodes,
            });
        }
        attrs
    }

    /// Reads a block tag, standing at its `@`.
    pub(super) fn block_tag(&mut self) -> BlockTag {
        self.newline = false;
        let p = self.bp;
        let mark = self.mark();
        self.next();
        if !is_identifier_start(self.ch) {
            let pref = self.bp;
            let _ = self.block_content();
            self.discard(mark);
            let err = self.erroneous(DiagnosticKind::DocNoTagName, p, Some(pref));
            let name_range = self.range(p, p + 1);
            return BlockTag {
                name: SmolStr::new_static(""),
                range: err.range(),
                name_range,
                content_range: TextRange::empty(name_range.end()),
                kind: BlockTagKind::Erroneous,
                content: Vec::new(),
            };
        }
        let name = self.read_tag_name();
        let name_end = self.bp;
        let name_range = self.range(p, name_end);
        let result = match lookup_tag(&name) {
            None => {
                let content = self.block_content();
                Ok((BlockTagKind::Standard, content))
            }
            Some(spec) if spec.is_inline_only() => {
                let err = self.erroneous(DiagnosticKind::DocBadInlineTag, p, None);
                return BlockTag {
                    name: SmolStr::new(name),
                    range: err.range(),
                    name_range,
                    content_range: TextRange::empty(name_range.end()),
                    kind: BlockTagKind::Erroneous,
                    content: Vec::new(),
                };
            }
            Some(spec) => self.block_tag_body(spec.tag),
        };
        match result {
            Ok((kind, content)) => {
                let content_range = block_content_range(&kind, &content, name_range.end());
                let range = TextRange::new(
                    name_range.start(),
                    content_range.end().max(name_range.end()),
                );
                BlockTag {
                    name: SmolStr::new(name),
                    range,
                    name_range,
                    content_range,
                    kind,
                    content,
                }
            }
            Err((kind, pref)) => {
                let _ = self.block_content();
                self.discard(mark);
                let err = self.erroneous(kind, p, pref);
                BlockTag {
                    name: SmolStr::new(name),
                    range: err.range(),
                    name_range,
                    content_range: TextRange::empty(name_range.end()),
                    kind: BlockTagKind::Erroneous,
                    content: Vec::new(),
                }
            }
        }
    }

    fn block_tag_body(
        &mut self,
        tag: StandardTag,
    ) -> Result<(BlockTagKind, Vec<DocNode>), Failure> {
        match tag {
            StandardTag::Exception
            | StandardTag::Throws
            | StandardTag::Provides
            | StandardTag::Uses => {
                self.skip_white();
                let doc_ref = self.reference(Mode::TypeOnly)?.map(Box::new);
                let content = self.block_content();
                Ok((BlockTagKind::Reference(doc_ref), content))
            }
            StandardTag::Param => {
                self.skip_white();
                let param_start = self.bp;
                let type_parameter = self.ch == '<';
                if type_parameter {
                    self.next();
                }
                let (name, name_start, name_end) = self.identifier()?;
                let name_range = self.range(name_start, name_end);
                if type_parameter {
                    if self.ch != '>' {
                        return Err((DiagnosticKind::DocGtExpected, Some(self.bp)));
                    }
                    self.next();
                }
                let param_range = self.range(param_start, self.bp);
                self.skip_white();
                let content = self.block_content();
                Ok((
                    BlockTagKind::Param {
                        type_parameter,
                        param_name: SmolStr::new(name),
                        param_range,
                        name_range,
                    },
                    content,
                ))
            }
            StandardTag::See => self.see(),
            StandardTag::SerialField => {
                self.skip_white();
                let (field_name, field_start, field_end) = self.identifier()?;
                self.skip_white();
                let field_type = self.reference(Mode::TypeOnly)?.map(Box::new);
                let content = if is_white(self.ch) {
                    self.skip_white();
                    self.block_content()
                } else {
                    Vec::new()
                };
                Ok((
                    BlockTagKind::SerialField {
                        field_name: SmolStr::new(field_name),
                        field_name_range: self.range(field_start, field_end),
                        field_type,
                    },
                    content,
                ))
            }
            StandardTag::Spec => {
                self.skip_white();
                let Some((url_start, url_end)) = self.inline_word() else {
                    return Err((DiagnosticKind::DocNoUrl, None));
                };
                let url = self.slice(url_start, url_end);
                if url.chars().all(char::is_whitespace) {
                    return Err((DiagnosticKind::DocNoUrl, None));
                }
                let url_range = self.range(url_start, url_end);
                self.skip_white();
                let content = self.block_content();
                if content.is_empty() {
                    return Err((DiagnosticKind::DocNoTitle, None));
                }
                Ok((BlockTagKind::Spec { url, url_range }, content))
            }
            _ => {
                let content = self.block_content();
                Ok((BlockTagKind::Standard, content))
            }
        }
    }

    fn see(&mut self) -> Result<(BlockTagKind, Vec<DocNode>), Failure> {
        self.skip_white();
        match self.ch {
            '"' => {
                if let Some((str_start, str_end)) = self.quoted_string() {
                    self.skip_white();
                    if self.ch == '@' || !self.more() {
                        let node = DocNode::Text {
                            text: self.slice(str_start, str_end),
                            range: self.range(str_start, str_end),
                        };
                        return Ok((BlockTagKind::Standard, vec![node]));
                    }
                }
            }
            '<' => {
                let content = self.block_content();
                return Ok((BlockTagKind::Standard, content));
            }
            '@' if self.newline => return Err((DiagnosticKind::DocNoContent, None)),
            _ if !self.more() => return Err((DiagnosticKind::DocNoContent, None)),
            c if is_java_identifier_start(c) || c == '#' => {
                let doc_ref = self.reference(Mode::TypeOrMember)?.map(Box::new);
                let content = self.block_content();
                return Ok((BlockTagKind::Reference(doc_ref), content));
            }
            _ => {}
        }
        Err((DiagnosticKind::DocUnexpectedContent, None))
    }

    fn block_content(&mut self) -> Vec<DocNode> {
        while self.more() && is_horizontal_white(self.ch) {
            self.next();
        }
        self.content(Phase::Body).0
    }

    fn inline_content(&mut self) -> (Vec<DocNode>, bool) {
        self.skip_white();
        self.content(Phase::Inline)
    }

    /// Reads an inline tag's plain text up to its unmatched `}`, which it
    /// stands at after.
    fn inline_text(&mut self, leading: Leading) -> Result<Option<DocNode>, Failure> {
        match leading {
            Leading::RemoveAll => self.skip_white(),
            Leading::RemoveFirstSpace => {
                if self.ch == ' ' {
                    self.next();
                }
            }
            Leading::RetainAll => {}
        }
        let start = self.bp;
        let mut depth = 1;
        while self.more() {
            match self.ch {
                '\n' | '\r' | '\u{000C}' | ' ' | '\t' => {}
                '{' => {
                    self.newline = false;
                    self.last_non_white = self.bp as isize;
                    depth += 1;
                }
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let end = self.bp;
                        return Ok((start < end).then(|| DocNode::Text {
                            text: self.slice(start, end),
                            range: self.range(start, end),
                        }));
                    }
                    self.newline = false;
                    self.last_non_white = self.bp as isize;
                }
                _ => {
                    self.newline = false;
                    self.last_non_white = self.bp as isize;
                }
            }
            self.next();
        }
        Err((DiagnosticKind::DocUnterminatedInlineTag, None))
    }
}

/// Computes a block tag's content range from its structured payload and
/// rich-text content nodes, falling back to an empty range at `fallback`.
fn block_content_range(kind: &BlockTagKind, content: &[DocNode], fallback: TextSize) -> TextRange {
    let lead = match kind {
        BlockTagKind::Param { param_range, .. } => Some(*param_range),
        BlockTagKind::Reference(doc_ref) => doc_ref.as_ref().map(|r| r.range),
        BlockTagKind::SerialField {
            field_name_range,
            field_type,
            ..
        } => {
            let end = field_type
                .as_ref()
                .map_or(field_name_range.end(), |t| t.range.end());
            Some(TextRange::new(field_name_range.start(), end))
        }
        BlockTagKind::Spec { url_range, .. } => Some(*url_range),
        BlockTagKind::Standard | BlockTagKind::Erroneous => None,
    };
    let tail = content
        .first()
        .zip(content.last())
        .map(|(first, last)| TextRange::new(first.range().start(), last.range().end()));
    match (lead, tail) {
        (Some(a), Some(b)) => TextRange::new(a.start().min(b.start()), a.end().max(b.end())),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => TextRange::empty(fallback),
    }
}
