// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufReader, Write};
use std::path::Path;

use rowan::{TextRange, TextSize};
use serde_json::json;
use vlie_bench_harness_tests::lsp::{connected, frame, read_frame};
use vlie_bench_interactive::lsp::{KEYSTROKES, keystrokes_with};
use vlie_parse_queries::{Language, ParseMode, TextEdit};

use vlie_bench::bench::lsp_hooks::lsp_hooks;
use vlie_bench::bench::probe;
use vlie_bench_harness::facts::positions::Expected;
use vlie_bench_harness::facts::schema::Pos;

/// The keystrokes sent: each space typed is deleted again.
const TYPED: usize = KEYSTROKES.next_multiple_of(2);

#[test]
fn default_probes_match_probe_table() {
    let names: Vec<&str> = probe::PROBES.iter().map(|p| p.name).collect();
    assert_eq!(lsp_hooks().default_probes, names.as_slice());
}

#[test]
fn kotlin_and_java_sites_ignore_long_headers() {
    let dir = tempfile::tempdir().unwrap();
    let java = dir.path().join("A.java");
    let kotlin = dir.path().join("A.kt");
    let header = format!(
        "/* https://example.org/license */\npackage demo\nimport {}\n",
        (0..30)
            .map(|i| format!("segment{i}"))
            .collect::<Vec<_>>()
            .join(".")
    );
    let jv = format!(
        "{}class A {{ void test(String value) {{\n    value.length();\n}} }}\n",
        header
            .replace("package demo\n", "package demo;\n")
            .replace("\n", ";\n")
            .replacen(";\n", "\n", 1)
            .replacen(";;\n", ";\n", 1)
    );
    let kt = format!("{header}fun test(value: String) {{\n    value.length\n}}\n");
    std::fs::write(&java, &jv).unwrap();
    std::fs::write(&kotlin, &kt).unwrap();

    let facts = [
        json!({"k":"block","file":"A.java","kind":"method","range":[3,34,5,1],"head":[3,10]}),
        json!({"k":"select","file":"A.java","pos":[4,10],"kind":"member",
            "receiver":"java.lang.String","receiver_kind":"param","name":"length",
            "name_range":[4,10,4,16],"members":["length"]}),
        json!({"k":"summary","project":"test","jdk":"25","files":1,"errors":0,
            "unresolved":0,"max_unresolved":0,"compilations":1}),
    ]
    .iter()
    .map(ToString::to_string)
    .collect::<Vec<_>>()
    .join("\n");
    let java_sites = vlie_bench_harness::facts::Facts::parse(dir.path(), &facts)
        .unwrap()
        .soak_member_sites(20);
    let kt_sites = (lsp_hooks().kotlin_sites)(&kotlin, &kt);
    assert_eq!(kt_sites.len(), 1);

    for (file, sites) in [(&java, java_sites), (&kotlin, kt_sites)] {
        let (mut client, mut server) = connected();
        let handle = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            while let Some(message) = read_frame(&mut reader) {
                if message["method"] == "textDocument/completion" {
                    assert_eq!(
                        message["params"]["position"],
                        json!({"line": 4, "character": 10})
                    );
                    let reply = json!({
                        "jsonrpc": "2.0",
                        "id": message["id"],
                        "result": [{"label": "length"}]
                    });
                    server.write_all(&frame(&reply)).unwrap();
                    break;
                }
            }
        });
        let target = vlie_bench_interactive::lsp::completion_site(
            &mut client,
            &vlie_bench_interactive::lsp::file_uri(file),
            &sites,
        )
        .unwrap();
        assert_eq!(target.position, Pos(4, 10));
        assert_eq!(target.label, "length");
        drop(client);
        handle.join().unwrap();
    }
}

