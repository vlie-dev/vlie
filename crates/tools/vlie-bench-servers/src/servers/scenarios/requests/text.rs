// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure helpers the request scenarios judge answers with: LSP text edits
//! applied to a document's text, a workspace edit applied file by file, a
//! semantic-token delta applied to the previous data, and the names a query
//! or a location is matched by.

use std::path::{Path, PathBuf};

use serde_json::Value;

use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::schema::Pos;

/// The byte offset of `at` in `text`, its column counted in UTF-16 units as
/// LSP counts it; a column past the line's end clamps to the line's end, and
/// a line past the text's end has none.
pub(super) fn offset(text: &str, at: Pos) -> Option<usize> {
    let mut start = 0;
    for _ in 0..at.line() {
        start += text[start..].find('\n')? + 1;
    }
    let line = &text[start..];
    let line = &line[..line.find('\n').unwrap_or(line.len())];
    let line = line.strip_suffix('\r').unwrap_or(line);
    let mut units = 0;
    for (i, c) in line.char_indices() {
        if units >= at.character() {
            return Some(start + i);
        }
        units += c.len_utf16() as u32;
    }
    Some(start + line.len())
}

/// The position LSP gives the byte offset `at` of `text`.
pub(super) fn position(text: &str, at: usize) -> Pos {
    let before = &text[..at.min(text.len())];
    let line = before.matches('\n').count() as u32;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let column: usize = before[start..].chars().map(char::len_utf16).sum();
    Pos(line, column as u32)
}

/// The JSON form of a position.
pub(super) fn lsp_position(at: Pos) -> Value {
    serde_json::json!({"line": at.line(), "character": at.character()})
}

/// The JSON form of the range from `start` to `end`.
pub(super) fn lsp_range(start: Pos, end: Pos) -> Value {
    serde_json::json!({"start": lsp_position(start), "end": lsp_position(end)})
}

fn read_position(value: &Value) -> Option<Pos> {
    let line = u32::try_from(value.get("line")?.as_u64()?).ok()?;
    let character = u32::try_from(value.get("character")?.as_u64()?).ok()?;
    Some(Pos(line, character))
}

/// The start and end of an LSP range.
pub(super) fn read_range(value: &Value) -> Option<(Pos, Pos)> {
    Some((
        read_position(value.get("start")?)?,
        read_position(value.get("end")?)?,
    ))
}

/// `text` with the LSP `TextEdit`s in `edits` applied, as the protocol
/// applies them: every range refers to the original text, and edits at one
/// position apply in their array order. `None` when an edit names a range
/// outside the text or two edits overlap.
pub(in crate::servers::scenarios) fn apply_edits(
    text: &str,
    edits: &[Value],
) -> Option<String> {
    let mut spans = Vec::with_capacity(edits.len());
    for edit in edits {
        let (start, end) = read_range(edit.get("range")?)?;
        let start = offset(text, start)?;
        let end = offset(text, end)?;
        if end < start {
            return None;
        }
        // A snippet edit, which the client's `snippetEditSupport` allows,
        // carries its text as a snippet in place of `newText`.
        let new_text = edit
            .get("newText")
            .or_else(|| edit.pointer("/snippet/value"))?
            .as_str()?;
        spans.push((start, end, new_text));
    }
    // A stable sort keeps the array order of edits at one position.
    spans.sort_by_key(|s| (s.0, s.1));
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, new_text) in spans {
        if start < at {
            return None;
        }
        out.push_str(&text[at..start]);
        out.push_str(new_text);
        at = end;
    }
    out.push_str(&text[at..]);
    Some(out)
}

