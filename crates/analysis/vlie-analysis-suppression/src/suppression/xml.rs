// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Android Lint `tools:ignore` attribute in XML resources (SPC-0240).

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use super::{Suppression, SuppressionSource};

/// Reads the `tools:ignore="Id1,Id2"` attributes of the XML source `text`:
/// one [`Suppression`] for each element that has one, in source order,
/// covering its opening `<` through the end of its closing tag, of `/>` when
/// it closes itself, or of its opening tag when nothing closes it.
///
/// One pass over the text, which keeps the open elements of each name.
pub(super) fn tools_ignore(text: &str) -> Vec<Suppression> {
    let mut out: Vec<Suppression> = Vec::new();
    // The entry of `out` each open element has, innermost last.
    let mut open: FxHashMap<&str, Vec<Option<usize>>> = FxHashMap::default();
    let mut tags = Tags {
        text,
        at: 0,
        bytes_scanned: 0,
    };
    let mut tags_seen = 0usize;
    for tag in &mut tags {
        tags_seen += 1;
        match tag.form {
            TagForm::Closing => {
                if let Some(Some(entry)) = open.get_mut(tag.name).and_then(Vec::pop) {
                    let start = out[entry].scope.start();
                    out[entry].scope = TextRange::new(start, tag.range.end());
                }
            }
            TagForm::Opening | TagForm::SelfClosing => {
                let entry = ignored_names(tag.attributes).map(|names| {
                    out.push(Suppression {
                        scope: tag.range,
                        names,
                        source: SuppressionSource::AndroidLint,
                    });
                    out.len() - 1
                });
                if tag.form == TagForm::Opening {
                    open.entry(tag.name).or_default().push(entry);
                }
            }
        }
    }
    tracing::trace!(
        target: "vlie_analysis_suppression::xml",
        text_len = text.len(),
        bytes_scanned = tags.bytes_scanned,
        tags = tags_seen,
        suppressions = out.len(),
        "scanned XML suppressions"
    );
    out
}

/// How a tag relates to its element.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TagForm {
    Opening,
    Closing,
    SelfClosing,
}

/// One tag of an element.
struct Tag<'a> {
    name: &'a str,
    form: TagForm,
    /// The text between the name and the end of the tag.
    attributes: &'a str,
    /// From the tag's `<` through its `>`.
    range: TextRange,
}

/// The tags of an XML text, without those in comments and CDATA sections.
/// It ends at a comment, a section or a tag that the text leaves open.
struct Tags<'a> {
    text: &'a str,
    at: usize,
    bytes_scanned: usize,
}

impl<'a> Iterator for Tags<'a> {
    type Item = Tag<'a>;

    fn next(&mut self) -> Option<Tag<'a>> {
        loop {
            let rest = &self.text[self.at..];
            let Some(offset) = rest.find('<') else {
                self.bytes_scanned += rest.len();
                self.at = self.text.len();
                return None;
            };
            self.bytes_scanned += offset + 1;
            let start = self.at + offset;
            let markup = &self.text[start..];
            let skipped = [("<!--", "-->"), ("<![CDATA[", "]]>")]
                .into_iter()
                .find_map(|(open, close)| Some((open.len(), close, markup.strip_prefix(open)?)));
            if let Some((open, close, content)) = skipped {
                let Some(close_offset) = content.find(close) else {
                    self.bytes_scanned += (open - 1) + content.len();
                    self.at = self.text.len();
                    return None;
                };
                self.bytes_scanned += (open - 1) + close_offset + close.len();
                self.at = start + open + close_offset + close.len();
                continue;
            }
            let (closing, name_start) = match markup.as_bytes().get(1) {
                Some(b'/') => (true, start + 2),
                _ => (false, start + 1),
            };
            let name_len = name_length(&self.text[name_start..]);
            self.bytes_scanned += usize::from(closing) + name_len;
            if name_len == 0 {
                self.at = name_start;
                continue;
            }
            let name_end = name_start + name_len;
            let after_name = &self.text[name_end..];
            let Some(tag_len) = tag_length(after_name) else {
                self.bytes_scanned += after_name.len();
                self.at = self.text.len();
                return None;
            };
            self.bytes_scanned += tag_len;
            let end = name_end + tag_len;
            self.at = end;
            let form = if closing {
                TagForm::Closing
            } else if self.text[..end].ends_with("/>") {
                TagForm::SelfClosing
            } else {
                TagForm::Opening
            };
            return Some(Tag {
                name: &self.text[name_start..name_end],
                form,
                attributes: &self.text[name_end..end],
                range: TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32)),
            });
        }
    }
}

/// How many bytes of `text` its leading XML name takes. An ASCII subset is
/// enough: Android names are ASCII.
fn name_length(text: &str) -> usize {
    text.bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
        .count()
}

/// How many bytes of `text` belong to the tag it continues, through the
/// first `>` outside quotes.
fn tag_length(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, byte) in text.bytes().enumerate() {
        match (quote, byte) {
            (Some(open), _) if byte == open => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'>') => return Some(at + 1),
            (None, _) => {}
        }
    }
    None
}

/// The issue IDs of the `tools:ignore` attribute in `attributes`, the part
/// of an opening tag after its name.
fn ignored_names(attributes: &str) -> Option<Box<[SmolStr]>> {
    let mut rest = attributes;
    loop {
        // The next name or quoted text that no attribute owns.
        let start = rest.find(|c: char| {
            c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '"' | '\'')
        })?;
        rest = &rest[start..];
        let (name, after) = rest.split_at(name_length(rest));
        let value = match name {
            "" => rest,
            _ => match after.trim_ascii_start().strip_prefix('=') {
                Some(value) => value.trim_ascii_start(),
                None => {
                    rest = after;
                    continue;
                }
            },
        };
        let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            rest = value;
            continue;
        };
        let (content, after) = value[1..].split_once(quote)?;
        rest = after;
        if name == "tools:ignore" {
            let names: Box<[SmolStr]> = content
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(SmolStr::new)
                .collect();
            if !names.is_empty() {
                return Some(names);
            }
        }
    }
}
