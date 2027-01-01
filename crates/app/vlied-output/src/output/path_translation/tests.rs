// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use std::path::Path;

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

fn roots(mappings: &[(&str, &str)]) -> Vec<MappedRoot> {
    let mut roots: Vec<_> = mappings
        .iter()
        .flat_map(|(daemon, client)| MappedRoot::of(daemon, client))
        .collect();
    sort(&mut roots);
    roots
}

/// Checks `cases` as a bare path, within text, within escaped text and as a JSON value.
fn check(daemon: &str, client: &str, cases: &[(&str, &str)]) {
    let roots = roots(&[(daemon, client)]);
    for (path, expected) in cases {
        assert_eq!(translate_text(path, &roots), *expected, "{path}");
        assert_eq!(
            translate_text(&format!("can't read {path}: denied"), &roots),
            format!("can't read {expected}: denied")
        );
        let quoted = |text: &str| format!("read {} twice\n", Value::from(text));
        assert_eq!(translate_text(&quoted(path), &roots), quoted(expected));
        let record = |path: &str| {
            serde_json::json!({
                "file": path, "newText": path, "message": format!("in '{path}'"),
            })
        };
        let mut value = record(path);
        translate_value(&mut value, &roots);
        let mut wanted = record(expected);
        wanted["newText"] = Value::from(*path);
        assert_eq!(value, wanted);
    }
}

/// A Windows client gets its own root with the separators that the output has.
#[test]
fn translates_each_spelling_of_a_windows_root() {
    check(
        r"\\?\D:\work\a",
        r"C:\ws",
        &[
            (r"\\?\D:\work\a\b\A.java", r"C:\ws\b\A.java"),
            (r"\\?\D:/work/a/b/A.java", "C:/ws/b/A.java"),
            ("//?/D:/work/a/b/A.java", "C:/ws/b/A.java"),
            (r"D:\work\a\b\A.java", r"C:\ws\b\A.java"),
            ("d:/Work/a/b/A.java", "C:/ws/b/A.java"),
            (r"D:\work\a", r"C:\ws"),
            (r"D:\work\a-2\A.java", r"D:\work\a-2\A.java"),
            (r"E:\work\a\A.java", r"E:\work\a\A.java"),
        ],
    );
    check(
        r"\\?\UNC\host\share\a",
        r"\\client\ws",
        &[
            (r"\\?\UNC\host\share\a\b\K.kt", r"\\client\ws\b\K.kt"),
            (r"\\?\UNC\host\share/a/b/K.kt", "//client/ws/b/K.kt"),
            ("//?/UNC/host/share/a/b/K.kt", "//client/ws/b/K.kt"),
            (r"\\host\share\a\b\K.kt", r"\\client\ws\b\K.kt"),
            ("//host/share/a/b/K.kt", "//client/ws/b/K.kt"),
            (r"\\?\UNC\host\share/ab/K.kt", r"\\?\UNC\host\share/ab/K.kt"),
        ],
    );
}

/// On a POSIX client a backslash is part of a name, so no separator of the daemon stays.
#[test]
fn a_posix_client_gets_its_own_separators() {
    check(
        r"\\?\D:\work\a",
        "/ws",
        &[
            (r"\\?\D:\work\a\b\A.java", "/ws/b/A.java"),
            (r"\\?\D:/work/a/b/A.java", "/ws/b/A.java"),
            (r"D:\work\a\b\A.java", "/ws/b/A.java"),
            (r"D:/work/a\b\A.java", "/ws/b/A.java"),
            (
                r"D:\work\a\My Dir (1)\it's\A.java",
                "/ws/My Dir (1)/it's/A.java",
            ),
            (r"D:\work\a", "/ws"),
            (r"D:\work\ab\A.java", r"D:\work\ab\A.java"),
        ],
    );
    check(
        r"\\?\UNC\host\share\a",
        "/ws",
        &[
            (r"\\?\UNC\host\share\a\b\K.kt", "/ws/b/K.kt"),
            (r"\\?\UNC\host\share/a/b/K.kt", "/ws/b/K.kt"),
            (r"\\host\share\a\b\K.kt", "/ws/b/K.kt"),
        ],
    );
}

/// The path ends before other text whose backslashes mean something else.
#[test]
fn a_posix_client_keeps_backslashes_outside_the_path() {
    let roots = roots(&[(r"\\?\D:\w", "/ws"), (r"\\?\D:\lib", "/m2")]);
    for (text, expected) in [
        (r"D:\w\b\A.java:3: use '\n'", r"/ws/b/A.java:3: use '\n'"),
        (r"`D:\w\b\A.java` has \u0041", r"`/ws/b/A.java` has \u0041"),
        (r"D:\w\b\A.java holds '\t'", r"/ws/b/A.java holds '\t'"),
        (r"D:\w\b.jar;D:\lib\c.jar", "/ws/b.jar;/m2/c.jar"),
        (r"D:\w\b to E:\x\y", r"/ws/b to E:\x\y"),
        (r"D:\w\b and \\host\s\y", r"/ws/b and \\host\s\y"),
        (
            r#"{"a":"D:\\w\\b\\A.java\nD:\\w","#,
            r#"{"a":"/ws/b/A.java\n/ws","#,
        ),
        (r"E:\\nD:\\w", r"E:\\nD:\\w"),
    ] {
        assert_eq!(translate_text(text, &roots), expected);
    }
}