/// The text edits of a `WorkspaceEdit`, by the file each names, from
/// `changes` and from the text-document edits of `documentChanges`.
pub(super) fn workspace_edits(edit: &Value) -> Vec<(PathBuf, Vec<Value>)> {
    let mut out: Vec<(PathBuf, Vec<Value>)> = Vec::new();
    let mut push = |uri: &str, list: &Value| {
        let Some(path) = check::uri_path(uri) else {
            return;
        };
        let list = list.as_array().cloned().unwrap_or_default();
        match out.iter_mut().find(|(p, _)| *p == path) {
            Some((_, edits)) => edits.extend(list),
            None => out.push((path, list)),
        }
    };
    if let Some(changes) = edit.get("changes").and_then(Value::as_object) {
        for (uri, list) in changes {
            push(uri, list);
        }
    }
    for change in edit
        .get("documentChanges")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let uri = change.pointer("/textDocument/uri").and_then(Value::as_str);
        if let (Some(uri), Some(list)) = (uri, change.get("edits")) {
            push(uri, list);
        }
    }
    out
}

/// Every file a `WorkspaceEdit` touches with its new text, reading each
/// file's current text through `read`. `None` when a file can't be read or
/// its edits don't apply.
pub(super) fn apply_workspace_edit(
    edit: &Value,
    read: impl Fn(&Path) -> Option<String>,
) -> Option<Vec<(PathBuf, String)>> {
    workspace_edits(edit)
        .into_iter()
        .map(|(path, edits)| {
            let text = read(&path)?;
            Some((path, apply_edits(&text, &edits)?))
        })
        .collect()
}

/// The text edits a `WorkspaceEdit` makes to `file`, in order.
pub(super) fn edits_for(edit: &Value, file: &Path) -> Vec<Value> {
    let file = canonical(file);
    workspace_edits(edit)
        .into_iter()
        .filter(|(path, _)| canonical(path) == file)
        .flat_map(|(_, edits)| edits)
        .collect()
}

/// The one spelling of `path` its other spellings are compared by, or `path`
/// itself when there is no such file.
pub(super) fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The semantic-token data `previous` with a `SemanticTokensDelta`'s
/// `edits` applied, each deleting `deleteCount` integers at `start` and
/// inserting its `data`. `None` when an edit reaches past the data or two
/// edits overlap.
pub(super) fn apply_token_delta(previous: &[u64], edits: &[Value]) -> Option<Vec<u64>> {
    let mut spans = Vec::with_capacity(edits.len());
    for edit in edits {
        let start = usize::try_from(edit.get("start")?.as_u64()?).ok()?;
        let delete = usize::try_from(edit.get("deleteCount")?.as_u64()?).ok()?;
        let data: Vec<u64> = match edit.get("data") {
            None | Some(Value::Null) => Vec::new(),
            Some(data) => data
                .as_array()?
                .iter()
                .map(Value::as_u64)
                .collect::<Option<_>>()?,
        };
        if start + delete > previous.len() {
            return None;
        }
        spans.push((start, delete, data));
    }
    spans.sort_by_key(|s| s.0);
    let mut out = Vec::with_capacity(previous.len());
    let mut at = 0;
    for (start, delete, data) in spans {
        if start < at {
            return None;
        }
        out.extend_from_slice(&previous[at..start]);
        out.extend(data);
        at = start + delete;
    }
    out.extend_from_slice(&previous[at..]);
    Some(out)
}

/// The integers of a semantic-tokens answer's `data`.
pub(super) fn token_data(answer: &Value) -> Option<Vec<u64>> {
    answer
        .get("data")?
        .as_array()?
        .iter()
        .map(Value::as_u64)
        .collect()
}

/// One semantic token at its absolute place: line, start column, length,
/// type and modifiers.
pub(super) type Token = (u64, u64, u64, u64, u64);

/// The tokens relative-encoded `data` holds, at their absolute places, or
/// `None` when its length isn't a multiple of five.
pub(super) fn decode_tokens(data: &[u64]) -> Option<Vec<Token>> {
    if !data.len().is_multiple_of(5) {
        return None;
    }
    let (mut line, mut start) = (0, 0);
    Some(
        data.chunks(5)
            .map(|t| {
                if t[0] > 0 {
                    start = 0;
                }
                line += t[0];
                start += t[1];
                (line, start, t[2], t[3], t[4])
            })
            .collect(),
    )
}

/// A type name's capital letters, as an editor's abbreviation query types
/// them, so `ObjectMapper` gives `OM`; `None` for fewer than two.
pub(super) fn abbreviation(name: &str) -> Option<String> {
    let capitals: String = name.chars().filter(char::is_ascii_uppercase).collect();
    (capitals.len() >= 2).then_some(capitals)
}

