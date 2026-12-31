// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The checks that judge a server's LSP answer against a site's expected one
//! (ADR-0487). Each is loose about formatting so every correct server passes:
//! a location matches on its file and on containing the identifier's start, a
//! label matches on its leading identifier, a diagnostic on its line.
//!
//! Each takes the answer's `result` as JSON and returns `true` for `passed` and
//! `false` for `failed`; a subset check also returns the answer's count, which
//! the record holds beside the result.

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::Value;

use super::documents::{Fold, VarHint};
use super::positions::Location;
use super::schema::{Pos, Span};

/// A subset check's outcome: whether every expected item was found, and how
/// many items the answer held.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Subset {
    /// Every expected item is in the answer.
    pub(crate) passed: bool,
    /// The number of items the answer held.
    pub(crate) count: usize,
}

/// The path a `file:` URI names, percent-decoded.
pub(crate) fn uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let escaped = bytes
            .get(i + 1..i + 3)
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match (bytes[i], escaped) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

/// What identifies the file at `path`: its canonical path, or `path` as given
/// when it can't be canonicalized.
fn file_identity(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn position(value: &Value) -> Option<Pos> {
    let line = value.get("line")?.as_u64()?;
    let character = value.get("character")?.as_u64()?;
    Some(Pos(
        u32::try_from(line).ok()?,
        u32::try_from(character).ok()?,
    ))
}

fn range(value: &Value) -> Option<Span> {
    let start = position(value.get("start")?)?;
    let end = position(value.get("end")?)?;
    Some(Span(start.0, start.1, end.0, end.1))
}

/// Whether `range` holds `at`: from its start up to its exclusive end, or at
/// the start of an empty range, which some servers return for a point.
fn holds(range: Span, at: Pos) -> bool {
    range.start() == at || (range.start() <= at && at < range.end())
}

/// The locations in an answer: a `Location`, a `LocationLink`, an array of
/// either, or `null`.
fn locations(answer: &Value) -> Vec<(PathBuf, Span)> {
    let one = |v: &Value| -> Option<(PathBuf, Span)> {
        if let Some(uri) = v.get("targetUri").and_then(Value::as_str) {
            let span = v
                .get("targetSelectionRange")
                .or_else(|| v.get("targetRange"))
                .and_then(range)?;
            return Some((uri_path(uri)?, span));
        }
        let uri = v.get("uri")?.as_str()?;
        Some((uri_path(uri)?, range(v.get("range")?)?))
    };
    match answer {
        Value::Array(items) => items.iter().filter_map(one).collect(),
        Value::Object(_) => one(answer).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Whether every one of `expected` is matched by one of `found`: a range in
/// its file that holds its start. Each file's path is resolved once, and a
/// range that starts where expected is found without a scan of its file's.
fn all_found(found: &[(PathBuf, Span)], expected: &[Location]) -> bool {
    /// The ranges an answer names in one file.
    #[derive(Default)]
    struct Found {
        starts: FxHashSet<Pos>,
        ranges: Vec<Span>,
    }

    let mut identities: FxHashMap<&Path, PathBuf> = FxHashMap::default();
    for path in found
        .iter()
        .map(|(path, _)| path.as_path())
        .chain(expected.iter().map(|e| e.file.as_path()))
    {
        identities
            .entry(path)
            .or_insert_with(|| file_identity(path));
    }
    let mut by_file: FxHashMap<&Path, Found> = FxHashMap::default();
    for (path, range) in found {
        let file = by_file.entry(&identities[path.as_path()]).or_default();
        file.starts.insert(range.start());
        file.ranges.push(*range);
    }
    expected.iter().all(|e| {
        let at = e.range.start();
        by_file
            .get(identities[e.file.as_path()].as_path())
            .is_some_and(|file| {
                file.starts.contains(&at) || file.ranges.iter().any(|range| holds(*range, at))
            })
    })
}

/// A definition-style answer passes when one of its locations names the
/// expected file and its range holds the expected identifier's start.
pub(crate) fn location_matches(answer: &Value, expected: &Location) -> bool {
    all_found(&locations(answer), std::slice::from_ref(expected))
}

/// A references- or implementation-style answer passes when every expected
/// location is matched by one of its locations; the count is the answer's.
pub(crate) fn locations_contain(answer: &Value, expected: &[Location]) -> Subset {
    let found = locations(answer);
    Subset {
        passed: all_found(&found, expected),
        count: found.len(),
    }
}

/// The items of a completion answer: `CompletionItem[]`, a `CompletionList`,
/// or nothing for `null`.
fn completion_items(answer: &Value) -> &[Value] {
    match answer {
        Value::Array(items) => items,
        Value::Object(_) => answer
            .get("items")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
        _ => &[],
    }
}

/// A label without its decoration: the leading identifier after any `@`, so
/// `get(int index) : E`, `get` and `@param` give `get`, `get` and `param`.
fn bare(label: &str) -> &str {
    let label = label.trim_start().trim_start_matches('@');
    let end = label
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_' || *c == '$'))
        .map_or(label.len(), |(i, _)| i);
    &label[..end]
}

/// A completion answer passes when an item's `label` or `filterText`, without
/// its decoration, is the expected label.
pub(crate) fn completion_has(answer: &Value, label: &str) -> bool {
    completion_items(answer).iter().any(|item| {
        ["label", "filterText"]
            .iter()
            .filter_map(|key| item.get(key).and_then(Value::as_str))
            .any(|text| bare(text) == label)
    })
}

/// A completion answer at an empty prefix passes when an item is the expected
/// label, or when the list is marked incomplete and holds items: a server may
/// cut such a list short, as JDT LS does at 50 items, and the client then
/// asks again with the next keystroke, which E2 measures. Only E1, a member
/// the person goes on typing, takes this excuse; a scenario that asks once
/// expects its label (REQ-3992). An incomplete list with no item, or a
/// complete one without the label, fails.
pub(crate) fn completion_covers(answer: &Value, label: &str) -> bool {
    let incomplete = answer.get("isIncomplete").and_then(Value::as_bool) == Some(true);
    completion_has(answer, label) || (incomplete && completion_count(answer) > 0)
}

/// The number of items in a completion answer.
pub(crate) fn completion_count(answer: &Value) -> usize {
    completion_items(answer).len()
}

/// An answer whose correct form is empty passes only when it holds nothing:
/// `null`, `[]`, or a completion list with no items. An object without
/// `items`, such as a workspace edit, isn't a list and never passes.
pub(crate) fn is_empty(answer: &Value) -> bool {
    match answer {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(_) => answer
            .get("items")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        _ => false,
    }
}

/// The names in a symbol answer: hierarchical `DocumentSymbol[]` with its
/// children, flat `SymbolInformation[]` or `WorkspaceSymbol[]`, or
/// `TypeHierarchyItem[]`, each without decoration.
fn symbol_names(answer: &Value) -> Vec<&str> {
    fn walk<'a>(items: &'a [Value], out: &mut Vec<&'a str>) {
        for item in items {
            if let Some(name) = item.get("name").and_then(Value::as_str) {
                out.push(bare(name));
            }
            if let Some(children) = item.get("children").and_then(Value::as_array) {
                walk(children, out);
            }
        }
    }
    let mut out = Vec::new();
    if let Some(items) = answer.as_array() {
        walk(items, &mut out);
    }
    out
}

/// The expected names a symbol answer lacks, in order.
pub(crate) fn missing_symbols(answer: &Value, names: &[String]) -> Vec<String> {
    let found: FxHashSet<&str> = symbol_names(answer).into_iter().collect();
    names
        .iter()
        .filter(|n| !found.contains(bare(n)))
        .cloned()
        .collect()
}

/// A symbol answer passes when it holds every expected name.
pub(crate) fn symbols_contain(answer: &Value, names: &[String]) -> Subset {
    Subset {
        passed: missing_symbols(answer, names).is_empty(),
        count: symbol_names(answer).len(),
    }
}

/// A supertypes answer passes when it names each expected supertype by its
/// simple name, since `TypeHierarchyItem` carries no binary name.
pub(crate) fn supertypes_contain(answer: &Value, binary_names: &[String]) -> Subset {
    let simple: Vec<String> = binary_names
        .iter()
        .map(|b| b.rsplit(['.', '$']).next().unwrap_or(b).to_string())
        .collect();
    symbols_contain(answer, &simple)
}

/// The diagnostics in an answer: `Diagnostic[]`, a pull report with `items`,
/// or a `publishDiagnostics` notification's params with `diagnostics`.
fn diagnostics(answer: &Value) -> &[Value] {
    match answer {
        Value::Array(items) => items,
        Value::Object(_) => answer
            .get("items")
            .or_else(|| answer.get("diagnostics"))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
        _ => &[],
    }
}

/// A diagnostic answer passes when an error (severity 1) covers the expected
/// 0-based line, whatever its code and wording.
pub(crate) fn error_on_line(answer: &Value, line: u32) -> bool {
    diagnostics(answer).iter().any(|d| {
        let error = d.get("severity").and_then(Value::as_u64) == Some(1);
        error
            && d.get("range")
                .and_then(range)
                .is_some_and(|r| r.0 <= line && line <= r.2)
    })
}

/// The number of errors (severity 1) in a diagnostic answer.
pub(crate) fn error_count(answer: &Value) -> usize {
    diagnostics(answer)
        .iter()
        .filter(|d| d.get("severity").and_then(Value::as_u64) == Some(1))
        .count()
}

/// A signature-help answer passes when a signature's label names `name`.
pub(crate) fn signature_names(answer: &Value, name: &str) -> bool {
    answer
        .get("signatures")
        .and_then(Value::as_array)
        .is_some_and(|s| {
            s.iter()
                .filter_map(|s| s.get("label").and_then(Value::as_str))
                .any(|label| has_word(label, name))
        })
}

/// A signature-help answer passes when its active parameter, or the active
/// signature's own, is `index`.
pub(crate) fn active_parameter_is(answer: &Value, index: u32) -> bool {
    let active_signature = answer
        .get("activeSignature")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let own = answer
        .get("signatures")
        .and_then(Value::as_array)
        .and_then(|s| s.get(usize::try_from(active_signature).ok()?))
        .and_then(|s| s.get("activeParameter"))
        .and_then(Value::as_u64);
    let top = answer.get("activeParameter").and_then(Value::as_u64);
    own.or(top) == Some(u64::from(index))
}

/// The text of a hover answer's contents: `MarkupContent`, a `MarkedString`,
/// a string, or an array of them.
fn hover_text(answer: &Value) -> String {
    fn text(v: &Value) -> String {
        match v {
            Value::String(s) => s.clone(),
            Value::Array(items) => items.iter().map(text).collect::<Vec<_>>().join("\n"),
            Value::Object(_) => v
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            _ => String::new(),
        }
    }
    answer.get("contents").map(text).unwrap_or_default()
}

/// The names and punctuation of a type, or of text that holds one, without
/// spaces: each qualified name cut to its last segment, and the `...` javac
/// prints for a variable arity parameter as the `[]` it stands for, so
/// `java.util.List<java.lang.String>...` gives `List`, `<`, `String`, `>`,
/// `[` and `]`.
fn type_tokens(text: &str) -> Vec<String> {
    let text = text.replace("...", "[]");
    let mut out = Vec::new();
    let mut word = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' || c == '$' || c == '.' {
            word.push(c);
            continue;
        }
        if let Some(name) = word.rsplit('.').find(|segment| !segment.is_empty()) {
            out.push(name.to_string());
        }
        word.clear();
        if !c.is_whitespace() {
            out.push(c.to_string());
        }
    }
    out
}