/// REQ-9883: `bench lsp` keystrokes must target a line inside a method or
/// function body so the server exercises incremental body reparsing even when
/// the file's midpoint line lies on a declaration, comment, or blank line.
#[test]
fn keystrokes_edit_inside_a_body_for_incremental_reparse() {
    let java = concat!(
        "class MidpointOutsideBody {\n",
        "    int first() {\n",
        "        int a = 1;\n",
        "        return a;\n",
        "    }\n",
        "\n",
        "    // Midpoint declaration outside any method body.\n",
        "    private int field = 42;\n",
        "\n",
        "    int second() {\n",
        "        int b = 2;\n",
        "        return b;\n",
        "    }\n",
        "}\n",
    );
    let kotlin = concat!(
        "class MidpointOutsideBody {\n",
        "    fun first(): Int {\n",
        "        val a = 1\n",
        "        return a\n",
        "    }\n",
        "\n",
        "    // Midpoint declaration outside any function body.\n",
        "    fun expr(): Int = 42\n",
        "\n",
        "    fun second(): Int {\n",
        "        val b = 2\n",
        "        return b\n",
        "    }\n",
        "}\n",
    );

    for (uri, language_id, language, text) in [
        (
            "file:///MidpointOutsideBody.java",
            "java",
            Language::Java,
            java,
        ),
        (
            "file:///MidpointOutsideBody.kt",
            "kotlin",
            Language::Kotlin,
            kotlin,
        ),
    ] {
        let (mut client, mut server) = connected();
        let thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            let mut changes = Vec::new();
            while let Some(message) = read_frame(&mut reader) {
                if message["method"] == "textDocument/didChange" {
                    changes.push(message["params"]["contentChanges"][0].clone());
                } else if message["method"] == "textDocument/foldingRange" {
                    let reply = json!({
                        "jsonrpc": "2.0",
                        "id": message["id"],
                        "result": []
                    });
                    server.write_all(&frame(&reply)).unwrap();
                    if changes.len() == TYPED {
                        break;
                    }
                }
            }
            changes
        });

        client.open(uri, language_id, text).unwrap();
        let samples =
            keystrokes_with(&mut client, uri, text, lsp_hooks().keystroke_line, false).unwrap();
        assert_eq!(samples.len(), KEYSTROKES, "{uri}");
        drop(client);
        let changes = thread.join().unwrap();
        assert_eq!(changes.len(), TYPED, "{uri}");

        let line_offset = |src: &str, line: usize, character: usize| -> TextSize {
            let start = if line == 0 {
                0
            } else {
                src.match_indices('\n')
                    .nth(line - 1)
                    .map_or(src.len(), |(idx, _)| idx + 1)
            };
            TextSize::try_from(start + character).unwrap()
        };

        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parsed = vlie_parse_queries::parse_text("", text, language, mode);
            let mut green = parsed.green().clone();
            let mut errors = parsed.errors.to_vec();
            let mut tokens =
                vlie_parse_queries::token_cache::TokenCache::new(language, text.into());
            for (idx, change) in changes.iter().enumerate() {
                let current = tokens.snapshot().source_arc().clone();
                let start = line_offset(
                    &current,
                    change["range"]["start"]["line"].as_u64().unwrap() as usize,
                    change["range"]["start"]["character"].as_u64().unwrap() as usize,
                );
                let end = line_offset(
                    &current,
                    change["range"]["end"]["line"].as_u64().unwrap() as usize,
                    change["range"]["end"]["character"].as_u64().unwrap() as usize,
                );
                let inserted = change["text"].as_str().unwrap();
                let edit = TextEdit::new(TextRange::new(start, end), inserted);
                let next: std::sync::Arc<str> =
                    vlie_parse_queries::apply_edits(&current, std::slice::from_ref(&edit)).into();
                let token_edit = vlie_parse_queries::token_cache::Edit::of(&edit).unwrap();
                tokens.edit(next, &[token_edit]);
                let reparsed = vlie_parse_queries::incremental_reparse(
                    &green,
                    &errors,
                    &current,
                    &edit,
                    tokens.snapshot(),
                    mode,
                );
                let (new_green, new_errors) = reparsed.unwrap_or_else(|| {
                    panic!(
                        "{uri} ({mode:?}) keystroke {idx} at {:?} declined incremental body reparse",
                        change["range"]
                    )
                });
                green = new_green;
                errors = new_errors;
            }
            // The later requests ask at positions of the text on disk.
            assert_eq!(&**tokens.snapshot().source_arc(), text, "{uri}");
        }
    }
}