/// What kind of place a definition's URI names: the scheme, and for a
/// `file:` URI the extension, such as `file .java` or `jdt`.
pub(super) fn uri_kind(uri: &str) -> String {
    let scheme = uri.split_once(':').map_or("", |(s, _)| s);
    if scheme != "file" {
        return scheme.to_string();
    }
    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    match path.rsplit_once('.') {
        Some((_, ext)) if !ext.contains('/') => format!("file .{ext}"),
        _ => "file".to_string(),
    }
}

/// `uri` percent-decoded.
fn decoded(uri: &str) -> String {
    let bytes = uri.as_bytes();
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
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether `uri` names the class whose binary name is `binary`: it holds
/// the outermost class's simple name as a file name, `.java` or `.class`,
/// and its package spelled with dots or slashes. A source jar's extracted
/// file, a `jdt://` URI and a decompiled class file all spell both. No URI
/// names a class with an empty name.
pub(super) fn uri_names_class(uri: &str, binary: &str) -> bool {
    let outer = binary.split('$').next().unwrap_or(binary);
    let (package, simple) = outer.rsplit_once('.').unwrap_or(("", outer));
    let uri = decoded(uri);
    let named = !simple.is_empty()
        && [".java", ".class"].iter().any(|ext| {
            uri.match_indices(&format!("{simple}{ext}")).any(|(at, _)| {
                // `HashMap.class` holds `Map.class` and doesn't name `Map`.
                let before = uri[..at].chars().next_back();
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$')
            })
        });
    let packaged =
        package.is_empty() || uri.contains(package) || uri.contains(&package.replace('.', "/"));
    named && packaged
}

/// The URI of the first location in a definition-style answer.
pub(super) fn first_uri(answer: &Value) -> Option<&str> {
    fn one(v: &Value) -> Option<&str> {
        v.get("targetUri")
            .or_else(|| v.get("uri"))
            .and_then(Value::as_str)
    }
    match answer {
        Value::Array(items) => items.iter().find_map(one),
        Value::Object(_) => one(answer),
        _ => None,
    }
}

/// The number of items in a list answer, zero for `null`.
pub(super) fn count(answer: &Value) -> usize {
    answer.as_array().map_or(0, Vec::len)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn edit(l: u32, c: u32, el: u32, ec: u32, new_text: &str) -> Value {
        json!({"range": lsp_range(Pos(l, c), Pos(el, ec)), "newText": new_text})
    }

    #[test]
    fn an_offset_counts_utf16_columns_and_clamps_at_the_line_end() {
        let text = "ab\r\n\u{1F600}x\nlast";
        assert_eq!(offset(text, Pos(0, 1)), Some(1));
        assert_eq!(offset(text, Pos(0, 9)), Some(2));
        assert_eq!(offset(text, Pos(1, 2)), Some(8));
        assert_eq!(offset(text, Pos(2, 4)), Some(text.len()));
        assert_eq!(offset(text, Pos(3, 0)), None);
        assert_eq!(position(text, 8), Pos(1, 2));
    }

    #[test]
    fn text_edits_apply_against_the_original_text() {
        let text = "class A {\n  int x;\n}\n";
        let edits = [
            edit(1, 0, 1, 2, "    "),
            edit(0, 6, 0, 7, "B"),
            edit(2, 1, 2, 1, " // end"),
        ];
        assert_eq!(
            apply_edits(text, &edits).as_deref(),
            Some("class B {\n    int x;\n} // end\n")
        );
        let inserts = [edit(0, 0, 0, 0, "a"), edit(0, 0, 0, 0, "b")];
        assert_eq!(apply_edits("x", &inserts).as_deref(), Some("abx"));
        let overlapping = [edit(0, 0, 0, 3, ""), edit(0, 2, 0, 4, "")];
        assert_eq!(apply_edits("abcdef", &overlapping), None);
        assert_eq!(apply_edits("x", &[edit(4, 0, 4, 1, "")]), None);
    }

    #[test]
    fn a_workspace_edit_applies_to_each_file_it_names() {
        let answer = json!({
            "changes": {"file:///p/A.java": [edit(0, 4, 0, 5, "y")]},
            "documentChanges": [{"textDocument": {"uri": "file:///p/B.java", "version": 3},
                "edits": [edit(1, 0, 1, 1, "y")]}, {"kind": "create", "uri": "file:///p/C.java"}],
        });
        let read = |p: &Path| match p.to_str()? {
            "/p/A.java" => Some("int x;".to_string()),
            "/p/B.java" => Some("f(\nx);".to_string()),
            _ => None,
        };
        let applied = apply_workspace_edit(&answer, read).unwrap();
        assert_eq!(
            applied,
            vec![
                (PathBuf::from("/p/A.java"), "int y;".to_string()),
                (PathBuf::from("/p/B.java"), "f(\ny);".to_string()),
            ]
        );
        assert_eq!(edits_for(&answer, Path::new("/p/B.java")).len(), 1);
        let unreadable = json!({"changes": {"file:///p/Z.java": [edit(0, 0, 0, 0, "")]}});
        assert_eq!(apply_workspace_edit(&unreadable, read), None);
    }

    #[test]
    fn a_token_delta_applies_to_the_previous_data() {
        let previous = [0, 0, 3, 1, 0, 1, 2, 4, 2, 0];
        let edits = [
            json!({"start": 5, "deleteCount": 5, "data": [2, 0, 1, 1, 0]}),
            json!({"start": 0, "deleteCount": 0, "data": [0, 0, 1, 0, 0]}),
        ];
        assert_eq!(
            apply_token_delta(&previous, &edits),
            Some(vec![0, 0, 1, 0, 0, 0, 0, 3, 1, 0, 2, 0, 1, 1, 0])
        );
        let past = [json!({"start": 8, "deleteCount": 5})];
        assert_eq!(apply_token_delta(&previous, &past), None);
        assert_eq!(
            decode_tokens(&previous),
            Some(vec![(0, 0, 3, 1, 0), (1, 2, 4, 2, 0)])
        );
        assert_eq!(
            decode_tokens(&[0, 4, 1, 0, 0, 0, 3, 1, 0, 0]),
            Some(vec![(0, 4, 1, 0, 0), (0, 7, 1, 0, 0)])
        );
        assert_eq!(decode_tokens(&[0, 1]), None);
    }

    #[test]
    fn an_abbreviation_is_the_capital_letters() {
        assert_eq!(abbreviation("ObjectMapper").as_deref(), Some("OM"));
        assert_eq!(abbreviation("JsonParserBase").as_deref(), Some("JPB"));
        assert_eq!(abbreviation("Util"), None);
    }

    #[test]
    fn a_definition_uri_names_its_class_and_kind() {
        let jdt = "jdt://contents/jackson-core-2.18.jar/com.fasterxml.jackson.core/\
                   JsonParser.class?=jackson-databind/%5C/m2";
        let source = "file:///home/u/.cache/src/com/fasterxml/jackson/core/JsonParser.java";
        let decompiled = "file:///tmp/decompiled/java/util/Map.class";
        assert!(uri_names_class(
            jdt,
            "com.fasterxml.jackson.core.JsonParser"
        ));
        assert!(uri_names_class(
            source,
            "com.fasterxml.jackson.core.JsonParser$Feature"
        ));
        assert!(uri_names_class(decompiled, "java.util.Map"));
        assert!(!uri_names_class(source, "com.fasterxml.jackson.core.Json"));
        assert!(!uri_names_class(decompiled, "java.lang.Map"));
        // `HashMap` ends in `Map`, and no class at all is in every name.
        let longer = "file:///tmp/decompiled/java/util/HashMap.class";
        assert!(!uri_names_class(longer, "java.util.Map"));
        assert!(!uri_names_class(source, ""));
        assert_eq!(uri_kind(jdt), "jdt");
        assert_eq!(uri_kind(source), "file .java");
        assert_eq!(uri_kind(decompiled), "file .class");
        assert_eq!(
            first_uri(&json!([{"targetUri": "jdt://x", "targetRange": {}}])),
            Some("jdt://x")
        );
    }
}
