// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HTML element, comment, doctype, CDATA, and attribute parsing for
//! [`Scanner`].

use vlie_common::DiagnosticKind;

use super::scan::{
    Scanner, is_identifier_part, is_identifier_start, is_unquoted_attribute_end,
};
use super::tree::{AttributeValueKind, DocNode, HtmlAttribute, HtmlStartTag};

impl Scanner<'_> {
    /// Reads an HTML construct, standing at its `<`. A malformed one is read
    /// again as text from the character after the `<`.
    pub(super) fn html(&mut self) -> DocNode {
        let p = self.bp;
        self.next();
        if is_identifier_start(self.ch) {
            let name_start = self.bp;
            self.read_identifier();
            let name_end = self.bp;
            let name = self.slice(name_start, name_end);
            let name_range = self.range(name_start, name_end);
            // javac's `-Xdoclint` never reports diagnostics inside an
            // attribute's value, while still parsing entities and inline tags
            // into the attribute's value nodes.
            let mark = self.mark();
            let attributes = self.html_attributes();
            self.discard(mark);
            let self_closing = if self.ch == '/' {
                self.next();
                true
            } else {
                false
            };
            if self.ch == '>' {
                self.next();
                return DocNode::HtmlStartTag(HtmlStartTag {
                    name,
                    range: self.range(p, self.bp),
                    name_range,
                    attributes,
                    self_closing,
                });
            }
        } else if self.ch == '/' {
            self.next();
            if is_identifier_start(self.ch) {
                let name_start = self.bp;
                self.read_identifier();
                let name_end = self.bp;
                let name = self.slice(name_start, name_end);
                self.skip_white();
                if self.ch == '>' {
                    self.next();
                    return DocNode::HtmlEndTag {
                        name,
                        range: self.range(p, self.bp),
                    };
                }
            }
        } else if self.ch == '!' {
            self.next();
            if self.ch == '-' {
                self.next();
                if self.ch == '-' {
                    self.next();
                    while self.more() {
                        let mut dashes = 0;
                        while self.more() && self.ch == '-' {
                            dashes += 1;
                            self.next();
                        }
                        if dashes >= 2 && self.ch == '>' {
                            self.next();
                            return DocNode::HtmlComment {
                                text: self.slice(p, self.bp),
                                range: self.range(p, self.bp),
                            };
                        }
                        self.next();
                    }
                }
            } else if is_identifier_start(self.ch) && self.word_is("doctype") {
                self.read_identifier();
                self.next();
                self.skip_white();
                while self.more() {
                    if self.ch == '>' {
                        self.next();
                        return DocNode::HtmlRaw {
                            text: self.slice(p, self.bp),
                            range: self.range(p, self.bp),
                        };
                    }
                    self.next();
                }
            } else {
                for c in "[CDATA[".chars() {
                    if self.ch == c {
                        self.next();
                    } else {
                        return self.erroneous(DiagnosticKind::DocInvalidHtml, p, None);
                    }
                }
                while self.more() {
                    if self.ch == ']' {
                        let mut brackets = 0;
                        while self.more() && self.ch == ']' {
                            brackets += 1;
                            self.next();
                        }
                        if brackets >= 2 && self.ch == '>' {
                            self.next();
                            return DocNode::HtmlRaw {
                                text: self.slice(p, self.bp),
                                range: self.range(p, self.bp),
                            };
                        }
                    } else {
                        self.next();
                    }
                }
                return self.erroneous(DiagnosticKind::DocInvalidHtml, p, None);
            }
        }
        self.bp = p + 1;
        self.ch = self.at(self.bp);
        self.erroneous(DiagnosticKind::DocMalformedHtml, p, None)
    }

    fn html_attributes(&mut self) -> Vec<HtmlAttribute> {
        let mut attrs = Vec::new();
        self.skip_white();
        while self.more() && is_identifier_start(self.ch) {
            let attr_start = self.bp;
            self.read_attribute_name();
            let name_end = self.bp;
            let name = self.slice(attr_start, name_end);
            let name_range = self.range(attr_start, name_end);
            self.skip_white();
            let mut value_nodes = Vec::new();
            let (value_kind, value, value_range, attr_end) = if self.ch == '=' {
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
                    self.text_start = self.bp as isize;
                    while self.more() && self.ch != quote {
                        self.attribute_value_char(&mut value_nodes);
                    }
                    let val_end = self.bp;
                    self.pending(self.bp as isize - 1, &mut value_nodes);
                    let val = self.slice(val_start, val_end);
                    let val_range = self.range(val_start, val_end);
                    self.next();
                    let end = self.bp;
                    self.skip_white();
                    (kind, Some(val), Some(val_range), end)
                } else {
                    let val_start = self.bp;
                    self.text_start = self.bp as isize;
                    while self.more() && !is_unquoted_attribute_end(self.ch) {
                        self.attribute_value_char(&mut value_nodes);
                    }
                    let val_end = self.bp;
                    self.pending(self.bp as isize - 1, &mut value_nodes);
                    let val = self.slice(val_start, val_end);
                    let val_range = self.range(val_start, val_end);
                    self.skip_white();
                    (
                        AttributeValueKind::Unquoted,
                        Some(val),
                        Some(val_range),
                        val_end,
                    )
                }
            } else {
                (AttributeValueKind::Empty, None, None, name_end)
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

    fn attribute_value_char(&mut self, value_nodes: &mut Vec<DocNode>) {
        match self.ch {
            '&' => {
                self.entity_node(value_nodes);
            }
            '{' => {
                self.inline_tag_or_brace(value_nodes);
            }
            _ => self.next(),
        }
    }

    /// Whether the identifier at the current character is `word`, in any
    /// case.
    fn word_is(&self, word: &str) -> bool {
        let mut end = self.bp + 1;
        while end < self.chars.len() && is_identifier_part(self.chars[end]) {
            end += 1;
        }
        let found: String = self.chars[self.bp..end].iter().collect();
        found.to_lowercase() == word
    }
}
