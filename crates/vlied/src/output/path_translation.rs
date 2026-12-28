// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Presentation of CLI paths through the client's path map.

use serde_json::Value;
use vlie_project::path_map::PathMap;

/// Translate path prefixes in CLI text, JSON and URI representations. Work on the original text
/// once, so a client prefix that overlaps another daemon prefix is never translated twice.
pub fn translate(text: &str, map: &PathMap) -> String {
    translate_records(text, map, true).0
}

/// Translate complete text records, keeping an incomplete multiline JSON value buffered.
/// The consumed byte count lets the daemon continue the same record in the next IPC chunk.
pub fn translate_available(text: &str, map: &PathMap) -> (String, usize) {
    translate_records(text, map, false)
}

fn translate_records(text: &str, map: &PathMap, finished: bool) -> (String, usize) {
    if map.is_empty() {
        return (text.to_owned(), text.len());
    }
    let prefixes = prefixes(map);
    let mut output = String::new();
    let mut consumed = 0;
    while consumed < text.len() {
        let remaining = &text[consumed..];
        let line_end = remaining
            .find('\n')
            .map_or(remaining.len(), |index| index + 1);
        let line = &remaining[..line_end];
        if !finished && !line.ends_with('\n') {
            break;
        }
        if line.trim_start().starts_with(['{', '[', '"']) {
            let mut values = serde_json::Deserializer::from_str(remaining).into_iter::<Value>();
            match values.next() {
                Some(Ok(mut value)) => {
                    let end = values.byte_offset();
                    let tail = &remaining[end..];
                    let tail_end = tail.find('\n').map_or(tail.len(), |index| index + 1);
                    let whitespace = &tail[..tail_end];
                    if whitespace.trim().is_empty() {
                        if !finished && !whitespace.ends_with('\n') {
                            break;
                        }
                        translate_value(&mut value, &prefixes);
                        if remaining[..end].contains('\n') {
                            output.push_str(
                                &serde_json::to_string_pretty(&value)
                                    .unwrap_or_else(|_| value.to_string()),
                            );
                        } else {
                            output.push_str(&value.to_string());
                        }
                        output.push_str(whitespace);
                        consumed += end + tail_end;
                        continue;
                    }
                }
                Some(Err(error)) if error.is_eof() && !finished => break,
                _ => {}
            }
        }
        output.push_str(&translate_text(line, &prefixes));
        consumed += line_end;
    }
    (output, consumed)
}

/// Translate path-bearing values before an enclosing protocol frame is serialized.
pub fn translate_json(value: &mut Value, map: &PathMap) {
    if !map.is_empty() {
        translate_value(value, &prefixes(map));
    }
}

/// Prepare the path-prefix substitutions shared by text and JSON rendering.
pub(super) fn prefixes(map: &PathMap) -> Vec<(String, String)> {
    let mut prefixes = Vec::new();
    for (client, daemon) in map.prefixes() {
        let client_text = client.to_string_lossy();
        let daemon_text = daemon.to_string_lossy();
        prefixes.push((daemon_text.to_string(), client_text.to_string()));
        prefixes.push((
            daemon_text.replace('\\', "/"),
            client_text.replace('\\', "/"),
        ));
        if let (Ok(daemon), Ok(client)) = (
            serde_json::to_string(&daemon_text),
            serde_json::to_string(&client_text),
        ) {
            prefixes.push((
                daemon[1..daemon.len() - 1].to_owned(),
                client[1..client.len() - 1].to_owned(),
            ));
        }
        prefixes.push((
            vlie_lsp::uri::from_path(daemon).0,
            vlie_lsp::uri::from_path(client).0,
        ));
    }
    prefixes.sort_by_key(|(daemon, _)| std::cmp::Reverse(daemon.len()));
    prefixes
}

fn translate_value(value: &mut Value, prefixes: &[(String, String)]) {
    match value {
        Value::String(text) => *text = translate_text(text, prefixes),
        Value::Array(values) => {
            for value in values {
                translate_value(value, prefixes);
            }
        }
        Value::Object(object) => {
            let previous = std::mem::take(object);
            for (key, mut value) in previous {
                // The replacement text of an edit and source excerpts belong to the source file,
                // even when a string happens to contain a daemon-side directory name.
                if !matches!(
                    key.as_str(),
                    "text" | "newText" | "new_text" | "source" | "insertText" | "partial_ast"
                ) {
                    translate_value(&mut value, prefixes);
                }
                object.insert(translate_text(&key, prefixes), value);
            }
        }
        _ => {}
    }
}

