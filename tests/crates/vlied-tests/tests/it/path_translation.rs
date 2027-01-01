// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use std::path::Path;
use vlie_sync_dispatch::path_map::PathMap;
use vlied_output::output::path_translation::translate;

#[test]
fn translates_structured_paths_without_editing_source_content() {
    let directory = tempfile::tempdir().unwrap();
    let daemon = directory.path().canonicalize().unwrap();
    let map = PathMap::new(&[format!("/workspace:{}", daemon.display())]).unwrap();
    let daemon_path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
    let daemon_uri = vlie_lsp_protocol::uri::from_path(&daemon.join("A.java")).0;
    let client_uri = vlie_lsp_protocol::uri::from_path(Path::new("/workspace/A.java")).0;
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
    let records = format!("{pretty}{}\n", input);
    let translated = translate(&records, &map);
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
    let map = PathMap::new(&[format!("/workspace:{daemon}")]).unwrap();
    let text = format!(
        "\x1b[31m{daemon}\x1b[0m {daemon}. {daemon}; {daemon}.more {daemon}/A.java `{daemon}` `{daemon}/A.java`"
    );
    assert_eq!(
        translate(&text, &map),
        format!(
            "\x1b[31m/workspace\x1b[0m /workspace. /workspace; {daemon}.more /workspace/A.java `/workspace` `/workspace/A.java`"
        )
    );
}

#[test]
fn sarif_message_text_is_translated_while_snippet_and_document_text_are_skipped() {
    let directory = tempfile::tempdir().unwrap();
    let daemon = directory.path().canonicalize().unwrap();
    let map = PathMap::new(&[format!("/workspace:{}", daemon.display())]).unwrap();
    let daemon_path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
    let sarif = serde_json::json!({
        "runs": [{
            "results": [{
                "message": { "text": format!("error in {daemon_path}") },
                "relatedLocations": [{
                    "id": 0,
                    "message": { "text": format!("declared in {daemon_path}") }
                }],
                "snippet": { "text": daemon_path },
                "textDocument": { "text": daemon_path }
            }]
        }]
    });
    let translated = translate(&serde_json::to_string_pretty(&sarif).unwrap(), &map);
    let parsed: Value = serde_json::from_str(&translated).unwrap();
    let result = &parsed["runs"][0]["results"][0];
    assert_eq!(result["message"]["text"], "error in /workspace/A.java");
    assert_eq!(
        result["relatedLocations"][0]["message"]["text"],
        "declared in /workspace/A.java"
    );
    assert_eq!(result["snippet"]["text"], daemon_path);
    assert_eq!(result["textDocument"]["text"], daemon_path);
}

#[test]
fn empty_path_map_returns_input_unchanged() {
    let map = PathMap::default();
    let text = "[partial analysis] /daemon/A.java\n{\"file\":\"/daemon/A.java\"}\n";
    assert_eq!(translate(text, &map), text);
}

#[test]
fn non_json_bracketed_lines_translate_without_breaking_subsequent_lines() {
    use std::fmt::Write as _;
    let directory = tempfile::tempdir().unwrap();
    let daemon = directory.path().canonicalize().unwrap();
    let map = PathMap::new(&[format!("/workspace:{}", daemon.display())]).unwrap();
    let daemon_path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
    let mut input = String::new();
    for i in 0..200 {
        let _ = writeln!(input, "[partial analysis {i}] {daemon_path}");
    }
    let _ = writeln!(input, "{{\"file\":\"{daemon_path}\"}}");
    let translated = translate(&input, &map);
    let lines: Vec<&str> = translated.lines().collect();
    assert_eq!(lines.len(), 201);
    assert_eq!(lines[0], "[partial analysis 0] /workspace/A.java");
    assert_eq!(lines[199], "[partial analysis 199] /workspace/A.java");
    let json: Value = serde_json::from_str(lines[200]).unwrap();
    assert_eq!(json["file"], "/workspace/A.java");
}

#[test]
fn translate_property_idempotent_and_total_on_arbitrary_inputs() {
    let directory = tempfile::tempdir().unwrap();
    let daemon = directory.path().canonicalize().unwrap();
    let map = PathMap::new(&[format!("/client_ws:{}", daemon.display())]).unwrap();
    let daemon_path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
    let alphabet = [
        "{",
        "}",
        "[",
        "]",
        "\"",
        "\\",
        "/",
        "\n",
        "\r",
        ":",
        ",",
        " ",
        "a",
        "\x1b[31m",
        "\x1b[0m",
        &daemon_path,
    ];
    let mut state: u64 = 0x5EED_CAFE_1234_5678;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..250 {
        let len = (next() % 24) as usize;
        let mut s = String::new();
        for _ in 0..len {
            s.push_str(alphabet[(next() as usize) % alphabet.len()]);
        }
        let once = translate(&s, &map);
        let twice = translate(&once, &map);
        assert_eq!(
            once, twice,
            "translate must be idempotent on disjoint roots: {s:?}"
        );
    }
}
