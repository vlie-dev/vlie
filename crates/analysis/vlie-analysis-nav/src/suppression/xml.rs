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
    let tags = Tags { text, at: 0 };
    for tag in tags {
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
}

impl<'a> Iterator for Tags<'a> {
    type Item = Tag<'a>;

    fn next(&mut self) -> Option<Tag<'a>> {
        loop {
            let rest = &self.text[self.at..];
            let start = self.at + rest.find('<')?;
            let markup = &self.text[start..];
            let skipped = [("<!--", "-->"), ("<![CDATA[", "]]>")]
                .into_iter()
                .find_map(|(open, close)| Some((open.len(), close, markup.strip_prefix(open)?)));
            if let Some((open, close, content)) = skipped {
                self.at = start + open + content.find(close)? + close.len();
                continue;
            }
            let (closing, name_start) = match markup.as_bytes().get(1) {
                Some(b'/') => (true, start + 2),
                _ => (false, start + 1),
            };
            let name_len = name_length(&self.text[name_start..]);
            if name_len == 0 {
                self.at = start + 1;
                continue;
            }
            let name_end = name_start + name_len;
            let end = name_end + tag_length(&self.text[name_end..])?;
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

#[cfg(test)]
mod tests {
    use vlie_diagnostics::DiagnosticKind;

    use super::super::{SuppressionSource, is_suppressed};
    use super::tools_ignore;

    #[test]
    fn xml_tools_ignore_parses_scopes_and_silences_mapped_id_only() {
        let xml = r#"<LinearLayout xmlns:tools="http://schemas.android.com/tools" tools:ignore="IdOne, UnknownNullness">
    <LinearLayout>
        <TextView android:id="@+id/inner" />
    </LinearLayout>
    <ImageView tools:ignore='K46001' />
</LinearLayout>
<View android:id="@+id/outside" />
"#;
        let supps = tools_ignore(xml);
        assert_eq!(supps.len(), 2);
        assert_eq!(supps[0].source, SuppressionSource::AndroidLint);
        assert_eq!(supps[0].names.as_ref(), &["IdOne", "UnknownNullness"]);
        assert_eq!(supps[1].source, SuppressionSource::AndroidLint);
        assert_eq!(supps[1].names.as_ref(), &["K46001"]);

        let inner_offset = xml.find("inner").unwrap() as u32;
        let outside_offset = xml.find("outside").unwrap() as u32;
        let inner_range = rowan::TextRange::new(inner_offset.into(), (inner_offset + 5).into());
        let outside_range =
            rowan::TextRange::new(outside_offset.into(), (outside_offset + 7).into());

        let mapped_inside =
            vlie_diagnostics::Diagnostic::new(DiagnosticKind::KPlatformTypeCoercion, inner_range);
        let mapped_outside =
            vlie_diagnostics::Diagnostic::new(DiagnosticKind::KPlatformTypeCoercion, outside_range);
        let unrelated_inside =
            vlie_diagnostics::Diagnostic::new(DiagnosticKind::KDivisionByZero, inner_range);

        assert!(is_suppressed(
            &supps,
            &mapped_inside,
            vlie_diagnostics::Severity::Warning
        ));
        assert!(!is_suppressed(
            &supps,
            &mapped_outside,
            vlie_diagnostics::Severity::Warning
        ));
        assert!(!is_suppressed(
            &supps,
            &unrelated_inside,
            vlie_diagnostics::Severity::Warning
        ));
    }

    #[test]
    fn xml_tools_ignore_handles_non_ascii_comments_and_cdata_without_panicking() {
        let xml = concat!(
            "<!-- café comment -->\n",
            "<a>café 🎉</a>\n",
            "<LinearLayout tools:ignore=\"UnknownNullness\">\n",
            "    <!-- résumé -->\n",
            "    <TextView text=\"café 🎉\"><![CDATA[naïve <LinearLayout> text]]></TextView>\n",
            "</LinearLayout>\n",
            "<View text=\"outside café\" />\n",
        );
        let supps = tools_ignore(xml);
        assert_eq!(supps.len(), 1);
        assert_eq!(supps[0].names.as_ref(), &["UnknownNullness"]);
        let inside = xml.find("TextView").unwrap() as u32;
        let outside = xml.find("outside").unwrap() as u32;
        assert!(supps[0].scope.contains(inside.into()));
        assert!(!supps[0].scope.contains(outside.into()));
    }

    /// Elements that nothing closes, nested to any depth, are read in one
    /// pass: each covers its own opening tag.
    #[test]
    fn unclosed_elements_cover_their_opening_tags_in_linear_time() {
        const OPEN: &str = "<a tools:ignore=\"X\">";
        const DEPTH: usize = 20_000;
        let xml = OPEN.repeat(DEPTH);
        let started = std::time::Instant::now();
        let found = tools_ignore(&xml);
        assert_eq!(found.len(), DEPTH);
        assert!(
            found
                .iter()
                .all(|s| usize::from(s.scope.len()) == OPEN.len())
        );
        // A scan to the end of the text for each element takes minutes.
        assert!(started.elapsed() < std::time::Duration::from_secs(30));
    }

    /// A nested element of the same name closes itself, not the outer one.
    #[test]
    fn a_closing_tag_ends_the_innermost_element_of_its_name() {
        let xml = r#"<a tools:ignore="X"><a tools:ignore="Y"><b></a><a/></a><a/>"#;
        let covered: Vec<&str> = tools_ignore(xml)
            .iter()
            .map(|s| &xml[usize::from(s.scope.start())..usize::from(s.scope.end())])
            .collect();
        assert_eq!(
            covered,
            [
                r#"<a tools:ignore="X"><a tools:ignore="Y"><b></a><a/></a>"#,
                r#"<a tools:ignore="Y"><b></a>"#,
            ]
        );
    }
}