/// Translate the contents of a single JSON string or plain-text record.
pub(super) fn translate_text(text: &str, prefixes: &[(String, String)]) -> String {
    let mut output = String::new();
    let mut offset = 0;
    let mut boundary = true;
    while offset < text.len() {
        let tail = &text[offset..];
        if let Some(length) = csi_length(tail) {
            output.push_str(&tail[..length]);
            offset += length;
            boundary = true;
            continue;
        }
        let matched = boundary
            .then(|| {
                prefixes
                    .iter()
                    .find(|(daemon, _)| tail.strip_prefix(daemon).is_some_and(suffix_boundary))
            })
            .flatten();
        if let Some((daemon, client)) = matched {
            output.push_str(client);
            offset += daemon.len();
            boundary = false;
        } else if let Some(ch) = tail.chars().next() {
            output.push(ch);
            offset += ch.len_utf8();
            boundary = ch.is_whitespace()
                || matches!(
                    ch,
                    '"' | '\'' | '`' | '(' | '[' | '{' | ':' | '=' | ',' | ';'
                );
        }
    }
    output
}

fn suffix_boundary(suffix: &str) -> bool {
    let Some(ch) = suffix.chars().next() else {
        return true;
    };
    ch.is_whitespace()
        || matches!(
            ch,
            '/' | '\\' | '"' | '\'' | '`' | ':' | ')' | ']' | '}' | ','
        )
        || csi_length(suffix).is_some()
        || (matches!(ch, '.' | ';')
            && suffix[ch.len_utf8()..].chars().next().is_none_or(|next| {
                next.is_whitespace()
                    || matches!(next, '"' | '\'' | '`' | ')' | ']' | '}' | ',' | '\x1b')
            }))
}

/// The byte length of a complete ANSI control sequence introducer at the start of `text`.
fn csi_length(text: &str) -> Option<usize> {
    let rest = text.as_bytes().strip_prefix(b"\x1b[")?;
    for (index, byte) in rest.iter().enumerate() {
        match byte {
            0x40..=0x7e => return Some(index + 3),
            0x20..=0x3f => {}
            _ => return None,
        }
    }
    None
}

/// Translate a rendered output file using the validated policy the worker received.
///
/// # Errors
/// Returns an error when the worker policy cannot be decoded.
pub fn in_worker(text: &str) -> std::io::Result<String> {
    match vlie_project::path_map::SessionPaths::in_worker()? {
        Some(session) => Ok(translate(text, session.map())),
        None => Ok(text.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn translates_structured_paths_without_editing_source_content() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let map = PathMap::new(&[format!("/workspace:{}", daemon.display())]).unwrap();
        let daemon_path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
        let daemon_uri = vlie_lsp::uri::from_path(&daemon.join("A.java")).0;
        let client_uri = vlie_lsp::uri::from_path(Path::new("/workspace/A.java")).0;
        let input = serde_json::json!({
            "file": daemon_path,
            "edit": {"changes": {(daemon_uri.clone()): [{"newText": daemon_path}]}},
            "message": format!("location {daemon_path}"),
            "source": daemon_path,
            "snippet": {"text": daemon_path},
            "artifactLocation": {"uri": daemon_uri},
            "partial_ast": {"text": daemon_path},
        });
        let mut expected = input.clone();
        expected["file"] = Value::String("/workspace/A.java".into());
        expected["message"] = Value::String("location /workspace/A.java".into());
        expected["artifactLocation"]["uri"] = Value::String(client_uri.clone());
        expected["edit"]["changes"] = serde_json::json!({(client_uri): [{"newText": daemon_path}]});
        for rendered in [
            input.to_string(),
            serde_json::to_string_pretty(&input).unwrap(),
        ] {
            let translated = translate(&rendered, &map);
            assert_eq!(
                serde_json::from_str::<Value>(&translated).unwrap(),
                expected
            );
        }
        let pretty = format!("{}\n", serde_json::to_string_pretty(&input).unwrap());
        let first = pretty.find('\n').unwrap() + 1;
        assert_eq!(
            translate_available(&pretty[..first], &map),
            (String::new(), 0)
        );
        let records = format!("{pretty}{}\n", input);
        let (translated, consumed) = translate_available(&records, &map);
        assert_eq!(consumed, records.len());
        let decoded: Vec<_> = serde_json::Deserializer::from_str(&translated)
            .into_iter::<Value>()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(decoded, [expected.clone(), expected]);
    }

    #[test]
    fn translates_colored_and_punctuated_paths_without_matching_longer_names() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let daemon = daemon.to_string_lossy().replace('\\', "/");
        let prefixes = vec![(daemon.clone(), "/workspace".to_owned())];
        let text = format!(
            "\x1b[31m{daemon}\x1b[0m {daemon}. {daemon}; {daemon}.more {daemon}/A.java `{daemon}` `{daemon}/A.java`"
        );
        assert_eq!(
            translate_text(&text, &prefixes),
            format!(
                "\x1b[31m/workspace\x1b[0m /workspace. /workspace; {daemon}.more /workspace/A.java `/workspace` `/workspace/A.java`"
            )
        );
    }
}