/// The root of a drive ends in a separator, and the client's root may too.
#[test]
fn a_whole_drive_is_joined_with_one_separator() {
    check(
        r"\\?\D:\",
        r"C:\ws",
        &[
            (r"\\?\D:\A.java", r"C:\ws\A.java"),
            (r"\\?\D:/b/A.java", "C:/ws/b/A.java"),
            (r"D:\b\A.java", r"C:\ws\b\A.java"),
            ("D:/A.java", "C:/ws/A.java"),
            (r"D:\", r"C:\ws"),
            (r"E:\A.java", r"E:\A.java"),
            ("D:A.java", "D:A.java"),
        ],
    );
    check(
        r"\\?\D:\",
        "/ws",
        &[
            (r"\\?\D:\b\A.java", "/ws/b/A.java"),
            (r"D:\A.java", "/ws/A.java"),
            (r"\\?\D:/A.java", "/ws/A.java"),
        ],
    );
    for (client, expected) in [("/", "/b/A.java"), (r"C:\", r"C:\b\A.java")] {
        check(r"\\?\D:\work", client, &[(r"D:\work\b\A.java", expected)]);
        check(r"\\?\D:\", client, &[(r"D:\b\A.java", expected)]);
    }
    check(
        r"\\?\UNC\host\share\",
        "/ws",
        &[
            (r"\\?\UNC\host\share\A.java", "/ws/A.java"),
            (r"\\?\UNC\host\share/b/A.java", "/ws/b/A.java"),
            (r"\\host\share2\A.java", r"\\host\share2\A.java"),
        ],
    );
    let nested = roots(&[(r"\\?\D:\", "/ws"), (r"\\?\D:\lib", "/m2")]);
    assert_eq!(translate_text(r"D:\lib\a.jar", &nested), "/m2/a.jar");
    assert_eq!(translate_text(r"D:\libs\a.jar", &nested), "/ws/libs/a.jar");
}

/// A Unix daemon keeps the backslashes of its names, also below `/`.
#[test]
fn a_unix_root_keeps_its_names() {
    check(
        "/",
        "/ws",
        &[
            ("/A.java", "/ws/A.java"),
            (r"/b\c/A.java", r"/ws/b\c/A.java"),
        ],
    );
    check("/w", "/", &[("/w/A.java", "/A.java"), ("/w2/A", "/w2/A")]);
    check(r"/w\x", "/ws", &[(r"/w\x/b\c", r"/ws/b\c")]);
    let whole = roots(&[("/", "/ws")]);
    for text in ["see https://example.com/a", "int a; // note"] {
        assert_eq!(translate_text(text, &whole), text);
    }
}

/// The URI of a drive or of `/` ends in the separator that its paths go on with.
#[test]
fn a_whole_drive_is_translated_in_uris() {
    let uri = |daemon: &str, client: &str| {
        [MappedRoot::new(
            daemon.into(),
            client.into(),
            Backslash::Plain,
        )]
    };
    for (daemon, client, text, expected) in [
        (
            "file:///D:/",
            "file:///ws",
            "file:///D:/A.java",
            "file:///ws/A.java",
        ),
        (
            "file:///",
            "file:///ws",
            "file:///A.java",
            "file:///ws/A.java",
        ),
        (
            "file:///w",
            "file:///",
            "file:///w/A.java",
            "file:///A.java",
        ),
        (
            "file:///D:/",
            "file:///ws",
            "file:///E:/A.java",
            "file:///E:/A.java",
        ),
    ] {
        assert_eq!(translate_text(text, &uri(daemon, client)), expected);
    }
}

#[test]
fn translates_colored_and_punctuated_paths_without_matching_longer_names() {
    let directory = tempfile::tempdir().unwrap();
    let daemon = directory.path().canonicalize().unwrap();
    let daemon = daemon.to_string_lossy().replace('\\', "/");
    let roots = MappedRoot::of(&daemon, "/workspace");
    let text = format!(
        "\x1b[31m{daemon}\x1b[0m {daemon}. {daemon}; {daemon}.more {daemon}/A.java `{daemon}` `{daemon}/A.java`"
    );
    assert_eq!(
        translate_text(&text, &roots),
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
