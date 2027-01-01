// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The line-level EditorConfig parser: one file's text as its preamble's
//! `root` and its sections.

/// The longest section name, in characters, that is honored. The
/// specification guarantees this much; the bound also limits the cost of
/// matching its glob.
const MAX_SECTION_NAME: usize = 1024;
/// The longest key, in characters, that is honored.
const MAX_KEY: usize = 1024;
/// The longest value, in characters, that is honored.
const MAX_VALUE: usize = 4096;

/// One parsed `.editorconfig` file.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Document<'a> {
    /// Whether the preamble sets `root = true`.
    pub root: bool,
    pub sections: Vec<Section<'a>>,
}

/// A section header and the pairs below it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Section<'a> {
    /// The text between the header's first `[` and last `]`.
    pub name: &'a str,
    /// Each pair with its key lowercased, in file order.
    pub pairs: Vec<(String, &'a str)>,
}

/// Where the pairs of the current line belong.
#[derive(Copy, Clone)]
enum Position {
    Preamble,
    Section,
    /// Below a header whose name is over the limit: its pairs apply to no
    /// file, and must not fall into the section above.
    Ignored,
}

/// Parses `text`. A line that is not blank, a comment, a section header, or a
/// pair is skipped, as is a pair over the length limits.
pub(super) fn parse(text: &str) -> Document<'_> {
    let mut document = Document::default();
    let mut position = Position::Preamble;
    for line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            position = if longer_than(name, MAX_SECTION_NAME) {
                Position::Ignored
            } else {
                document.sections.push(Section {
                    name,
                    pairs: Vec::new(),
                });
                Position::Section
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if key.is_empty() || longer_than(key, MAX_KEY) || longer_than(value, MAX_VALUE) {
            continue;
        }
        let key = key.to_lowercase();
        match position {
            Position::Preamble if key == "root" => {
                document.root = value.eq_ignore_ascii_case("true");
            }
            Position::Section => {
                if let Some(section) = document.sections.last_mut() {
                    section.pairs.push((key, value));
                }
            }
            Position::Preamble | Position::Ignored => {}
        }
    }
    document
}

fn longer_than(text: &str, limit: usize) -> bool {
    text.chars().nth(limit).is_some()
}
