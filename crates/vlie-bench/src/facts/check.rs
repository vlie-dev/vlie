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

/// Whether two paths name one file: equal once canonical, or equal as given
/// when either can't be canonicalized.
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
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
    range.start() <= at && (at < range.end() || range.start() == range.end())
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

fn matches(found: &(PathBuf, Span), expected: &Location) -> bool {
    holds(found.1, expected.range.start()) && same_file(&found.0, &expected.file)
}

/// A definition-style answer passes when one of its locations names the
/// expected file and its range holds the expected identifier's start.
pub(crate) fn location_matches(answer: &Value, expected: &Location) -> bool {
    locations(answer)
        .iter()
        .any(|found| matches(found, expected))
}

/// A references- or implementation-style answer passes when every expected
/// location is matched by one of its locations; the count is the answer's.
pub(crate) fn locations_contain(answer: &Value, expected: &[Location]) -> Subset {
    let found = locations(answer);
    Subset {
        passed: expected.iter().all(|e| found.iter().any(|f| matches(f, e))),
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
/// `null`, `[]`, or a list or report with no items.
pub(crate) fn is_empty(answer: &Value) -> bool {
    match answer {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(_) => ["items", "changes", "documentChanges", "signatures"]
            .iter()
            .all(|key| {
                answer
                    .get(key)
                    .is_none_or(|v| v.as_array().is_none_or(Vec::is_empty))
            }),
        _ => false,
    }
}

/// The names in a symbol answer: hierarchical `DocumentSymbol[]` with its
/// children, flat `SymbolInformation[]` or `WorkspaceSymbol[]`, or
/// `TypeHierarchyItem[]`, each without decoration.
fn symbol_names(answer: &Value) -> Vec<String> {
    fn walk(items: &[Value], out: &mut Vec<String>) {
        for item in items {
            if let Some(name) = item.get("name").and_then(Value::as_str) {
                out.push(bare(name).to_string());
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
    let found = symbol_names(answer);
    names
        .iter()
        .filter(|n| !found.iter().any(|f| f == bare(n)))
        .cloned()
        .collect()
}

/// A symbol answer passes when it holds every expected name.
pub(crate) fn symbols_contain(answer: &Value, names: &[String]) -> Subset {
    let found = symbol_names(answer);
    Subset {
        passed: names.iter().all(|n| found.iter().any(|f| f == bare(n))),
        count: found.len(),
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

/// A signature-help answer passes when a signature's label contains `name`.
pub(crate) fn signature_names(answer: &Value, name: &str) -> bool {
    answer
        .get("signatures")
        .and_then(Value::as_array)
        .is_some_and(|s| {
            s.iter()
                .filter_map(|s| s.get("label").and_then(Value::as_str))
                .any(|label| label.contains(name))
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

/// A type as javac prints it with each qualified name cut to its last
/// segment, so `java.util.List<java.lang.String>` gives `List<String>`.
fn simple_type(text: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' || c == '$' || c == '.' {
            word.push(c);
        } else {
            out.push_str(word.rsplit('.').next().unwrap_or(&word));
            word.clear();
            out.push(c);
        }
    }
    out.pop();
    out.replace(' ', "")
}

/// A hover answer passes when its text, without spaces and with qualified
/// names cut to their last segment, contains the expected type so cut.
pub(crate) fn hover_contains(answer: &Value, type_text: &str) -> bool {
    simple_type(&hover_text(answer)).contains(&simple_type(type_text))
}

/// A `prepareRename` answer passes when its range, as a `Range`, a
/// `{range, placeholder}` or `{defaultBehavior}`, holds the identifier's start.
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
        passed: expected.iter().all(|e| found.iter().any(|f| matches(f, e))),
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
/// hint on its name's line whose label holds its type's simple name; the
/// count is the hints it holds.
pub(crate) fn hints_cover(answer: &Value, expected: &[VarHint]) -> Subset {
    let hints = items(answer);
    Subset {
        passed: expected.iter().all(|e| {
            hints.iter().any(|h| {
                h.get("position")
                    .and_then(position)
                    .is_some_and(|p| p.line() == e.line)
                    && hint_label(h).contains(&e.type_name)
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
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_fold_passes_on_a_range_starting_on_any_of_its_lines() {
        let folds = [Fold { first: 3, last: 4 }, Fold { first: 9, last: 9 }];
        let answer = json!([{"startLine": 4, "endLine": 7}, {"startLine": 9, "endLine": 12},
            {"startLine": 0, "endLine": 2, "kind": "imports"}]);
        assert_eq!(
            folds_start(&answer, &folds),
            Subset {
                passed: true,
                count: 3
            }
        );
        let late = json!([{"startLine": 5, "endLine": 7}, {"startLine": 9, "endLine": 12}]);
        assert!(!folds_start(&late, &folds).passed);
        assert!(!folds_start(&Value::Null, &folds).passed);
        assert!(folds_start(&Value::Null, &[]).passed);
    }

    #[test]
    fn links_pass_on_the_exact_count_and_every_url() {
        let text = "// see https://a.example/x\n/* and http://b.example/ */\n";
        let urls = vec![
            "https://a.example/x".to_string(),
            "http://b.example/".to_string(),
        ];
        let targets = json!([{"range": lsp_range(0, 7, 0, 26), "target": "https://a.example/x"},
            {"range": lsp_range(1, 7, 1, 24), "target": "http://b.example"}]);
        assert!(links_match(&targets, text, &urls).passed);
        let unresolved =
            json!([{"range": lsp_range(0, 7, 0, 26)}, {"range": lsp_range(1, 7, 1, 24)}]);
        assert!(links_match(&unresolved, text, &urls).passed);
        let extra = json!([{"range": lsp_range(0, 7, 0, 26)}, {"range": lsp_range(1, 7, 1, 24)},
            {"range": lsp_range(0, 0, 0, 2), "target": "https://c.example"}]);
        assert_eq!(
            links_match(&extra, text, &urls),
            Subset {
                passed: false,
                count: 3
            }
        );
        assert!(!links_match(&json!([targets[0]]), text, &urls).passed);
        assert!(links_match(&Value::Null, text, &[]).passed);
    }

    #[test]
    fn a_var_hint_passes_on_its_line_with_the_type_in_its_label() {
        let expected = [VarHint {
            line: 9,
            type_name: "ArrayList".into(),
        }];
        let string =
            json!([{"position": {"line": 9, "character": 18}, "label": ": ArrayList<Shape>"}]);
        let parts = json!([{"position": {"line": 9, "character": 18},
            "label": [{"value": ": "}, {"value": "ArrayList", "location": {}}, {"value": "<Shape>"}]}]);
        assert!(hints_cover(&string, &expected).passed);
        assert!(hints_cover(&parts, &expected).passed);
        let other_line = json!([{"position": {"line": 10, "character": 0}, "label": "ArrayList"}]);
        let parameter = json!([{"position": {"line": 9, "character": 40}, "label": "capacity:"}]);
        assert!(!hints_cover(&other_line, &expected).passed);
        assert!(!hints_cover(&parameter, &expected).passed);
        assert_eq!(list_count(&parameter), 1);
        assert_eq!(list_count(&Value::Null), 0);
    }

    #[test]
    fn inline_values_pass_when_every_name_is_covered() {
        let text = "    int count = size;\n    use(count, total);\n";
        let names = vec!["count".to_string(), "total".to_string()];
        let answer = json!([
            {"range": lsp_range(1, 8, 1, 13)},
            {"range": lsp_range(1, 15, 1, 20), "variableName": "total", "caseSensitiveLookup": true},
        ]);
        assert_eq!(
            inline_values_cover(&answer, text, &names),
            Subset {
                passed: true,
                count: 2
            }
        );
        let shown = json!([{"range": lsp_range(1, 0, 1, 22), "text": "count = 3, total = 9"}]);
        assert!(inline_values_cover(&shown, text, &names).passed);
        let partial = json!([{"range": lsp_range(1, 0, 1, 22), "text": "counter = 3, total = 9"}]);
        assert!(!inline_values_cover(&partial, text, &names).passed);
        let expression = json!([{"range": lsp_range(0, 16, 0, 20), "expression": "size"}]);
        assert!(!inline_values_cover(&expression, text, &names).passed);
        assert!(!inline_values_cover(&Value::Null, text, &names).passed);
        assert!(inline_values_cover(&Value::Null, text, &[]).passed);
    }

    fn at(file: &str, range: Span) -> Location {
        Location {
            file: PathBuf::from(file),
            range,
        }
    }

    fn lsp_range(l: u32, c: u32, el: u32, ec: u32) -> Value {
        json!({"start": {"line": l, "character": c}, "end": {"line": el, "character": ec}})
    }

    #[test]
    fn a_file_uri_decodes_to_its_path() {
        assert_eq!(
            uri_path("file:///tmp/a%20b/C.java"),
            Some(PathBuf::from("/tmp/a b/C.java"))
        );
        assert_eq!(uri_path("jdt://contents/x"), None);
    }

    #[test]
    fn a_location_matches_on_its_file_and_the_identifier_start() {
        let expected = at("/p/A.java", Span(3, 10, 3, 14));
        let hit = json!({"uri": "file:///p/A.java", "range": lsp_range(3, 4, 5, 1)});
        let point = json!([{"uri": "file:///p/A.java", "range": lsp_range(3, 10, 3, 10)}]);
        let link = json!([{"targetUri": "file:///p/A.java", "targetRange": lsp_range(0, 0, 9, 0),
            "targetSelectionRange": lsp_range(3, 10, 3, 14)}]);
        assert!(location_matches(&hit, &expected));
        assert!(location_matches(&point, &expected));
        assert!(location_matches(&link, &expected));
        let other_file = json!({"uri": "file:///p/B.java", "range": lsp_range(3, 10, 3, 14)});
        let ends_before = json!({"uri": "file:///p/A.java", "range": lsp_range(3, 0, 3, 10)});
        assert!(!location_matches(&other_file, &expected));
        assert!(!location_matches(&ends_before, &expected));
        assert!(!location_matches(&Value::Null, &expected));
        assert!(!location_matches(&json!([]), &expected));
    }

    #[test]
    fn a_location_matches_through_a_symbolic_link() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("A.java"), "class A {}").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        let expected = Location {
            file: link.join("A.java"),
            range: Span(0, 6, 0, 7),
        };
        let uri = format!("file://{}", dir.path().join("A.java").display());
        let answer = json!({"uri": uri, "range": lsp_range(0, 6, 0, 7)});
        assert!(location_matches(&answer, &expected));
    }

    #[test]
    fn references_pass_as_a_subset_and_record_the_count() {
        let expected = [
            at("/p/A.java", Span(1, 4, 1, 5)),
            at("/p/B.java", Span(7, 2, 7, 3)),
        ];
        let all = json!([
            {"uri": "file:///p/A.java", "range": lsp_range(1, 4, 1, 5)},
            {"uri": "file:///p/B.java", "range": lsp_range(7, 2, 7, 3)},
            {"uri": "file:///p/C.java", "range": lsp_range(0, 0, 0, 1)},
        ]);
        let missing = json!([{"uri": "file:///p/A.java", "range": lsp_range(1, 4, 1, 5)}]);
        assert_eq!(
            locations_contain(&all, &expected),
            Subset {
                passed: true,
                count: 3
            }
        );
        assert_eq!(
            locations_contain(&missing, &expected),
            Subset {
                passed: false,
                count: 1
            }
        );
    }

    #[test]
    fn a_cut_short_list_passes_without_the_label_and_a_complete_one_does_not() {
        let cut = json!({"isIncomplete": true, "items": [{"label": "add"}]});
        let complete = json!({"isIncomplete": false, "items": [{"label": "add"}]});
        let empty = json!({"isIncomplete": true, "items": []});
        assert!(completion_covers(&cut, "isNotNull"));
        assert!(completion_covers(&cut, "add"));
        assert!(!completion_covers(&complete, "isNotNull"));
        assert!(!completion_covers(&empty, "isNotNull"));
        assert!(!completion_covers(&json!([{"label": "add"}]), "isNotNull"));
    }

    #[test]
    fn a_completion_passes_on_the_label_without_its_decoration() {
        let array = json!([{"label": "length() : int"}, {"label": "charAt(int index)"}]);
        let list = json!({"isIncomplete": true, "items": [{"label": "x", "filterText": "length"}]});
        assert!(completion_has(&array, "length"));
        assert!(completion_has(&array, "charAt"));
        assert!(completion_has(&list, "length"));
        assert_eq!(completion_count(&array), 2);
        let keywords = json!([{"label": "if"}, {"label": "lengthy"}]);
        assert!(!completion_has(&keywords, "length"));
        assert!(!completion_has(&json!([]), "length"));
        assert!(!completion_has(
            &json!({"isIncomplete": false, "items": []}),
            "length"
        ));
        assert!(!completion_has(&Value::Null, "length"));
        assert!(completion_has(&json!([{"label": "@param"}]), "param"));
    }

    #[test]
    fn an_empty_answer_passes_only_when_it_holds_nothing() {
        assert!(is_empty(&Value::Null));
        assert!(is_empty(&json!([])));
        assert!(is_empty(&json!({"isIncomplete": false, "items": []})));
        assert!(!is_empty(&json!([{"label": "if"}])));
        assert!(!is_empty(&json!({"items": [{"label": "if"}]})));
    }

    #[test]
    fn a_symbol_list_passes_when_it_holds_every_name() {
        let hierarchical = json!([{"name": "App", "kind": 5, "children": [
            {"name": "main(String[])", "kind": 6}, {"name": "count", "kind": 8}]}]);
        let flat = json!([{"name": "App", "kind": 5, "location": {}},
            {"name": "main", "kind": 6, "location": {}}]);
        let names = vec!["App".to_string(), "main".to_string()];
        assert_eq!(
            symbols_contain(&hierarchical, &names),
            Subset {
                passed: true,
                count: 3
            }
        );
        assert!(symbols_contain(&flat, &names).passed);
        let short = json!([{"name": "App", "kind": 5}]);
        assert!(!symbols_contain(&short, &names).passed);
        let supers = json!([{"name": "Shape", "kind": 11}]);
        assert!(supertypes_contain(&supers, &["shapes.Shape".to_string()]).passed);
        assert!(!supertypes_contain(&supers, &["a.Outer$Inner".to_string()]).passed);
    }

    #[test]
    fn a_diagnostic_passes_when_an_error_covers_the_line() {
        let push = json!({"uri": "file:///p/A.java", "diagnostics": [
            {"range": lsp_range(4, 0, 6, 2), "severity": 1, "message": "x"}]});
        let pull = json!({"kind": "full", "items": [
            {"range": lsp_range(5, 3, 5, 9), "severity": 2, "message": "w"}]});
        assert!(error_on_line(&push, 5));
        assert!(!error_on_line(&push, 7));
        assert!(!error_on_line(&pull, 5));
        assert_eq!(error_count(&push), 1);
        assert_eq!(error_count(&pull), 0);
    }

    #[test]
    fn signature_help_passes_on_its_name_and_active_parameter() {
        let help = json!({"signatures": [{"label": "add(E e)"}, {"label": "add(int index, E e)",
            "activeParameter": 1}], "activeSignature": 1});
        assert!(signature_names(&help, "add"));
        assert!(!signature_names(&help, "remove"));
        assert!(active_parameter_is(&help, 1));
        assert!(!active_parameter_is(&help, 0));
        let top = json!({"signatures": [{"label": "f(a, b)"}], "activeParameter": 0});
        assert!(active_parameter_is(&top, 0));
        assert!(!signature_names(&Value::Null, "f"));
    }

    #[test]
    fn a_hover_passes_when_it_names_the_type() {
        let markup = json!({"contents": {"kind": "markdown",
            "value": "```java\njava.util.List<java.lang.String> names\n```"}});
        let marked =
            json!({"contents": ["List<String> names", {"language": "java", "value": "x"}]});
        assert!(hover_contains(&markup, "java.util.List<java.lang.String>"));
        assert!(hover_contains(&marked, "java.util.List<java.lang.String>"));
        assert!(!hover_contains(&marked, "java.util.Set<java.lang.String>"));
        assert!(!hover_contains(&Value::Null, "int"));
    }

    #[test]
    fn prepare_rename_passes_when_its_range_holds_the_identifier() {
        let identifier = Span(2, 8, 2, 13);
        assert!(rename_range_matches(&lsp_range(2, 8, 2, 13), identifier));
        let placeholder = json!({"range": lsp_range(2, 8, 2, 13), "placeholder": "count"});
        assert!(rename_range_matches(&placeholder, identifier));
        assert!(rename_range_matches(
            &json!({"defaultBehavior": true}),
            identifier
        ));
        assert!(!rename_range_matches(&lsp_range(3, 0, 3, 5), identifier));
        assert!(!rename_range_matches(&Value::Null, identifier));
    }

    #[test]
    fn incoming_calls_pass_when_every_call_is_listed() {
        let expected = [at("/p/A.java", Span(9, 12, 9, 16))];
        let answer = json!([{"from": {"name": "main", "uri": "file:///p/A.java"},
            "fromRanges": [lsp_range(9, 12, 9, 16), lsp_range(11, 1, 11, 5)]}]);
        assert_eq!(
            incoming_calls_contain(&answer, &expected),
            Subset {
                passed: true,
                count: 2
            }
        );
        assert!(!incoming_calls_contain(&json!([]), &expected).passed);
    }

    #[test]
    fn a_qualified_type_prints_by_its_simple_names() {
        assert_eq!(
            simple_type("java.util.Map<java.lang.String, a.B$C>"),
            "Map<String,B$C>"
        );
        assert_eq!(bare("get(int index) : E"), "get");
    }
}