/// A hover answer passes when its text holds the expected type, compared name
/// by name with qualified names cut to their last segment, so `int` isn't
/// found in `print`.
pub(crate) fn hover_contains(answer: &Value, type_text: &str) -> bool {
    let expected = type_tokens(type_text);
    !expected.is_empty()
        && type_tokens(&hover_text(answer))
            .windows(expected.len())
            .any(|found| found == expected)
}

/// A document-highlight answer passes when each expected range starts inside
/// one of its highlights. A highlight carries a range and no URI, because it
/// belongs to the requested document, so the ranges compared are that
/// document's.
pub(crate) fn highlights_cover(answer: &Value, expected: &[Span]) -> Subset {
    let found: Vec<Span> = answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| h.get("range").and_then(range))
        .collect();
    Subset {
        passed: expected
            .iter()
            .all(|e| found.iter().any(|f| holds(*f, e.start()))),
        count: found.len(),
    }
}

/// A `prepareRename` answer passes when its range, as a `Range`, a
/// `{range, placeholder}` or `{defaultBehavior}`, holds the identifier's start.
pub(crate) fn rename_range_matches(answer: &Value, identifier: Span) -> bool {
    if answer.get("defaultBehavior").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    range(answer.get("range").unwrap_or(answer)).is_some_and(|r| holds(r, identifier.start()))
}