/// REQ-9883: `keystrokes` warms `textDocument/foldingRange` once before its
/// first timed `didChange`, targets a body line in Kotlin Script as well as
/// Java and Kotlin, and falls back to the midpoint when a file has no bodies.
#[test]
fn keystrokes_warms_document_and_handles_kotlin_script_and_bodyless_files() {
    let script = concat!(
        "fun first(): Int {\n",
        "    val a = 1\n",
        "    return a\n",
        "}\n",
        "\n",
        "// Script top-level midpoint outside any function body.\n",
        "val topLevel = 42\n",
        "\n",
        "fun second(): Int {\n",
        "    val b = 2\n",
        "    return b\n",
        "}\n",
    );
    let bodyless = concat!(
        "interface Constants {\n",
        "    int A = 1;\n",
        "    int B = 2;\n",
        "    int C = 3;\n",
        "}\n",
    );

    let script_line = (lsp_hooks().keystroke_line)("file:///build.gradle.kts", script);
    assert_ne!(
        script_line,
        script.lines().count() / 2,
        "Kotlin Script keystroke line must move off the top-level midpoint"
    );
    let script_at = rowan::TextSize::try_from(
        script
            .match_indices('\n')
            .nth(script_line - 1)
            .map_or(0, |(idx, _)| idx + 1),
    )
    .unwrap();
    let script_edit = vlie_parse_queries::TextEdit::new(rowan::TextRange::empty(script_at), " ");
    let script_after: std::sync::Arc<str> =
        vlie_parse_queries::apply_edits(script, std::slice::from_ref(&script_edit)).into();
    let mut script_tokens = vlie_parse_queries::token_cache::TokenCache::new(
        vlie_parse_queries::Language::KotlinScript,
        script.into(),
    );
    let script_token_edit = vlie_parse_queries::token_cache::Edit::of(&script_edit).unwrap();
    script_tokens.edit(script_after, &[script_token_edit]);
    for mode in [
        vlie_parse_queries::ParseMode::Full,
        vlie_parse_queries::ParseMode::Diet,
    ] {
        let parsed = vlie_parse_queries::parse_text(
            "",
            script,
            vlie_parse_queries::Language::KotlinScript,
            mode,
        );
        assert!(
            vlie_parse_queries::incremental_reparse(
                parsed.green(),
                &parsed.errors,
                script,
                &script_edit,
                script_tokens.snapshot(),
                mode,
            )
            .is_some(),
            "Kotlin Script line {script_line} must reparse incrementally in {mode:?}"
        );
    }
    assert_eq!(
        (lsp_hooks().keystroke_line)("file:///Constants.java", bodyless),
        bodyless.lines().count() / 2
    );

    let (mut client, mut server) = connected();
    let thread = std::thread::spawn(move || {
        let mut reader = BufReader::new(server.try_clone().unwrap());
        let mut methods = Vec::new();
        let mut changes = 0usize;
        while let Some(message) = read_frame(&mut reader) {
            let Some(method) = message["method"].as_str() else {
                continue;
            };
            methods.push(method.to_string());
            if method == "textDocument/didChange" {
                changes += 1;
            } else if method == "textDocument/foldingRange" {
                let reply = json!({
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": []
                });
                server.write_all(&frame(&reply)).unwrap();
                if changes == TYPED {
                    break;
                }
            }
        }
        methods
    });

    let uri = "file:///build.gradle.kts";
    client.open(uri, "kotlin", script).unwrap();
    let samples =
        keystrokes_with(&mut client, uri, script, lsp_hooks().keystroke_line, false).unwrap();
    assert_eq!(samples.len(), KEYSTROKES);
    drop(client);
    let methods = thread.join().unwrap();
    assert_eq!(methods[0], "textDocument/didOpen");
    assert_eq!(
        methods[1], "textDocument/foldingRange",
        "must warm foldingRange before the first didChange: {methods:?}"
    );
    assert_eq!(methods[2], "textDocument/didChange");
    assert_eq!(methods[3], "textDocument/foldingRange");
    assert_eq!(methods.len(), 1 + 1 + 2 * TYPED);
}

/// A Kotlin member site is a dot or safe access inside a body that starts on an
/// earlier line, so headers, imports, comments and one-line bodies are skipped.
#[test]
fn kotlin_sites_are_the_member_accesses_inside_multiline_bodies() {
    let text = concat!(
        "import a.b.C\n",
        "val top = C.value\n",
        "fun f(x: String?) {\n",
        "    // x.comment\n",
        "    val é = \"é\"; x?.length\n",
        "    run { x.trim }\n",
        "}\n",
        "fun g(x: String) { x.length }\n",
    );
    let sites = (lsp_hooks().kotlin_sites)(Path::new("A.kt"), text);
    let found: Vec<(u32, u32, String)> = sites
        .iter()
        .map(|site| {
            let Expected::Label(label) = &site.expected else {
                panic!("not a label: {site:?}");
            };
            (site.position.0, site.position.1, label.clone())
        })
        .collect();
    // Columns count UTF-16 units, one for each `é`.
    assert_eq!(
        found,
        [(4, 20, "length".to_string()), (5, 12, "trim".to_string())]
    );
}
