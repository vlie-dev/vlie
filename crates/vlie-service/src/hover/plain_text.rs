// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Hover content for a reader that renders no Markdown.

use super::HoverResult;

impl HoverResult {
    /// The content without Markdown syntax, for a reader that renders none.
    pub fn plain_text(&self) -> String {
        markdown_to_plain_text(&self.markdown)
    }
}

/// Render CommonMark for a reader that supports plain text only.
pub fn markdown_to_plain_text(markdown: &str) -> String {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};

    fn end_line(out: &mut String, lines: usize) {
        if out.is_empty() {
            return;
        }
        let written = out.len() - out.trim_end_matches('\n').len();
        out.extend(std::iter::repeat_n('\n', lines.saturating_sub(written)));
    }

    let mut out = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Text(text)
            | Event::Code(text)
            | Event::Html(text)
            | Event::InlineHtml(text) => out.push_str(&text),
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::Start(Tag::Item) => {
                end_line(&mut out, 1);
                out.push_str("- ");
            }
            Event::Start(Tag::Paragraph | Tag::CodeBlock(_) | Tag::Heading { .. })
                if !out.ends_with("- ") =>
            {
                end_line(&mut out, 2);
            }
            Event::End(TagEnd::Paragraph | TagEnd::CodeBlock | TagEnd::Heading(_)) => {
                end_line(&mut out, 1);
            }
            _ => {}
        }
    }
    out.trim_end().to_owned()
}