/// An incoming-calls answer passes when every expected call is among its
/// `fromRanges`; the count is the calls it holds.
pub(crate) fn incoming_calls_contain(answer: &Value, expected: &[Location]) -> Subset {
    let mut found = Vec::new();
    for call in answer.as_array().into_iter().flatten() {
        let Some(path) = call
            .pointer("/from/uri")
            .and_then(Value::as_str)
            .and_then(uri_path)
        else {
            continue;
        };
        for span in call
            .get("fromRanges")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(range)
        {
            found.push((path.clone(), span));
        }
    }
    Subset {
        passed: all_found(&found, expected),
        count: found.len(),
    }
}

/// The items of a list answer, none for `null`.
fn items(answer: &Value) -> &[Value] {
    answer.as_array().map_or(&[], Vec::as_slice)
}

/// The byte offset of the UTF-16 position `at` in `text`, or `None` past its
/// line's end.
fn byte_offset(text: &str, at: Pos) -> Option<usize> {
    let mut start = 0;
    for _ in 0..at.line() {
        start += text[start..].find('\n')? + 1;
    }
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let mut units = 0;
    for (i, c) in text[start..end].char_indices() {
        if units == at.character() {
            return Some(start + i);
        }
        units += c.len_utf16() as u32;
    }
    (units == at.character()).then_some(end)
}

