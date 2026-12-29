// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The tags and references of a parsed comment that the checks of javac's
//! `reference` group and the language server read, as a view of its tree.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;

use super::{BlockTag, BlockTagKind, DocComment, DocNode, DocReference, InlineTag};

/// Which tag holds a reference.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ReferenceTag {
    /// `{@link}`, `{@linkplain}` or a Markdown reference link.
    Link,
    /// `@see`.
    See,
    /// `{@inheritDoc Type}`.
    InheritDoc,
    /// `@serialField`.
    SerialField,
    /// `@throws` or `@exception`.
    Throws,
    /// `@provides`.
    Provides,
    /// `@uses`.
    Uses,
}

/// A tag the semantic checks read, with its ranges relative to the start of
/// the comment's first token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocItem<'a> {
    /// A tag with a reference, such as `@see` or `@throws`.
    Reference {
        /// The tag.
        tag: ReferenceTag,
        /// The offset of the tag's `@`, of an inline tag's `{`, or of a
        /// Markdown link's reference.
        tag_at: TextSize,
        /// The reference.
        reference: &'a DocReference,
    },
    /// `{@value}`.
    Value {
        /// The offset of the tag's `{`.
        tag_at: TextSize,
        /// The referenced member.
        reference: Option<&'a DocReference>,
        /// Where the format stands and whether it holds exactly one `%`.
        format: Option<(TextRange, bool)>,
    },
    /// `@param name` or `@param <name>`.
    Param {
        /// The offset of the tag's `@`.
        tag_at: TextSize,
        /// Whether the name is written in `<>`.
        type_parameter: bool,
        /// The documented name.
        name: &'a SmolStr,
        /// Where the name stands.
        range: TextRange,
    },
    /// `@return` or `{@return}`.
    Return {
        /// The offset of the tag's `@`, or of an inline tag's `{`.
        tag_at: TextSize,
    },
}

impl DocComment {
    /// The tags and references the semantic checks read, the block tags and
    /// the inline tags nested anywhere, in no order a reader may rely on.
    pub fn items(&self) -> Vec<DocItem<'_>> {
        let mut items: Vec<DocItem<'_>> = self
            .markdown_links
            .iter()
            .map(|reference| DocItem::Reference {
                tag: ReferenceTag::Link,
                tag_at: reference.range.start(),
                reference,
            })
            .collect();
        let mut work: Vec<&DocNode> = self.main_description.iter().collect();
        for tag in &self.block_tags {
            items.extend(block_item(tag));
            work.extend(&tag.content);
        }
        while let Some(node) = work.pop() {
            match node {
                DocNode::InlineTag(inline) => {
                    items.extend(inline_item(inline));
                    work.extend(&inline.content);
                }
                DocNode::HtmlStartTag(element) => {
                    work.extend(element.attributes.iter().flat_map(|a| &a.value_nodes));
                }
                _ => {}
            }
        }
        items
    }
}

fn block_item(tag: &BlockTag) -> Option<DocItem<'_>> {
    let tag_at = tag.range.start();
    let referring = |kind, reference| DocItem::Reference {
        tag: kind,
        tag_at,
        reference,
    };
    match &tag.kind {
        BlockTagKind::Param {
            type_parameter,
            param_name,
            param_range,
        } => {
            // The range of a type parameter's name holds its `<>` too.
            let range = if *type_parameter {
                let end = param_range.end() - TextSize::of('>');
                TextRange::new(end - TextSize::of(param_name.as_str()), end)
            } else {
                *param_range
            };
            Some(DocItem::Param {
                tag_at,
                type_parameter: *type_parameter,
                name: param_name,
                range,
            })
        }
        BlockTagKind::Reference(Some(reference)) => {
            let kind = match tag.name.as_str() {
                "see" => ReferenceTag::See,
                "provides" => ReferenceTag::Provides,
                "uses" => ReferenceTag::Uses,
                _ => ReferenceTag::Throws,
            };
            Some(referring(kind, reference))
        }
        BlockTagKind::SerialField { field_type, .. } => field_type
            .as_deref()
            .map(|reference| referring(ReferenceTag::SerialField, reference)),
        BlockTagKind::Standard if tag.name == "return" => Some(DocItem::Return { tag_at }),
        _ => None,
    }
}

fn inline_item(tag: &InlineTag) -> Option<DocItem<'_>> {
    let tag_at = tag.range.start();
    let kind = match tag.name.as_str() {
        "return" => return Some(DocItem::Return { tag_at }),
        "value" => {
            let format = tag.content.first().and_then(|node| match node {
                DocNode::Text { text, range } => {
                    Some((*range, text.matches('%').count() == 1))
                }
                _ => None,
            });
            return Some(DocItem::Value {
                tag_at,
                reference: tag.reference.as_deref(),
                format,
            });
        }
        "inheritDoc" => ReferenceTag::InheritDoc,
        _ => ReferenceTag::Link,
    };
    tag.reference
        .as_deref()
        .map(|reference| DocItem::Reference {
            tag: kind,
            tag_at,
            reference,
        })
}
