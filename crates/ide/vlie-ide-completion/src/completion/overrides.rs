// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Override stubs in a class body (REQ-8774): after `override` in Kotlin,
//! and where a member starts in Java, each inherited member the class can
//! override and doesn't yet.

mod candidates;
mod position;

use rowan::TextRange;
use vlie_formatter::{FormatOptions, IndentStyle};
use vlie_salsa::{Db, SourceFile};

use super::{CompletionItem, Site};
use crate::member_stub::{MemberStub, snippet_escape};

pub(super) use position::{OverridePosition, override_position};

/// The override stubs the cursor at `position` accepts.
pub(super) fn items<'db>(
    site: &Site<'db>,
    position: &OverridePosition,
    replace: TextRange,
) -> Vec<CompletionItem> {
    candidates::items(site, position, replace)
}

/// The text an override stub inserts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverrideInsertion {
    /// The declaration, its continuation lines indented relative to its
    /// first line, as a client that adjusts indentation reads them.
    pub text: String,
    /// The same declaration as a snippet that selects the body's statement.
    pub snippet: String,
}

fn unit(options: &FormatOptions) -> String {
    match options.indent_style {
        IndentStyle::Tabs => "\t".to_owned(),
        IndentStyle::Spaces => " ".repeat(usize::from(options.indent_width)),
    }
}

/// `text` as a snippet that selects `statement`, which the formatter may
/// have wrapped: only its characters other than white space have to match.
/// A statement that isn't found leaves the cursor at the end.
fn select(text: &str, statement: &str) -> String {
    let solid = |s: &str| -> (String, Vec<usize>) {
        s.char_indices()
            .filter(|(_, c)| !c.is_whitespace())
            .map(|(at, c)| (c, at))
            .fold((String::new(), Vec::new()), |(mut out, mut at), (c, i)| {
                out.push(c);
                at.extend(std::iter::repeat_n(i, c.len_utf8()));
                (out, at)
            })
    };
    let (haystack, places) = solid(text);
    let (needle, _) = solid(statement);
    let found = haystack
        .rfind(&needle)
        .filter(|_| !needle.is_empty())
        .and_then(|start| {
            let from = *places.get(start)?;
            let last = *places.get(start + needle.len() - 1)?;
            let to = last + text.get(last..)?.chars().next()?.len_utf8();
            Some((text.get(..from)?, text.get(from..to)?, text.get(to..)?))
        });
    match found {
        Some((before, selected, after)) => format!(
            "{}${{0:{}}}{}",
            snippet_escape(before),
            snippet_escape(selected),
            snippet_escape(after)
        ),
        None => format!("{}$0", snippet_escape(text)),
    }
}

/// The insertion of `stub` under `options`, before the formatter.
pub(super) fn plain(stub: &MemberStub, options: &FormatOptions) -> OverrideInsertion {
    let unit = unit(options);
    OverrideInsertion {
        text: stub.text(&unit),
        snippet: stub.snippet(&unit),
    }
}

/// What accepting the override item `item`, which replaces `replace` in
/// `file`, inserts: its stub laid out by `options` and normalized as a
/// generated edit. `None` for an item that is no override stub.
pub fn override_insertion(
    db: &dyn Db,
    file: SourceFile,
    replace: TextRange,
    item: &CompletionItem,
    options: &FormatOptions,
) -> Option<OverrideInsertion> {
    let stub = item.stub.as_deref()?;
    let mut insertion = plain(stub, options);
    let start = item
        .remove
        .map_or(replace.start(), |removed| removed.start());
    let source = file.content(db);
    let before = source.get(..usize::from(start))?;
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    let line = &before[line_start..];
    let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    // The formatter reads the declaration where it goes: the whole line when
    // the stub starts it.
    let (from, lead) = if indent.len() == line.len() {
        (line_start, indent)
    } else {
        (usize::from(start), "")
    };
    let placed = insertion.text.replace('\n', &format!("\n{indent}"));
    let range = TextRange::new(u32::try_from(from).ok()?.into(), replace.end());
    let (_, formatted) = crate::formatting::normalize_generated_edit(
        source,
        range,
        format!("{lead}{placed}"),
        file.language(db),
        options,
    );
    let relative = formatted
        .trim_start_matches([' ', '\t'])
        .trim_end()
        .replace(&format!("\n{indent}"), "\n");
    // The formatter can't read a tab stop, so the snippet is the formatted
    // text with the body's statement selected.
    insertion.snippet = select(&relative, stub.selected_line());
    insertion.text = relative;
    Some(insertion)
}

#[cfg(test)]
mod tests;