/// The text `span` covers in `text`.
fn span_text(text: &str, span: Span) -> Option<&str> {
    let (from, to) = (
        byte_offset(text, span.start())?,
        byte_offset(text, span.end())?,
    );
    text.get(from..to)
}

/// Whether `text` holds `word` with no identifier character on either side.
fn has_word(text: &str, word: &str) -> bool {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$');
    text.match_indices(word).any(|(i, _)| {
        !part(text[..i].chars().next_back()) && !part(text[i + word.len()..].chars().next())
    })
}

/// A folding-range answer passes when each expected fold has a range whose
/// `startLine` is one of the fold's lines; the count is the ranges it holds.
pub(crate) fn folds_start(answer: &Value, folds: &[Fold]) -> Subset {
    let starts: Vec<u64> = items(answer)
        .iter()
        .filter_map(|r| r.get("startLine")?.as_u64())
        .collect();
    Subset {
        passed: folds.iter().all(|f| {
            starts
                .iter()
                .any(|s| (u64::from(f.first)..=u64::from(f.last)).contains(s))
        }),
        count: starts.len(),
    }
}

/// A document-link answer passes when it holds exactly as many links as
/// `urls` and each URL is a link's `target`, or, for a link that leaves its
/// target to `documentLink/resolve`, the text its range covers in `text`; a
/// trailing `/` is ignored on both sides. The count is the links it holds.
pub(crate) fn links_match(answer: &Value, text: &str, urls: &[String]) -> Subset {
    let links = items(answer);
    let found: Vec<&str> = links
        .iter()
        .filter_map(|l| {
            l.get("target")
                .and_then(Value::as_str)
                .or_else(|| span_text(text, range(l.get("range")?)?))
        })
        .map(|u| u.trim_end_matches('/'))
        .collect();
    Subset {
        passed: links.len() == urls.len()
            && urls
                .iter()
                .all(|u| found.contains(&u.trim_end_matches('/'))),
        count: links.len(),
    }
}

/// An inlay hint's label: a string, or its parts' values joined.
fn hint_label(hint: &Value) -> String {
    match hint.get("label") {
        Some(Value::String(label)) => label.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("value").and_then(Value::as_str))
            .collect(),
        _ => String::new(),
    }
}

/// An inlay-hint answer passes when each expected `var` declaration has a
/// hint on its name's line whose label names its type's simple name; the
/// count is the hints it holds.
pub(crate) fn hints_cover(answer: &Value, expected: &[VarHint]) -> Subset {
    let hints = items(answer);
    Subset {
        passed: expected.iter().all(|e| {
            hints.iter().any(|h| {
                h.get("position")
                    .and_then(position)
                    .is_some_and(|p| p.line() == e.line)
                    && has_word(&hint_label(h), &e.type_name)
            })
        }),
        count: hints.len(),
    }
}

/// The number of items in a list answer, none for `null`.
pub(crate) fn list_count(answer: &Value) -> usize {
    items(answer).len()
}

/// An inline-value answer passes when each expected name is covered by one
/// of its entries: an `InlineValueText` whose text holds the name as a word,
/// an `InlineValueVariableLookup` or `InlineValueEvaluatableExpression` whose
/// `variableName` or `expression` is the name, or, when it states neither,
/// whose range covers the name in `text`. `null` passes only when no name is
/// expected. The count is the entries it holds.
pub(crate) fn inline_values_cover(answer: &Value, text: &str, names: &[String]) -> Subset {
    let entries = items(answer);
    let covers = |entry: &Value, name: &str| {
        if let Some(shown) = entry.get("text").and_then(Value::as_str) {
            return has_word(shown, name);
        }
        match entry
            .get("variableName")
            .or_else(|| entry.get("expression"))
            .and_then(Value::as_str)
        {
            Some(named) => named == name,
            None => {
                entry
                    .get("range")
                    .and_then(range)
                    .and_then(|r| span_text(text, r))
                    == Some(name)
            }
        }
    };
    Subset {
        passed: names.iter().all(|n| entries.iter().any(|e| covers(e, n))),
        count: entries.len(),
    }
}

#[cfg(test)]
mod tests;
